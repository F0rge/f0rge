from __future__ import annotations

import calendar
import datetime
import uuid

from sqlalchemy import and_, func, or_, select
from sqlalchemy.exc import IntegrityError
from sqlalchemy.ext.asyncio import AsyncSession

from app.crud.books_period import BooksPeriodCRUD
from app.models.books_period import (
    BooksPeriod,
    BooksPeriodEvent,
    BooksPeriodEventAction,
    BooksPeriodStatus,
)
from app.models.membership import Membership
from app.models.user import User
from app.schemas.books_period import (
    BooksPeriodCreate,
    BooksPeriodDetailResponse,
    BooksPeriodEventResponse,
    BooksPeriodReopen,
    BooksPeriodResponse,
)
from f0rge_core.exceptions import ConflictError, NotFoundError, ValidationError
from f0rge_db.crud import unit_of_work
from f0rge_db.organisation import tenant_id_ctx


class BooksPeriodLockedError(ConflictError):
    """A posting dated in a locked books period. HTTP 409 like any ConflictError."""


async def assert_date_postable(db: AsyncSession, target_date: datetime.date) -> None:
    locked = await BooksPeriodCRUD(db).find_locked_covering(target_date)
    if locked is not None:
        raise BooksPeriodLockedError("Books period is locked for this date")


