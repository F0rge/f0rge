from __future__ import annotations

import uuid
from typing import Optional

from sqlalchemy import or_, select
from sqlalchemy.ext.asyncio import AsyncSession
from sqlalchemy.orm import load_only, selectinload

from app.models.pick import (
    PICK_COMMITMENT_STATUSES,
    Pick,
    PickAllocation,
    PickLine,
    PickSourceType,
    PickStatus,
)
from app.models.transfer import Transfer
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

    async def list_all(
        self,
        source_type: Optional[PickSourceType] = None,
        *,
        open_only: bool = False,
        exclude_status: Optional[list[PickStatus]] = None,
    ) -> list[Pick]:
        stmt = select(Pick).options(*self._options()).order_by(Pick.created_at.desc())
        if source_type is not None:
            stmt = stmt.where(Pick.source_type == source_type)
        if exclude_status:
            stored_exclusions = set(exclude_status)
            if (
                PickStatus.STAGED in stored_exclusions
                and PickStatus.PICKING not in stored_exclusions
            ):
                # Legacy staged picks with transfers can still be picking.
                stored_exclusions.remove(PickStatus.STAGED)
                has_transfer = select(Transfer.id).where(Transfer.pick_id == Pick.id).exists()
                stmt = stmt.where(or_(Pick.status != PickStatus.STAGED, has_transfer))
            if stored_exclusions:
                stmt = stmt.where(Pick.status.not_in(stored_exclusions))
        if open_only:
            stmt = stmt.where(Pick.status != PickStatus.CANCELLED, Pick.invoice_id.is_(None))
        return list((await self.db.execute(stmt)).scalars().all())

    async def list_by_ids(self, pick_ids: list[uuid.UUID]) -> list[Pick]:
        result = await self.db.execute(
            select(Pick).options(*self._options()).where(Pick.id.in_(pick_ids))
        )
        return list(result.scalars().all())

    async def staging_by_ids(self, pick_ids: list[uuid.UUID]) -> list[Pick]:
        if not pick_ids:
            return []
        statement = (
            select(Pick)
            .options(
                load_only(Pick.status, Pick.staging_location_id),
                selectinload(Pick.lines)
                .load_only(PickLine.sku_id, PickLine.qty_needed)
                .selectinload(PickLine.allocations)
                .load_only(PickAllocation.location_id, PickAllocation.qty),
            )
            .where(Pick.id.in_(pick_ids))
        )
        return list((await self.db.scalars(statement)).all())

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
                Pick.status.in_(PICK_COMMITMENT_STATUSES),
            )
            .order_by(Pick.id)
            .with_for_update()
            .execution_options(populate_existing=True)
        )
        return list(rows.all())

    async def get_next_pick_number(self) -> str:
        from app.services.document_numbering import DocumentNumberingService

        return await DocumentNumberingService(self.db).allocate("pick")
