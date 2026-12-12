from __future__ import annotations

import uuid
from typing import Optional

from sqlalchemy import func, or_, select
from sqlalchemy.ext.asyncio import AsyncSession
from sqlalchemy.orm import selectinload

from app.models.stock_return import StockReturn, StockReturnLine, StockReturnStatus
from app.models.tax_invoice import TaxInvoice
from f0rge_db.crud import BaseCRUD


class StockReturnCRUD(BaseCRUD):
    def __init__(self, db: AsyncSession) -> None:
        super().__init__(db)

    async def get_by_id(
        self, return_id: uuid.UUID, *, for_update: bool = False
    ) -> Optional[StockReturn]:
        stmt = (
            select(StockReturn)
            .options(
                selectinload(StockReturn.invoice),
                selectinload(StockReturn.location),
                selectinload(StockReturn.lines).selectinload(StockReturnLine.invoice_line),
                selectinload(StockReturn.lines).selectinload(StockReturnLine.sku),
            )
            .where(StockReturn.id == return_id)
        )
        if for_update:
            stmt = stmt.execution_options(populate_existing=True).with_for_update()
        return (await self.db.execute(stmt)).scalar_one_or_none()

    async def list_all(self) -> list[StockReturn]:
        result = await self.db.execute(
            select(StockReturn)
            .options(
                selectinload(StockReturn.invoice),
                selectinload(StockReturn.location),
                selectinload(StockReturn.lines).selectinload(StockReturnLine.invoice_line),
                selectinload(StockReturn.lines).selectinload(StockReturnLine.sku),
            )
            .order_by(StockReturn.created_at.desc())
        )
        return list(result.scalars().all())

    async def list_page(
        self,
        *,
        limit: int,
        offset: int,
        q: Optional[str] = None,
        status: Optional[StockReturnStatus] = None,
    ) -> tuple[list[StockReturn], int]:
        filters = []
        if q:
            pattern = f"%{q}%"
            filters.append(
                or_(
                    StockReturn.return_number.ilike(pattern),
                    TaxInvoice.invoice_number.ilike(pattern),
                )
            )
        if status is not None:
            filters.append(StockReturn.status == status)

        count_stmt = select(func.count(StockReturn.id)).join(
            TaxInvoice, StockReturn.invoice_id == TaxInvoice.id
        )
        if filters:
            count_stmt = count_stmt.where(*filters)
        total = await self.db.scalar(count_stmt) or 0

        stmt = (
            select(StockReturn)
            .options(
                selectinload(StockReturn.invoice),
                selectinload(StockReturn.location),
            )
            .join(TaxInvoice, StockReturn.invoice_id == TaxInvoice.id)
        )
        if filters:
            stmt = stmt.where(*filters)
        stmt = (
            stmt.order_by(
                StockReturn.created_at.desc(),
                StockReturn.return_number.desc(),
            )
            .limit(limit)
            .offset(offset)
        )
        result = await self.db.execute(stmt)
        return list(result.scalars().unique().all()), total

    async def list_by_ids(self, return_ids: list[uuid.UUID]) -> list[StockReturn]:
        """Loaded for list items, like ``list_page``."""
        result = await self.db.execute(
            select(StockReturn)
            .options(selectinload(StockReturn.invoice), selectinload(StockReturn.location))
            .where(StockReturn.id.in_(return_ids))
        )
        return list(result.scalars().all())

    async def get_active_by_invoice_id(self, invoice_id: uuid.UUID) -> Optional[StockReturn]:
        return (
            await self.db.execute(
                select(StockReturn).where(
                    StockReturn.invoice_id == invoice_id,
                    StockReturn.status != StockReturnStatus.CANCELLED,
                )
            )
        ).scalar_one_or_none()

    async def returned_qty_by_invoice_line(self, invoice_id: uuid.UUID) -> dict[uuid.UUID, int]:
        """Quantities taken back by completed returns, per invoice line (drafts don't count)."""
        rows = await self.db.execute(
            select(StockReturnLine.invoice_line_id, func.sum(StockReturnLine.qty))
            .join(StockReturn, StockReturn.id == StockReturnLine.return_id)
            .where(
                StockReturn.invoice_id == invoice_id,
                StockReturn.status == StockReturnStatus.COMPLETED,
            )
            .group_by(StockReturnLine.invoice_line_id)
        )
        return {line_id: int(qty) for line_id, qty in rows.all()}

    async def get_next_return_number(self) -> str:
        from app.services.document_numbering import DocumentNumberingService

        return await DocumentNumberingService(self.db).allocate("stock_return")
