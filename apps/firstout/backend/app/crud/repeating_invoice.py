from __future__ import annotations

import datetime
import uuid
from typing import Optional

from sqlalchemy import select
from sqlalchemy.ext.asyncio import AsyncSession
from sqlalchemy.orm import selectinload

from app.models.repeating_invoice import RepeatingInvoice
from f0rge_db.crud import BaseCRUD


class RepeatingInvoiceCRUD(BaseCRUD):
    def __init__(self, db: AsyncSession) -> None:
        super().__init__(db)

    async def get_by_id(
        self, schedule_id: uuid.UUID, *, for_update: bool = False
    ) -> Optional[RepeatingInvoice]:
        statement = (
            select(RepeatingInvoice)
            .options(selectinload(RepeatingInvoice.lines), selectinload(RepeatingInvoice.customer))
            .where(RepeatingInvoice.id == schedule_id)
            .execution_options(populate_existing=True)
        )
        if for_update:
            statement = statement.with_for_update()
        return (await self.db.execute(statement)).scalar_one_or_none()

    async def next_date(self, schedule_id: uuid.UUID) -> Optional[datetime.date]:
        return await self.db.scalar(
            select(RepeatingInvoice.next_date).where(RepeatingInvoice.id == schedule_id)
        )

    async def list_by_ids(self, schedule_ids: list[uuid.UUID]) -> list[RepeatingInvoice]:
        result = await self.db.execute(
            select(RepeatingInvoice)
            .options(selectinload(RepeatingInvoice.lines), selectinload(RepeatingInvoice.customer))
            .where(RepeatingInvoice.id.in_(schedule_ids))
        )
        return list(result.scalars().all())

    async def list_all(self) -> list[RepeatingInvoice]:
        result = await self.db.execute(
            select(RepeatingInvoice)
            .options(selectinload(RepeatingInvoice.lines), selectinload(RepeatingInvoice.customer))
            .order_by(RepeatingInvoice.next_date, RepeatingInvoice.created_at)
        )
        return list(result.scalars().all())
