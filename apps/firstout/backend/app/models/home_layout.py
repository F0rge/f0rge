from __future__ import annotations

import uuid
from typing import Optional

from sqlalchemy import ForeignKey, ForeignKeyConstraint, UniqueConstraint
from sqlalchemy.dialects.postgresql import JSONB, UUID
from sqlalchemy.orm import Mapped, mapped_column

from app.database import Base
from app.models.tenant import TenantOwnedMixin
from f0rge_db.mixins import TimestampMixin, UUIDPkMixin


class HomeLayoutRecord(TenantOwnedMixin, UUIDPkMixin, TimestampMixin, Base):
    """One person's Home page in one business."""

    __tablename__ = "home_layouts"

    user_id: Mapped[uuid.UUID] = mapped_column(
        UUID(as_uuid=True), ForeignKey("users.id", ondelete="CASCADE"), nullable=False
    )
    # Null until the person arranges the page; the default arrangement applies.
    widgets: Mapped[Optional[list]] = mapped_column(JSONB, nullable=True)
    running_low: Mapped[dict] = mapped_column(JSONB, nullable=False)

    __table_args__ = (
        UniqueConstraint("team_id", "user_id", name="uq_home_layouts_team_user"),
        # users.team_id is only the home team, so membership is the team-scoped key.
        ForeignKeyConstraint(
            ["user_id", "team_id"],
            ["memberships.user_id", "memberships.team_id"],
            ondelete="CASCADE",
            name="fk_home_layouts_membership",
        ),
    )
