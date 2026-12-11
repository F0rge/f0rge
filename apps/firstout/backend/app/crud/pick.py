from __future__ import annotations

import uuid
from typing import Optional

from sqlalchemy import select
from sqlalchemy.ext.asyncio import AsyncSession
from sqlalchemy.orm import selectinload

from app.models.pick import Pick, PickAllocation, PickLine, PickSourceType, PickStatus
from f0rge_db.crud import BaseCRUD


class PickCRUD(BaseCRUD):
    def __init__(self, db: AsyncSession) -> None:
        super().__init__(db)

    def _options(self) -> tuple:
        return (
            selectinload(Pick.kit_sku),
            selectinload(Pick.customer),
            selectinload(Pick.staging_location),
            selectinload(Pick.invoice),
            selectinload(Pick.lines).selectinload(PickLine.sku),
            selectinload(Pick.lines)
            .selectinload(PickLine.allocations)
            .selectinload(PickAllocation.location),
        )

    async def get_by_id(
        self,
        pick_id: uuid.UUID,
        *,
        for_update: bool = False,
    ) -> Optional[Pick]:
        statement = select(Pick).options(*self._options()).where(Pick.id == pick_id)
        if for_update:
            statement = statement.with_for_update().execution_options(populate_existing=True)
        return (await self.db.execute(statement)).scalar_one_or_none()

    async def list_all(self) -> list[Pick]:
        result = await self.db.execute(
            select(Pick).options(*self._options()).order_by(Pick.created_at.desc())
        )
        return list(result.scalars().all())

    async def list_by_source_type(self, source_type: PickSourceType) -> list[Pick]:
        result = await self.db.execute(
            select(Pick)
            .options(*self._options())
            .where(Pick.source_type == source_type)
            .order_by(Pick.created_at.desc())
        )
        return list(result.scalars().all())

    async def get_active_by_sales_order_line_id(self, line_id: uuid.UUID) -> Optional[Pick]:
        return (
            await self.db.execute(
                select(Pick).where(
                    Pick.sales_order_line_id == line_id,
                    Pick.status != PickStatus.CANCELLED,
                )
            )
        ).scalar_one_or_none()

    async def lock_document_kit_picks(
        self,
        source_type: PickSourceType,
        source_id: uuid.UUID,
        line_keys: list[uuid.UUID],
    ) -> list[Pick]:
        key_column = (
            Pick.kit_sku_id if source_type == PickSourceType.LAYBY else Pick.sales_order_line_id
        )
        rows = await self.db.scalars(
            select(Pick)
            .options(*self._options())
            .where(
                Pick.source_type == source_type,
                Pick.source_id == source_id,
                Pick.kit_sku_id.is_not(None),
                key_column.in_(line_keys),
                Pick.status.in_((PickStatus.CONFIRMED, PickStatus.PICKING, PickStatus.STAGED)),
            )
            .order_by(Pick.id)
            .with_for_update()
            .execution_options(populate_existing=True)
        )
        return list(rows.all())

    async def get_next_pick_number(self) -> str:
        from app.services.document_numbering import DocumentNumberingService

        return await DocumentNumberingService(self.db).allocate("pick")