class BooksPeriodService:
    def __init__(self, db: AsyncSession) -> None:
        self.db = db
        self.crud = BooksPeriodCRUD(db)

    async def list(self) -> list[BooksPeriodResponse]:
        return [self._to_response(period) for period in await self.crud.list_all()]

    async def create(self, data: BooksPeriodCreate) -> BooksPeriodResponse:
        self._validate_range(data.period_from, data.period_to)
        existing = await self.crud.find_overlapping(data.period_from, data.period_to)
        if existing is not None:
            raise ConflictError("Books period overlaps an existing period")

        period = BooksPeriod(
            period_from=data.period_from,
            period_to=data.period_to,
            status=BooksPeriodStatus.OPEN,
        )
        try:
            async with unit_of_work(self.db):
                await self.crud.add_and_flush(period)
        except IntegrityError as exc:
            raise ConflictError("Books period overlaps an existing period") from exc
        return self._to_response(period)

    async def get(self, period_id: uuid.UUID) -> BooksPeriodDetailResponse:
        period = await self._get_or_404(period_id)
        events = await self.db.execute(
            select(BooksPeriodEvent, func.coalesce(User.display_name, User.email))
            .outerjoin(
                Membership,
                and_(
                    Membership.user_id == BooksPeriodEvent.actor_user_id,
                    Membership.team_id == BooksPeriodEvent.team_id,
                ),
            )
            .outerjoin(
                User,
                and_(
                    User.id == BooksPeriodEvent.actor_user_id,
                    or_(
                        User.team_id == BooksPeriodEvent.team_id,
                        Membership.id.is_not(None),
                    ),
                ),
            )
            .where(
                BooksPeriodEvent.team_id == period.team_id,
                BooksPeriodEvent.period_id == period.id,
            )
            .order_by(BooksPeriodEvent.created_at.desc().nulls_last(), BooksPeriodEvent.id.desc())
        )
        return BooksPeriodDetailResponse(
            **self._to_response(period).model_dump(),
            events=[
                BooksPeriodEventResponse(
                    id=event.id,
                    action=event.action,
                    actor_user_id=event.actor_user_id,
                    actor=actor,
                    created_at=event.created_at,
                    reason=event.reason,
                )
                for event, actor in events
            ],
        )

    async def lock(self, period_id: uuid.UUID, user_id: uuid.UUID) -> BooksPeriodResponse:
        async with unit_of_work(self.db):
            period = await self._get_or_404(period_id, for_update=True)
            if period.status == BooksPeriodStatus.LOCKED:
                raise ConflictError("Books period is already locked")
            self.apply_lock(period, user_id)
        return self._to_response(period)

    def apply_lock(self, period: BooksPeriod, user_id: uuid.UUID) -> None:
        """Stage a lock and its event for a new or row-locked period in the caller's transaction."""
        locked_at = datetime.datetime.utcnow()
        period.status = BooksPeriodStatus.LOCKED
        period.locked_at = locked_at
        period.locked_by_user_id = user_id
        self.db.add(
            BooksPeriodEvent(
                period=period,
                action=BooksPeriodEventAction.LOCK,
                actor_user_id=user_id,
                created_at=locked_at,
            )
        )

    async def lock_through(
        self, data: BooksPeriodCreate, user_id: uuid.UUID
    ) -> list[BooksPeriodResponse]:
        """Close a confirmed range atomically, retaining any existing period boundaries."""
        start, end = data.period_from, data.period_to
        self._validate_range(start, end)
        if (
            start.day != 1
            or end.day != calendar.monthrange(end.year, end.month)[1]
            or (end - start).days > 365
        ):
            raise ValidationError("Choose up to twelve complete months")
        locked = []
        try:
            async with unit_of_work(self.db):
                existing = await self.db.scalars(
                    select(BooksPeriod)
                    .where(
                        BooksPeriod.team_id == tenant_id_ctx.get(),
                        BooksPeriod.period_from <= end,
                        BooksPeriod.period_to >= start,
                    )
                    .order_by(BooksPeriod.period_from)
                    .with_for_update()
                    .execution_options(populate_existing=True)
                )
                periods = list(existing)
                if any(p.period_from < start or p.period_to > end for p in periods):
                    raise ConflictError(
                        "An existing books period crosses the selected dates. Choose a range that includes the whole period."
                    )
                cursor = start
                while cursor <= end:
                    if periods and periods[0].period_from == cursor:
                        period = periods.pop(0)
                    else:
                        stop = cursor.replace(day=calendar.monthrange(cursor.year, cursor.month)[1])
                        if periods:
                            stop = min(stop, periods[0].period_from - datetime.timedelta(days=1))
                        if stop < cursor:
                            raise ConflictError("Books periods overlap")
                        period = BooksPeriod(period_from=cursor, period_to=stop)
                        self.db.add(period)
                    if period.status != BooksPeriodStatus.LOCKED:
                        self.apply_lock(period, user_id)
                    locked.append(period)
                    if period.period_to == end:
                        break
                    cursor = period.period_to + datetime.timedelta(days=1)
                await self.db.flush()
        except IntegrityError as exc:
            raise ConflictError("Books period overlaps an existing period") from exc
        return [self._to_response(p) for p in locked]

    async def reopen(
        self, period_id: uuid.UUID, user_id: uuid.UUID, data: BooksPeriodReopen
    ) -> BooksPeriodResponse:
        reason = data.reason.strip()
        if not reason:
            raise ValidationError("reason is required")
        async with unit_of_work(self.db):
            period = await self._get_or_404(period_id, for_update=True)
            if period.status != BooksPeriodStatus.LOCKED:
                raise ConflictError("Books period is not locked")
            period.status = BooksPeriodStatus.OPEN
            period.reopen_reason = reason
            period.locked_at = None
            period.locked_by_user_id = None
            self.db.add(
                BooksPeriodEvent(
                    period=period,
                    action=BooksPeriodEventAction.REOPEN,
                    actor_user_id=user_id,
                    created_at=datetime.datetime.utcnow(),
                    reason=reason,
                )
            )
        return self._to_response(period)

    async def _get_or_404(self, period_id: uuid.UUID, *, for_update: bool = False) -> BooksPeriod:
        period = await self.crud.get_by_id(period_id, for_update=for_update)
        if period is None:
            raise NotFoundError("Books period not found")
        return period

    @staticmethod
    def _validate_range(period_from: datetime.date, period_to: datetime.date) -> None:
        if period_from > period_to:
            raise ValidationError("period_from must be on or before period_to")

    @staticmethod
    def _to_response(period: BooksPeriod) -> BooksPeriodResponse:
        return BooksPeriodResponse(
            id=period.id,
            period_from=period.period_from,
            period_to=period.period_to,
            status=period.status,
            locked_at=period.locked_at,
            locked_by_user_id=period.locked_by_user_id,
            reopen_reason=period.reopen_reason,
            created_at=period.created_at,
            updated_at=period.updated_at,
        )
