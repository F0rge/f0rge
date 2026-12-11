from __future__ import annotations

import uuid
from typing import Optional

from sqlalchemy import Row, select
from sqlalchemy.ext.asyncio import AsyncSession
from sqlalchemy.orm import selectinload

from app.models.proforma import Proforma
from f0rge_db.crud import BaseCRUD
from f0rge_db.organisation import current_tenant_id


class ProformaCRUD(BaseCRUD):
    def __init__(self, db: AsyncSession) -> None:
        super().__init__(db)

    async def get_by_id(
        self, proforma_id: uuid.UUID, *, for_update: bool = False
    ) -> Optional[Proforma]:
        statement = (
            select(Proforma)
            .options(selectinload(Proforma.supplier))
            .where(Proforma.id == proforma_id)
        )
        if for_update:
            statement = statement.with_for_update().execution_options(populate_existing=True)
        return (await self.db.execute(statement)).scalar_one_or_none()

    async def list_options(self, supplier_id: Optional[uuid.UUID]) -> list[Row]:
        stmt = (
            select(
                Proforma.id,
                Proforma.supplier_id,
                Proforma.invoice_number,
                Proforma.invoice_date,
                Proforma.is_archived,
            )
            .where(Proforma.team_id == current_tenant_id(), Proforma.is_archived.is_(False))
            .order_by(Proforma.invoice_date.desc(), Proforma.invoice_number)
        )
        if supplier_id is not None:
            stmt = stmt.where(Proforma.supplier_id == supplier_id)
        return list((await self.db.execute(stmt)).all())

    async def list_by_ids(self, proforma_ids: list[uuid.UUID]) -> list[Proforma]:
        result = await self.db.execute(
            select(Proforma)
            .options(selectinload(Proforma.supplier))
            .where(Proforma.id.in_(proforma_ids))
        )
        return list(result.scalars().all())

    async def list_all(self) -> list[Proforma]:
        result = await self.db.execute(
            select(Proforma)
            .options(selectinload(Proforma.supplier))
            .order_by(Proforma.invoice_date.desc(), Proforma.invoice_number)
        )
        return list(result.scalars().all())
