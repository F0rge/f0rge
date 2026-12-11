from __future__ import annotations

import uuid
from typing import Optional

from sqlalchemy import func, or_, select
from sqlalchemy.ext.asyncio import AsyncSession
from sqlalchemy.orm import aliased, selectinload

from app.models.customer import Customer
from app.models.delivery import Delivery, DeliveryLine, DeliveryStatus
from app.models.layby import Layby
from app.models.ops_commerce_order import OpsCommerceOrder
from app.models.pick import Pick, PickLine, PickSourceType, PickStatus
from app.models.sales_order import SalesOrder, SalesOrderLine
from app.models.tax_invoice import TaxInvoice
from f0rge_db.crud import BaseCRUD


class DeliveryCRUD(BaseCRUD):
    def __init__(self, db: AsyncSession) -> None:
        super().__init__(db)

    def _options(self) -> tuple:
        return (
            selectinload(Delivery.invoice).selectinload(TaxInvoice.customer),
            selectinload(Delivery.layby).selectinload(Layby.customer),
            selectinload(Delivery.sales_order).selectinload(SalesOrder.customer),
            selectinload(Delivery.location),
            selectinload(Delivery.lines).selectinload(DeliveryLine.sku),
        )

    async def get_by_id(
        self, delivery_id: uuid.UUID, *, for_update: bool = False
    ) -> Optional[Delivery]:
        statement = select(Delivery).where(Delivery.id == delivery_id)
        if for_update:
            # Eagerly reloading source relationships with populate_existing would
            # expire their lines after the service has locked and loaded them.
            statement = (
                statement.options(selectinload(Delivery.lines))
                .with_for_update()
                .execution_options(populate_existing=True)
            )
        else:
            statement = statement.options(*self._options())
        return (await self.db.execute(statement)).scalar_one_or_none()

    async def lock_storefront_handoff(self, sales_order_id: uuid.UUID) -> None:
        await self.db.execute(
            select(OpsCommerceOrder.id)
            .where(OpsCommerceOrder.sales_order_id == sales_order_id)
            .order_by(OpsCommerceOrder.id)
            .with_for_update()
        )

    async def lock_invoice_origins(self, invoice_id: uuid.UUID) -> None:
        for model in (Layby, SalesOrder):
            await self.db.execute(
                select(model.id)
                .where(model.invoice_id == invoice_id)
                .order_by(model.id)
                .with_for_update()
            )

    async def lock_kit_picks(
        self,
        *,
        sku_ids: set[uuid.UUID],
        invoice_id: Optional[uuid.UUID] = None,
        layby_id: Optional[uuid.UUID] = None,
        sales_order_id: Optional[uuid.UUID] = None,
    ) -> list[Pick]:
        if not sku_ids:
            return []
        origins = []
        if layby_id is not None:
            origins.append(
                (Pick.source_type == PickSourceType.LAYBY) & (Pick.source_id == layby_id)
            )
        order_ids = (
            select(SalesOrder.id).where(SalesOrder.invoice_id == invoice_id)
            if invoice_id is not None
            else select(SalesOrder.id).where(SalesOrder.id == sales_order_id)
        )
        if sales_order_id is not None:
            origins.append(
                (Pick.source_type == PickSourceType.SALES_ORDER)
                & (Pick.source_id == sales_order_id)
            )
        if invoice_id is not None:
            origins.extend(
                (
                    Pick.invoice_id == invoice_id,
                    (Pick.source_type == PickSourceType.INVOICE) & (Pick.source_id == invoice_id),
                    (Pick.source_type == PickSourceType.LAYBY)
                    & Pick.source_id.in_(select(Layby.id).where(Layby.invoice_id == invoice_id)),
                    (Pick.source_type == PickSourceType.SALES_ORDER)
                    & Pick.source_id.in_(order_ids),
                )
            )
        if sales_order_id is not None or invoice_id is not None:
            order_line = select(SalesOrderLine.id).where(
                SalesOrderLine.sales_order_id.in_(order_ids)
                if invoice_id is not None and sales_order_id is None
                else SalesOrderLine.sales_order_id == sales_order_id
            )
            origins.append(Pick.sales_order_line_id.in_(order_line))

        rows = await self.db.scalars(
            select(Pick)
            .options(selectinload(Pick.lines).selectinload(PickLine.allocations))
            .where(or_(*origins), Pick.kit_sku_id.in_(sku_ids), Pick.status != PickStatus.CANCELLED)
            .order_by(Pick.id)
            .with_for_update()
            .execution_options(populate_existing=True)
        )
        return list(rows.all())

    def _list_options(self) -> tuple:
        """What a list item reads: the source document's number and customer, and the location."""
        return (
            selectinload(Delivery.invoice).selectinload(TaxInvoice.customer),
            selectinload(Delivery.layby).selectinload(Layby.customer),
            selectinload(Delivery.sales_order).selectinload(SalesOrder.customer),
            selectinload(Delivery.location),
        )

    async def list_by_ids(self, delivery_ids: list[uuid.UUID]) -> list[Delivery]:
        """Loaded for list items (no lines), like ``list_page``."""
        result = await self.db.execute(
            select(Delivery).options(*self._list_options()).where(Delivery.id.in_(delivery_ids))
        )
        return list(result.scalars().all())

    async def line_counts(self, delivery_ids: list[uuid.UUID]) -> dict[uuid.UUID, int]:
        if not delivery_ids:
            return {}
        rows = await self.db.execute(
            select(DeliveryLine.delivery_id, func.count())
            .where(DeliveryLine.delivery_id.in_(delivery_ids))
            .group_by(DeliveryLine.delivery_id)
        )
        return {delivery_id: count for delivery_id, count in rows}

    async def list_page(
        self,
        *,
        limit: int,
        offset: int,
        q: Optional[str] = None,
        status: Optional[DeliveryStatus] = None,
        line_sku_id: Optional[uuid.UUID] = None,
        line_description: Optional[str] = None,
    ) -> tuple[list[Delivery], int]:
        invoice_customer = aliased(Customer)
        layby_customer = aliased(Customer)
        so_customer = aliased(Customer)
        filters = []
        if q:
            pattern = f"%{q}%"
            filters.append(
                or_(
                    Delivery.delivery_number.ilike(pattern),
                    invoice_customer.name.ilike(pattern),
                    layby_customer.name.ilike(pattern),
                    so_customer.name.ilike(pattern),
                )
            )
        if status is not None:
            filters.append(Delivery.status == status)

        if line_sku_id is not None or line_description is not None:
            matches = select(DeliveryLine.id).where(DeliveryLine.delivery_id == Delivery.id)
            if line_sku_id is not None:
                matches = matches.where(DeliveryLine.sku_id == line_sku_id)
            if line_description is not None:
                matches = matches.where(
                    DeliveryLine.description.icontains(line_description, autoescape=True)
                )
            filters.append(matches.exists())

        count_stmt = (
            select(func.count(Delivery.id))
            .select_from(Delivery)
            .outerjoin(TaxInvoice, Delivery.invoice_id == TaxInvoice.id)
            .outerjoin(invoice_customer, TaxInvoice.customer_id == invoice_customer.id)
            .outerjoin(Layby, Delivery.layby_id == Layby.id)
            .outerjoin(layby_customer, Layby.customer_id == layby_customer.id)
            .outerjoin(SalesOrder, Delivery.sales_order_id == SalesOrder.id)
            .outerjoin(so_customer, SalesOrder.customer_id == so_customer.id)
        )
        if filters:
            count_stmt = count_stmt.where(*filters)
        total = await self.db.scalar(count_stmt) or 0

        stmt = (
            select(Delivery)
            .options(*self._list_options())
            .outerjoin(TaxInvoice, Delivery.invoice_id == TaxInvoice.id)
            .outerjoin(invoice_customer, TaxInvoice.customer_id == invoice_customer.id)
            .outerjoin(Layby, Delivery.layby_id == Layby.id)
            .outerjoin(layby_customer, Layby.customer_id == layby_customer.id)
            .outerjoin(SalesOrder, Delivery.sales_order_id == SalesOrder.id)
            .outerjoin(so_customer, SalesOrder.customer_id == so_customer.id)
        )
        if filters:
            stmt = stmt.where(*filters)
        stmt = (
            stmt.order_by(
                Delivery.created_at.desc(),
                Delivery.delivery_number.desc(),
            )
            .limit(limit)
            .offset(offset)
        )
        result = await self.db.execute(stmt)
        return list(result.scalars().unique().all()), total

    async def get_active_by_invoice_id(self, invoice_id: uuid.UUID) -> Optional[Delivery]:
        return (
            await self.db.execute(
                select(Delivery).where(
                    Delivery.invoice_id == invoice_id,
                    Delivery.status != DeliveryStatus.CANCELLED,
                )
            )
        ).scalar_one_or_none()

    async def get_active_by_layby_id(self, layby_id: uuid.UUID) -> Optional[Delivery]:
        return (
            await self.db.execute(
                select(Delivery).where(
                    Delivery.layby_id == layby_id,
                    Delivery.status != DeliveryStatus.CANCELLED,
                )
            )
        ).scalar_one_or_none()

    async def get_active_by_sales_order_id(self, sales_order_id: uuid.UUID) -> Optional[Delivery]:
        return (
            await self.db.execute(
                select(Delivery).where(
                    Delivery.sales_order_id == sales_order_id,
                    Delivery.status != DeliveryStatus.CANCELLED,
                )
            )
        ).scalar_one_or_none()

    async def get_next_delivery_number(self) -> str:
        from app.services.document_numbering import DocumentNumberingService

        return await DocumentNumberingService(self.db).allocate("delivery")
