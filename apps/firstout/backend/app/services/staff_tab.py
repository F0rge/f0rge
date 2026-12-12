"""Account-wide ownership of a tab for verified staff sessions."""

from __future__ import annotations

from dataclasses import dataclass
from hashlib import sha256
from hmac import compare_digest
from typing import Optional
from uuid import UUID

from sqlalchemy import select, update
from sqlalchemy.ext.asyncio import AsyncSession

from app.models.user import User
from app.services.clerk_api import ClerkAPI


STAFF_TAB_HEADER = "X-Firstout-Tab"
STAFF_TAB_STATUS_HEADER = "X-Firstout-Tab-Status"


@dataclass(frozen=True)
class StaffTabCredential:
    user_id: UUID
    session_id: str
    digest: str

    @classmethod
    def from_header(
        cls, user_id: UUID, session_id: str, raw: Optional[str]
    ) -> Optional[StaffTabCredential]:
        if raw is None or len(raw) != 36:
            return None
        try:
            tab_id = UUID(raw)
        except ValueError:
            return None
        if tab_id.version != 4 or str(tab_id) != raw:
            return None
        return cls(user_id, session_id, sha256(tab_id.bytes).hexdigest())

    def matches(self, session_id: Optional[str], digest: Optional[str]) -> bool:
        return (
            session_id == self.session_id
            and digest is not None
            and compare_digest(self.digest, digest)
        )


class StaffTabService:
    def __init__(self, db: AsyncSession) -> None:
        self.db = db

    async def _lock_account(self, credential: StaffTabCredential):
        # The account row exists before the first claim. Lock it even while
        # empty so two initial claims and a handoff cannot race.
        account = await self.db.execute(
            select(User.staff_tab_session_id, User.staff_tab_digest)
            .where(User.id == credential.user_id, User.is_disabled.is_(False))
            .with_for_update()
        )
        return account.one_or_none()

    async def claim(
        self, credential: StaffTabCredential, clerk: ClerkAPI, *, take_over: bool = False
    ) -> bool:
        owner = await self._lock_account(credential)
        if owner is None:
            return False
        session_id, digest = owner
        if credential.matches(session_id, digest):
            return True
        if digest is None:
            # Keep the last signed-out session ID while the slot is empty so an
            # unexpired token from that session cannot reclaim it.
            if session_id == credential.session_id:
                return False
        elif not take_over:
            return False
        # A cached JWT can outlive provider revocation. Verify live Clerk
        # status before a transfer or a claim by a different session.
        if take_over or (session_id is not None and session_id != credential.session_id):
            if not await clerk.session_active(credential.session_id):
                return False
        await self.db.execute(
            update(User)
            .where(User.id == credential.user_id)
            .values(
                staff_tab_session_id=credential.session_id,
                staff_tab_digest=credential.digest,
                updated_at=User.updated_at,
            )
        )
        await self.db.commit()
        return True

    async def sign_out(self, credential: StaffTabCredential, clerk: ClerkAPI) -> bool:
        owner = await self._lock_account(credential)
        if owner is None or not credential.matches(*owner):
            return False
        # Keep the row locked through Clerk's response. If ownership moved first,
        # the previous tab must never revoke the new tab's shared Clerk session.
        await clerk.revoke_session(credential.session_id)
        await self.db.execute(
            update(User)
            .where(User.id == credential.user_id)
            .values(
                staff_tab_digest=None,
                updated_at=User.updated_at,
            )
        )
        await self.db.commit()
        return True
