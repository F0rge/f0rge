"""Each person's saved Home page."""

from __future__ import annotations

import datetime
import uuid
from typing import Optional

from f0rge_db.crud import unit_of_work
from f0rge_db.organisation import current_tenant_id
from pydantic import ValidationError
from sqlalchemy import null, select
from sqlalchemy.dialects.postgresql import insert
from sqlalchemy.ext.asyncio import AsyncSession

from app.models.home_layout import HomeLayoutRecord
from app.schemas.home_widgets import HomeLayout, HomeLayoutWidget, HomeRunningLowRule


class HomeLayoutService:
    def __init__(self, db: AsyncSession) -> None:
        self.db = db

    async def get(self, user_id: uuid.UUID) -> HomeLayout:
        row = (
            await self.db.execute(
                select(HomeLayoutRecord.widgets, HomeLayoutRecord.running_low).where(
                    HomeLayoutRecord.team_id == current_tenant_id(),
                    HomeLayoutRecord.user_id == user_id,
                )
            )
        ).one_or_none()
        if row is None:
            return HomeLayout()
        return HomeLayout(widgets=_widgets(row.widgets), running_low=_rule(row.running_low))

    async def save(self, user_id: uuid.UUID, layout: HomeLayout) -> HomeLayout:
        values = layout.model_dump(mode="json")
        # SQL NULL, not a JSON null: no arrangement saved, the default page applies.
        values["widgets"] = null() if layout.widgets is None else values["widgets"]
        now = datetime.datetime.utcnow()
        statement = (
            insert(HomeLayoutRecord)
            .values(team_id=current_tenant_id(), user_id=user_id, **values)
            .on_conflict_do_update(
                constraint="uq_home_layouts_team_user",
                set_={**values, "updated_at": now},
            )
        )
        async with unit_of_work(self.db):
            await self.db.execute(statement)
        return layout


def _widgets(stored: object) -> Optional[list[HomeLayoutWidget]]:
    """A widget a later release retired is dropped, not an error."""
    if not isinstance(stored, list):
        return None
    widgets: list[HomeLayoutWidget] = []
    for item in stored:
        try:
            widget = HomeLayoutWidget.model_validate(item)
        except ValidationError:
            continue
        if all(w.key != widget.key for w in widgets):
            widgets.append(widget)
    return widgets


def _rule(stored: object) -> HomeRunningLowRule:
    try:
        return HomeRunningLowRule.model_validate(stored)
    except ValidationError:
        return HomeRunningLowRule()
