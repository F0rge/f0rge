from __future__ import annotations

import uuid
from decimal import Decimal
from collections.abc import Collection
from typing import Optional

from sqlalchemy import func, or_, select, text, tuple_
from sqlalchemy.ext.asyncio import AsyncSession
from sqlalchemy.orm import joinedload, selectinload

from app.models.inventory import LocationStock, SkuStock
from app.models.location import Location
from app.models.purchase_order import PoLine, PurchaseOrder, PurchaseOrderStatus
from app.models.supplier import Supplier
from f0rge_db.crud import BaseCRUD
from f0rge_db.organisation import current_tenant_id


class PurchaseOrderCRUD(BaseCRUD):
    def __init__(self, db: AsyncSession) -> None:
        super().__init__(db)

    async def get_by_id(
        self, po_id: uuid.UUID, *, for_update: bool = False
    ) -> Optional[PurchaseOrder]:
        stmt = (
            select(PurchaseOrder)
            .options(
                selectinload(PurchaseOrder.supplier),
                selectinload(PurchaseOrder.lines).selectinload(PoLine.sku),
                selectinload(PurchaseOrder.bills),
            )
            .where(PurchaseOrder.id == po_id)
        )
        if for_update:
            stmt = stmt.with_for_update().execution_options(populate_existing=True)
        return (await self.db.execute(stmt)).scalar_one_or_none()

    async def list_all(
        self,
        *,
        statuses: Optional[Collection[PurchaseOrderStatus]] = None,
        include_imported: bool = True,
    ) -> list[PurchaseOrder]:
        """Loaded for list items (supplier and lines), newest first like ``list_page``."""
        stmt = select(PurchaseOrder).options(
            selectinload(PurchaseOrder.supplier), selectinload(PurchaseOrder.lines)
        )
        if statuses is not None:
            stmt = stmt.where(PurchaseOrder.status.in_(statuses))
        if not include_imported:
            stmt = stmt.where(PurchaseOrder.is_archive.is_(False))
        result = await self.db.execute(
            stmt.order_by(PurchaseOrder.created_at.desc(), PurchaseOrder.po_number.desc())
        )
        return list(result.scalars().all())

    async def list_page(
        self,
        *,
        limit: int,
        offset: int,
        q: Optional[str] = None,
        status: Optional[PurchaseOrderStatus] = None,
        needs_skus: bool = False,
    ) -> tuple[list[PurchaseOrder], int]:
        filters = []
        if q:
            pattern = f"%{q}%"
            filters.append(
                or_(
                    PurchaseOrder.po_number.ilike(pattern),
                    Supplier.name.ilike(pattern),
                )
            )
        if status is not None:
            filters.append(PurchaseOrder.status == status)
        if needs_skus:
            filters.append(
                PurchaseOrder.id.in_(select(PoLine.po_id).where(PoLine.sku_id.is_(None)))
            )

        count_stmt = select(func.count(PurchaseOrder.id)).join(
            Supplier, PurchaseOrder.supplier_id == Supplier.id
        )
        if filters:
            count_stmt = count_stmt.where(*filters)
        total = await self.db.scalar(count_stmt) or 0

        stmt = (
            select(PurchaseOrder)
            .options(
                selectinload(PurchaseOrder.supplier),
                selectinload(PurchaseOrder.lines),
            )
            .join(Supplier, PurchaseOrder.supplier_id == Supplier.id)
        )
        if filters:
            stmt = stmt.where(*filters)
        stmt = (
            stmt.order_by(
                PurchaseOrder.created_at.desc(),
                PurchaseOrder.po_number.desc(),
            )
            .limit(limit)
            .offset(offset)
        )
        result = await self.db.execute(stmt)
        return list(result.scalars().unique().all()), total

    async def list_received_dated(self) -> list[PurchaseOrder]:
        result = await self.db.execute(
            select(PurchaseOrder)
            .options(
                selectinload(PurchaseOrder.supplier),
                selectinload(PurchaseOrder.lines).selectinload(PoLine.sku),
            )
            .where(
                PurchaseOrder.status == PurchaseOrderStatus.RECEIVED,
                PurchaseOrder.ordered_at.isnot(None),
                PurchaseOrder.received_at.isnot(None),
            )
            .order_by(PurchaseOrder.received_at, PurchaseOrder.po_number)
        )
        return list(result.scalars().unique().all())

    async def get_next_po_number(self) -> str:
        from app.services.document_numbering import DocumentNumberingService

        return await DocumentNumberingService(self.db).allocate("purchase_order")

    async def latest_fx_to_zar_for_supplier(self, supplier_id: uuid.UUID) -> Optional[Decimal]:
        result = await self.db.execute(
            select(PurchaseOrder.fx_to_zar)
            .where(
                PurchaseOrder.supplier_id == supplier_id,
                PurchaseOrder.fx_to_zar.isnot(None),
                PurchaseOrder.fx_to_zar > 0,
            )
            .order_by(
                PurchaseOrder.landed_at.desc().nulls_last(),
                PurchaseOrder.updated_at.desc(),
            )
            .limit(1)
        )
        return result.scalar_one_or_none()

    async def latest_factory_unit_amounts_by_sku_and_supplier(
        self,
        sku_suppliers: list[tuple[uuid.UUID, uuid.UUID]],
    ) -> dict[tuple[uuid.UUID, uuid.UUID], Decimal]:
        if not sku_suppliers:
            return {}
        team_id = current_tenant_id()
        result = await self.db.execute(
            select(
                PoLine.sku_id,
                PurchaseOrder.supplier_id,
                PoLine.factory_unit_amount,
                PurchaseOrder.proforma_id,
            )
            .join(PurchaseOrder, PoLine.po_id == PurchaseOrder.id)
            .where(
                PoLine.team_id == team_id,
                PurchaseOrder.team_id == team_id,
                tuple_(PoLine.sku_id, PurchaseOrder.supplier_id).in_(sku_suppliers),
                PoLine.factory_unit_amount > 0,
                PurchaseOrder.is_archive.is_(False),
                PurchaseOrder.status.not_in(
                    (PurchaseOrderStatus.PENDING_APPROVAL, PurchaseOrderStatus.REJECTED)
                ),
            )
            .distinct(PoLine.sku_id, PurchaseOrder.supplier_id)
            .order_by(
                PoLine.sku_id,
                PurchaseOrder.supplier_id,
                PurchaseOrder.created_at.desc(),
                PoLine.id,
            )
        )
        # Older reorders wrote 1 without a proforma when the factory price was missing.
        # These lines have no provenance distinguishing the fallback from a quoted 1.
        return {
            (sku_id, supplier_id): amount
            for sku_id, supplier_id, amount, proforma_id in result.all()
            if amount != 1 or proforma_id is not None
        }


