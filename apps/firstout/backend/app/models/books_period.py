from __future__ import annotations

import datetime
import enum
import uuid
from typing import Optional

from sqlalchemy import (
    CheckConstraint,
    Date,
    DateTime,
    Enum,
    ForeignKey,
    ForeignKeyConstraint,
    String,
    UniqueConstraint,
)
from sqlalchemy.dialects.postgresql import UUID
from sqlalchemy.orm import Mapped, mapped_column, relationship

from app.database import Base
from app.models.tenant import TenantOwnedMixin
from f0rge_db.mixins import TimestampMixin, UUIDPkMixin


class BooksPeriodStatus(str, enum.Enum):
    OPEN = "open"
    LOCKED = "locked"


class BooksPeriodEventAction(str, enum.Enum):
    LOCK = "lock"
    REOPEN = "reopen"


class BooksPeriod(TenantOwnedMixin, UUIDPkMixin, TimestampMixin, Base):
    __tablename__ = "books_periods"

    period_from: Mapped[datetime.date] = mapped_column(Date, nullable=False)
    period_to: Mapped[datetime.date] = mapped_column(Date, nullable=False)
    status: Mapped[BooksPeriodStatus] = mapped_column(
        Enum(
            BooksPeriodStatus,
            name="books_period_status",
            native_enum=False,
            length=32,
            values_callable=lambda members: [member.value for member in members],
        ),
        nullable=False,
        default=BooksPeriodStatus.OPEN,
        server_default="open",
    )
    locked_at: Mapped[Optional[datetime.datetime]] = mapped_column(DateTime, nullable=True)
    locked_by_user_id: Mapped[Optional[uuid.UUID]] = mapped_column(
        UUID(as_uuid=True),
        ForeignKey("users.id", ondelete="SET NULL"),
        nullable=True,
        index=True,
    )
    reopen_reason: Mapped[Optional[str]] = mapped_column(String(512), nullable=True)

    __table_args__ = (
        UniqueConstraint("team_id", "id", name="uq_books_periods_team_id_id"),
        UniqueConstraint(
            "period_from",
            "period_to",
            name="uq_books_periods_period_from_period_to",
        ),
        CheckConstraint(
            "status IN ('open', 'locked')",
            name="ck_books_periods_status",
        ),
        CheckConstraint(
            "period_from <= period_to",
            name="ck_books_periods_period_range",
        ),
    )


class BooksPeriodEvent(TenantOwnedMixin, UUIDPkMixin, Base):
    __tablename__ = "books_period_events"

    period_id: Mapped[uuid.UUID] = mapped_column(UUID(as_uuid=True), index=True)
    action: Mapped[BooksPeriodEventAction] = mapped_column(
        Enum(
            BooksPeriodEventAction,
            name="books_period_event_action",
            native_enum=False,
            length=32,
            values_callable=lambda members: [member.value for member in members],
        ),
    )
    actor_user_id: Mapped[Optional[uuid.UUID]] = mapped_column(
        UUID(as_uuid=True), ForeignKey("users.id", ondelete="RESTRICT"), index=True
    )
    reason: Mapped[Optional[str]] = mapped_column(String(512))
    # Legacy locks may have no recorded timestamp or actor.
    created_at: Mapped[Optional[datetime.datetime]] = mapped_column(DateTime)

    period: Mapped[BooksPeriod] = relationship()

    __table_args__ = (
        ForeignKeyConstraint(
            ["team_id", "period_id"],
            ["books_periods.team_id", "books_periods.id"],
            name="fk_books_period_events_period_tenant",
            ondelete="CASCADE",
        ),
        CheckConstraint(
            "action IN ('lock', 'reopen')",
            name="ck_books_period_events_action",
        ),
    )
