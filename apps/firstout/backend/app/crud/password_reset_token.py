from __future__ import annotations

import datetime
import uuid

from sqlalchemy import select, update

from app.crud.user import ScopedDirectoryCRUD, require_directory_tenant
from app.models.membership import Membership
from app.models.password_reset_token import PasswordResetToken


class PasswordResetTokenCRUD(ScopedDirectoryCRUD):
    async def invalidate_unused(self, user_id: uuid.UUID, now: datetime.datetime) -> None:
        await self.db.execute(
            update(PasswordResetToken)
            .where(
                PasswordResetToken.user_id == user_id,
                PasswordResetToken.used_at.is_(None),
                PasswordResetToken.user_id.in_(
                    select(Membership.user_id).where(
                        Membership.team_id == require_directory_tenant()
                    )
                ),
            )
            .values(used_at=now)
        )
