from __future__ import annotations

import uuid
from collections.abc import Iterable
from typing import Optional

from sqlalchemy.ext.asyncio import AsyncSession
from sqlalchemy import case, select
from f0rge_db.organisation import tenant_id_ctx
from app.models.membership import Membership
from app.models.team import Team
from app.models.user import User

from app.services.staff_identity import staff_identity_ctx
from app.crud.role import RoleCRUD
from app.crud.user import UserCRUD, require_directory_tenant
from app.exceptions import ForbiddenError
from app.permissions import PERMISSION_CATALOG, SLUG_OWNER, USERS_MANAGE, role_slug


class PermissionService:
    def __init__(self, db: AsyncSession) -> None:
        self.db = db
        self.user_crud = UserCRUD(db)
        self.role_crud = RoleCRUD(db)

    async def keys_for_user(self, user_id: uuid.UUID) -> list[str]:
        return sorted(await self._key_set(user_id))

    async def has_permission(self, user_id: uuid.UUID, key: str) -> bool:
        return key in await self._key_set(user_id)

    async def has_any(self, user_id: uuid.UUID, keys: tuple[str, ...]) -> bool:
        granted = await self._key_set(user_id)
        return any(key in granted for key in keys)

    async def require_staff_manager_role(self, user_id: uuid.UUID) -> str:
        """Recheck current staff authority under the caller's Team row lock."""
        slug = await self._current_member_role(user_id)
        if slug is None or USERS_MANAGE not in await self._role_keys(slug, refresh=True):
            raise ForbiddenError("Staff management permission is required")
        return slug

    async def require_delegable_permissions(
        self, actor_role: str, keys: Iterable[str], *, edited_role: Optional[str] = None
    ) -> None:
        if actor_role in await self.role_crud.list_owner_slugs():
            return
        if edited_role == actor_role:
            raise ForbiddenError("Only an owner can edit the role you hold")
        if not (await self._role_keys(actor_role, refresh=True)).issuperset(keys):
            raise ForbiddenError("You can only grant permissions you hold")

    async def require_delegable_role(self, actor_role: str, target_role: str) -> None:
        keys = await self._role_keys(target_role, refresh=True)
        await self.require_delegable_permissions(actor_role, keys)

    async def require_invitation_role(self, actor_role: str, invite_role: str) -> list[str]:
        owner_slugs = await self.role_crud.list_owner_slugs()
        if invite_role in owner_slugs and actor_role not in owner_slugs:
            raise ForbiddenError("Only an owner can manage another owner's invitation")
        keys = await self._role_keys(invite_role, refresh=True)
        await self.require_delegable_permissions(actor_role, keys)
        return sorted(keys)

    async def invitation_approval_is_current(
        self, inviter_id: uuid.UUID, role_slug: str, approved_keys: Optional[list[str]]
    ) -> bool:
        """Validate the recorded approver while the caller holds the team lock."""
        if (
            approved_keys is None
            or await self.role_crud.get_by_slug(role_slug, refresh=True) is None
        ):
            return False
        try:
            actor_role = await self.require_staff_manager_role(inviter_id)
            return await self.require_invitation_role(actor_role, role_slug) == approved_keys
        except ForbiddenError:
            return False

    async def current_member_has_any(self, user_id: uuid.UUID, keys: tuple[str, ...]) -> bool:
        slug = await self._current_member_role(user_id)
        if slug is None:
            return False
        return not keys or not (await self._role_keys(slug, refresh=True)).isdisjoint(keys)

    async def _current_member_role(self, user_id: uuid.UUID) -> str | None:
        team_id = require_directory_tenant()
        # Project fresh column values because the request dependencies already loaded
        # the ORM identity and membership, potentially before a concurrent demotion.
        return await self.db.scalar(
            select(case((Membership.is_legacy_home, User.role), else_=Membership.role))
            .select_from(Membership)
            .join(User, User.id == Membership.user_id)
            .join(Team, Team.id == Membership.team_id)
            .where(
                Membership.team_id == team_id,
                Membership.user_id == user_id,
                Membership.is_disabled.is_(False),
                User.is_disabled.is_(False),
                User.role != "system",
                Team.status == "active",
            )
        )

    async def _key_set(self, user_id: uuid.UUID) -> frozenset[str]:
        user = await self.user_crud.get_by_id(user_id)
        if user is None or user.is_disabled:
            return frozenset()
        identity = staff_identity_ctx.get()
        slug = identity.role if identity and identity.user_id == user_id else role_slug(user.role)
        team_id = tenant_id_ctx.get()
        if team_id is not None:
            member = await self.db.scalar(
                select(Membership).where(
                    Membership.user_id == user_id, Membership.team_id == team_id
                )
            )
            if member is None or member.is_disabled:
                return frozenset()
            slug = role_slug(user.role) if member.is_legacy_home else member.role
        return await self._role_keys(slug)

    async def _role_keys(self, slug: str, *, refresh: bool = False) -> frozenset[str]:
        role = await self.role_crud.get_by_slug(slug, refresh=refresh)
        if slug == SLUG_OWNER or (role is not None and role.is_owner_preset):
            return frozenset(PERMISSION_CATALOG)
        if role is None:
            return frozenset()
        return frozenset(permission.key for permission in role.permissions)
