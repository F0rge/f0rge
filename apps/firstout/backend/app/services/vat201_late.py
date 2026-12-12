"""Common ownership and destination rules for sales and purchase VAT."""

from __future__ import annotations

import datetime
import uuid

from sqlalchemy import Uuid, cast, func, select
from sqlalchemy.ext.asyncio import AsyncSession
from sqlalchemy.orm import aliased

from app.models.vat201_period import Vat201Period as Period
from app.models.vat201_period import Vat201PeriodStatus as Status
from f0rge_db.organisation import tenant_id_ctx


async def open_return(
    db: AsyncSession, start: datetime.date, end: datetime.date
) -> uuid.UUID | None:
    """An arbitrary date preview stays live. Only an exact open return can carry items."""
    return await db.scalar(
        select(Period.id).where(
            Period.team_id == tenant_id_ctx.get(),
            Period.period_from == start,
            Period.period_to == end,
            Period.status != Status.LOCKED,
        )
    )


def filed_ids(membership):
    # Reopening releases only that return's claims. An active later lock
    # still owns the items it carried, even if the original return reopens.
    ids = (
        select(func.jsonb_array_elements_text(membership).label("id"))
        .where(Period.team_id == tenant_id_ctx.get(), Period.status == Status.LOCKED)
        .subquery()
    )
    return select(cast(ids.c.id, Uuid))


def locked_sources(target_id: uuid.UUID | None = None):
    """Match each lock to its earliest later open return, or leave it waiting."""
    team = tenant_id_ctx.get()
    later = aliased(Period)
    target = (
        select(later.id)
        .where(
            later.team_id == team,
            later.status != Status.LOCKED,
            later.period_from > Period.period_to,
        )
        .order_by(later.period_from)
        .limit(1)
        .correlate(Period)
        .scalar_subquery()
    )
    query = select(
        Period.id.label("source_id"),
        Period.period_from.label("source_from"),
        Period.period_to.label("source_to"),
        Period.locked_at,
        target.label("target_id"),
        Period.snapshot_json["document_ids"].is_not(None).label("has_sales"),
        Period.snapshot_json["control"]["purchases"].is_not(None).label("has_purchases"),
        Period.snapshot_json["control"]["purchase_ids"].is_not(None).label("has_all_postings"),
    ).where(Period.team_id == team, Period.status == Status.LOCKED)
    if target_id is not None:
        query = query.where(target == target_id)
    return query.subquery()