class SkuStockCRUD(BaseCRUD):
    def __init__(self, db: AsyncSession) -> None:
        super().__init__(db)

    async def get_by_sku_id(self, sku_id: uuid.UUID) -> Optional[SkuStock]:
        return (
            await self.db.execute(select(SkuStock).where(SkuStock.sku_id == sku_id))
        ).scalar_one_or_none()

    async def list_with_movement(self) -> list[SkuStock]:
        result = await self.db.execute(
            select(SkuStock)
            .options(joinedload(SkuStock.sku))
            .where(SkuStock.on_order > 0)
            .execution_options(populate_existing=True)
        )
        return list(result.unique().scalars().all())


class LocationStockCRUD(BaseCRUD):
    def __init__(self, db: AsyncSession) -> None:
        super().__init__(db)

    async def get_by_sku_and_location(
        self,
        sku_id: uuid.UUID,
        location_id: uuid.UUID,
    ) -> Optional[LocationStock]:
        return (
            await self.db.execute(
                select(LocationStock)
                .options(selectinload(LocationStock.location))
                .where(
                    LocationStock.sku_id == sku_id,
                    LocationStock.location_id == location_id,
                )
            )
        ).scalar_one_or_none()

    async def lock_for_movement(
        self, sku_id: uuid.UUID, location_id: uuid.UUID
    ) -> Optional[LocationStock]:
        # A first receipt has no balance row to lock. Serialize both insertion and
        # updates for this pair, including the bin totals and weighted cost.
        await self.db.execute(
            text("SELECT pg_advisory_xact_lock(hashtextextended(:key, 0))"),
            {"key": f"firstout:stock:{location_id}:{sku_id}"},
        )
        return await self.db.scalar(
            select(LocationStock)
            .where(LocationStock.sku_id == sku_id, LocationStock.location_id == location_id)
            .with_for_update()
            .execution_options(populate_existing=True)
        )

    async def list_by_location_id(self, location_id: uuid.UUID) -> list[LocationStock]:
        result = await self.db.execute(
            select(LocationStock).where(LocationStock.location_id == location_id)
        )
        return list(result.scalars().all())

    async def list_by_sku_id(self, sku_id: uuid.UUID) -> list[LocationStock]:
        result = await self.db.execute(
            select(LocationStock)
            .options(selectinload(LocationStock.location))
            .where(LocationStock.sku_id == sku_id, LocationStock.on_hand > 0)
        )
        return list(result.scalars().all())

    async def list_with_on_hand(self) -> list[LocationStock]:
        result = await self.db.execute(
            select(LocationStock)
            .options(
                joinedload(LocationStock.sku),
                joinedload(LocationStock.location),
            )
            .where(LocationStock.on_hand > 0)
            .execution_options(populate_existing=True)
        )
        return list(result.unique().scalars().all())

    async def on_hand_locations_by_sku_id(
        self, sku_ids: Optional[list[uuid.UUID]] = None
    ) -> dict[uuid.UUID, list[tuple[uuid.UUID, str, Decimal]]]:
        if sku_ids == []:
            return {}
        team_id = current_tenant_id()
        statement = (
            select(LocationStock.sku_id, Location.id, Location.name, LocationStock.on_hand)
            .join(Location, Location.id == LocationStock.location_id)
            .where(
                LocationStock.team_id == team_id,
                Location.team_id == team_id,
                LocationStock.on_hand > 0,
            )
            .order_by(Location.name, Location.id)
        )
        if sku_ids is not None:
            statement = statement.where(LocationStock.sku_id.in_(sku_ids))
        result = await self.db.execute(statement)
        grouped: dict[uuid.UUID, list[tuple[uuid.UUID, str, Decimal]]] = {}
        for sku_id, location_id, location_name, on_hand in result:
            grouped.setdefault(sku_id, []).append((location_id, location_name, on_hand))
        return grouped

    async def on_hand_cost_pairs(
        self, sku_ids: list[uuid.UUID]
    ) -> dict[uuid.UUID, list[tuple[Decimal, Optional[Decimal]]]]:
        if not sku_ids:
            return {}
        result = await self.db.execute(
            select(
                LocationStock.sku_id,
                LocationStock.on_hand,
                LocationStock.unit_cost_zar,
            ).where(
                LocationStock.sku_id.in_(sku_ids),
                LocationStock.on_hand > 0,
            )
        )
        grouped: dict[uuid.UUID, list[tuple[Decimal, Optional[Decimal]]]] = {}
        for sku_id, on_hand, unit_cost in result.all():
            grouped.setdefault(sku_id, []).append((Decimal(on_hand), unit_cost))
        return grouped

    async def list_for_sku_ids(self, sku_ids: list[uuid.UUID]) -> list[LocationStock]:
        if not sku_ids:
            return []
        result = await self.db.execute(
            select(LocationStock)
            .options(selectinload(LocationStock.location))
            .where(LocationStock.sku_id.in_(sku_ids))
        )
        return list(result.scalars().all())
