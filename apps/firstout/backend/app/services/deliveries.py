from __future__ import annotations

import datetime
import uuid
from collections import Counter
from typing import Optional, Union

from sqlalchemy import select
from sqlalchemy.ext.asyncio import AsyncSession

from app.shop_dates import shop_today
from app.crud.delivery import DeliveryCRUD
from app.crud.layby import LaybyCRUD
from app.crud.location import LocationCRUD
from app.crud.sales_order import SalesOrderCRUD
from app.crud.sku import SkuCRUD
from app.crud.stock_return import StockReturnCRUD
from app.crud.tax_invoice import TaxInvoiceCRUD
from app.crud.transfer import TransferCRUD
from app.exceptions import DeliveryRebookingRequired, DeliveryStagingConflict
from app.models.delivery import (
    Delivery,
    DeliveryLine,
    DeliverySourceType,
    DeliveryStatus,
)
from app.models.layby import Layby, LaybyLine, LaybyStatus
from app.models.pick import Pick, PickSourceType, PickStatus
from app.models.sales_order import SalesOrder, SalesOrderLine, SalesOrderStatus
from app.models.location import Location
from app.models.tax_invoice import InvoiceLine, TaxInvoice
from app.models.transfer import Transfer
from app.schemas.delivery import (
    DeliveryComplete,
    DeliveryCreate,
    DeliveryLineResponse,
    DeliveryListItem,
    DeliveryPack,
    DeliveryResponse,
    DeliveryTrackingUpdate,
)
from app.schemas.page import Page, PageParams
from app.services.pick_staging import staging_coverage
from app.services.storefront_fulfillment import StorefrontFulfillmentService
from app.services.settlement import assert_invoice_fulfillable
from f0rge_core.exceptions import ConflictError, NotFoundError, ValidationError
from f0rge_db.crud import unit_of_work


DeliverySource = Union[TaxInvoice, Layby, SalesOrder]
SourceLine = Union[InvoiceLine, LaybyLine, SalesOrderLine]
SkuQuantities = Counter[Optional[uuid.UUID]]


class DeliveriesService:
    def __init__(self, db: AsyncSession) -> None:
        self.db = db
        self.crud = DeliveryCRUD(db)
        self.invoice_crud = TaxInvoiceCRUD(db)
        self.layby_crud = LaybyCRUD(db)
        self.sales_order_crud = SalesOrderCRUD(db)
        self.location_crud = LocationCRUD(db)
        self.sku_crud = SkuCRUD(db)

    async def list(
        self,
        params: PageParams,
        status: Optional[DeliveryStatus] = None,
        line_sku_id: Optional[uuid.UUID] = None,
        line_description: Optional[str] = None,
    ) -> Page[DeliveryListItem]:
        rows, total = await self.crud.list_page(
            limit=params.limit,
            offset=params.offset,
            q=params.q,
            status=status,
            line_sku_id=line_sku_id,
            line_description=line_description,
        )
        return Page(items=await self._list_items(rows), total=total)

    async def list_by_ids(self, delivery_ids: list[uuid.UUID]) -> list[DeliveryListItem]:
        return await self._list_items(await self.crud.list_by_ids(delivery_ids))

    async def _list_items(self, rows: list[Delivery]) -> list[DeliveryListItem]:
        counts = await self.crud.line_counts([row.id for row in rows])
        return [self._to_list_item(row, counts.get(row.id, 0)) for row in rows]

    async def get(self, delivery_id: uuid.UUID) -> DeliveryResponse:
        return self._to_response(await self._get_or_404(delivery_id))

    async def create(self, data: DeliveryCreate, user_id: uuid.UUID) -> DeliveryResponse:
        async with unit_of_work(self.db):
            delivery = await self._prepare_delivery(data, user_id)
            await self._save_delivery(delivery)
        return self._to_response(await self._get_or_404(delivery.id))

    async def create_from_pick(
        self, data: DeliveryCreate, user_id: uuid.UUID, lines_override: list[DeliveryLine]
    ) -> None:
        async with unit_of_work(self.db):
            try:
                delivery = await self._prepare_delivery(data, user_id, lines_override)
            except DeliveryStagingConflict:
                # The pick transition succeeded. A later receipt can create its delivery.
                return
            await self._save_delivery(delivery)

    async def _save_delivery(self, delivery: Delivery) -> None:
        delivery.delivery_number = await self.crud.get_next_delivery_number()
        await self.crud.add_and_flush(delivery)

    async def _prepare_delivery(
        self,
        data: DeliveryCreate,
        user_id: uuid.UUID,
        lines_override: Optional[list[DeliveryLine]] = None,
    ) -> Delivery:
        location = await self.location_crud.get_by_id(data.location_id)
        if location is None:
            raise NotFoundError("Location not found")
        if location.is_archived:
            raise ConflictError("Cannot deliver from archived location")

        source = await self._lock_source(data)
        picks = await self._assert_kit_staging(data, source)
        if picks and lines_override is not None:
            source_lines = await self._source_quantities(source)
            expected = await self._full_pick_quantities(source, source_lines, picks)
            if expected is None or self._delivery_quantities(lines_override) != expected:
                lines_override = None

        if isinstance(source, TaxInvoice):
            return await self._create_from_invoice(data, user_id, lines_override, invoice=source)
        if isinstance(source, Layby):
            return await self._create_from_layby(data, user_id, lines_override, layby=source)
        return await self._create_from_sales_order(data, user_id, lines_override, order=source)

    async def _lock_source(self, data: Union[Delivery, DeliveryCreate]) -> DeliverySource:
        if data.invoice_id is not None:
            await self.crud.lock_invoice_origins(data.invoice_id)
            invoice = await self.invoice_crud.get_by_id(data.invoice_id, for_update=True)
            if invoice is None:
                raise NotFoundError("Invoice not found")
            return invoice

        source: Optional[Union[Layby, SalesOrder]]
        if data.layby_id is not None:
            source = await self.layby_crud.get_by_id(data.layby_id, for_update=True)
            if source is None:
                raise NotFoundError("Layby not found")
        else:
            assert data.sales_order_id is not None
            source = await self.sales_order_crud.get_by_id(data.sales_order_id, for_update=True)
            if source is None:
                raise NotFoundError("Sales order not found")
        if source.invoice_id is not None:
            await self.db.execute(
                select(TaxInvoice.id).where(TaxInvoice.id == source.invoice_id).with_for_update()
            )
        return source

    async def _assert_kit_staging(
        self, data: Union[Delivery, DeliveryCreate], source: DeliverySource
    ) -> list[Pick]:
        if isinstance(source, TaxInvoice):
            returned = await StockReturnCRUD(self.db).returned_qty_by_invoice_line(source.id)
            sku_ids = {
                line.sku_id
                for line in source.lines
                if line.sku_id is not None and line.qty > returned.get(line.id, 0)
            }
            invoice_id = source.id
        else:
            sku_ids = {line.sku_id for line in source.lines if line.sku_id is not None}
            invoice_id = source.invoice_id
        picks = await self.crud.lock_kit_picks(
            sku_ids=sku_ids,
            invoice_id=invoice_id,
            layby_id=data.layby_id,
            sales_order_id=data.sales_order_id,
        )
        by_pick: dict[uuid.UUID, list[Transfer]] = {pick.id: [] for pick in picks}
        for transfer in await TransferCRUD(self.db).list_by_pick_ids(list(by_pick)):
            assert transfer.pick_id is not None
            by_pick[transfer.pick_id].append(transfer)
        for pick in picks:
            destination = pick.staging_location_id
            coverage = (
                staging_coverage(pick, destination, by_pick[pick.id])
                if destination is not None and pick.status == PickStatus.STAGED
                else None
            )
            if coverage is None or not coverage.ready:
                raise DeliveryStagingConflict(
                    f"Finish staging pick {pick.number} before continuing this delivery. "
                    "Retry staging if a transfer was cancelled."
                )
        if len({pick.staging_location_id for pick in picks}) > 1:
            raise DeliveryStagingConflict(
                "Kit picks are staged at different locations. "
                "Reconcile their staging locations before continuing this delivery."
            )
        for pick in picks:
            if pick.staging_location_id != data.location_id:
                location = await self.db.get(Location, pick.staging_location_id)
                staging_name = (
                    location.name if location is not None else "the pick staging location"
                )
                raise DeliveryRebookingRequired(
                    f"Pick {pick.number} is staged at {staging_name}. "
                    "Use that staging location. Cancel and recreate a delivery recorded elsewhere."
                )
        return picks

    async def _source_quantities(self, source: DeliverySource) -> list[tuple[SourceLine, int]]:
        if isinstance(source, TaxInvoice):
            return list(await self.deliverable_invoice_lines(source))
        return [(line, line.qty) for line in source.lines]

    async def _full_pick_quantities(
        self, source: DeliverySource, lines: list[tuple[SourceLine, int]], picks: list[Pick]
    ) -> Optional[SkuQuantities]:
        """Only substitute components when one pick represents every outstanding source line."""
        if len(picks) != 1 or not lines:
            return None
        pick = picks[0]
        if (
            any(line.sku_id != pick.kit_sku_id for line, _ in lines)
            or sum(qty for _, qty in lines) != pick.kit_qty
        ):
            return None

        if isinstance(source, SalesOrder):
            if len(lines) != 1 or pick.sales_order_line_id != lines[0][0].id:
                return None
        elif isinstance(source, Layby):
            if pick.source_type != PickSourceType.LAYBY or pick.source_id != source.id:
                return None

        invoice = source if isinstance(source, TaxInvoice) else None
        if not isinstance(source, TaxInvoice) and source.invoice_id is not None:
            invoice = await self.invoice_crud.get_by_id(source.invoice_id)
            if invoice is None:
                return None
        if invoice is not None:
            if pick.invoice_id != invoice.id:
                return None
            sold_lines = [
                line
                for line in invoice.lines
                if line.kit_fulfillment is not None
                and line.kit_fulfillment["pick_id"] == str(pick.id)
            ]
            if sold_lines:
                if isinstance(source, TaxInvoice) and (
                    {line.id for line, _ in lines} != {line.id for line in sold_lines}
                ):
                    return None
                if sum(line.qty for line in sold_lines) != pick.kit_qty or any(
                    line.sku_id != pick.kit_sku_id for line in sold_lines
                ):
                    return None
                sold: SkuQuantities = Counter()
                for line in sold_lines:
                    assert line.kit_fulfillment is not None
                    for part in line.kit_fulfillment["components"]:
                        sold[uuid.UUID(part["sku_id"])] += part["qty"]
                return sold
            if isinstance(source, TaxInvoice) and (
                pick.source_type != PickSourceType.INVOICE
                or pick.source_id != source.id
                or any(line.kit_fulfillment is not None for line in invoice.lines)
            ):
                return None

        required: SkuQuantities = Counter()
        for line in pick.lines:
            required[line.sku_id] += line.qty_needed
        return required

    @staticmethod
    def _delivery_quantities(lines: list[DeliveryLine]) -> SkuQuantities:
        quantities: SkuQuantities = Counter()
        for line in lines:
            quantities[line.sku_id] += line.qty
        return quantities

    async def _assert_dispatch_coverage(self, delivery: Delivery, source: DeliverySource) -> None:
        picks = await self._assert_kit_staging(delivery, source)
        if not picks:
            return
        lines = await self._source_quantities(source)
        expected: SkuQuantities = Counter()
        for line, qty in lines:
            expected[line.sku_id] += qty
        actual = self._delivery_quantities(delivery.lines)
        if actual == expected or actual == await self._full_pick_quantities(source, lines, picks):
            return
        # Older order deliveries could contain just one line's picked components.
        # A later return can also reduce invoice quantities, which does not establish
        # that a correctly loaded shipment was partial when it left the warehouse.
        if isinstance(source, SalesOrder) and len(lines) > 1:
            for pick in picks:
                matched = [
                    (line, qty) for line, qty in lines if line.id == pick.sales_order_line_id
                ]
                if matched and actual == await self._full_pick_quantities(source, matched, [pick]):
                    raise DeliveryRebookingRequired(
                        "Delivery quantities cover only one picked order line. Recreate it before dispatch."
                    )
        raise ConflictError("Delivery quantities differ from the outstanding source document.")

    async def _lock_for_transition(self, delivery_id: uuid.UUID) -> tuple[Delivery, DeliverySource]:
        delivery = await self._get_or_404(delivery_id)
        if delivery.sales_order_id is not None:
            # Storefront workers lock the handoff before the sales order.
            await self.crud.lock_storefront_handoff(delivery.sales_order_id)
        source = await self._lock_source(delivery)
        return await self._get_or_404(delivery_id, for_update=True), source

    async def pack(
        self,
        delivery_id: uuid.UUID,
        body: Optional[DeliveryPack] = None,
    ) -> DeliveryResponse:
        async with unit_of_work(self.db):
            delivery, source = await self._lock_for_transition(delivery_id)
            if delivery.status != DeliveryStatus.DRAFT:
                raise ConflictError("Delivery is not a draft")
            await self._assert_dispatch_coverage(delivery, source)
            delivery.status = DeliveryStatus.PACKED
            if body is not None and body.carton_count is not None:
                delivery.carton_count = body.carton_count
            if delivery.sales_order_id is not None:
                await StorefrontFulfillmentService(self.db).record_delivery_transition(
                    delivery.sales_order_id, DeliveryStatus.PACKED
                )
        return self._to_response(await self._get_or_404(delivery_id))

    async def load(self, delivery_id: uuid.UUID) -> DeliveryResponse:
        async with unit_of_work(self.db):
            delivery, source = await self._lock_for_transition(delivery_id)
            if delivery.status != DeliveryStatus.PACKED:
                raise ConflictError("Delivery is not packed")
            await self._assert_dispatch_coverage(delivery, source)
            delivery.status = DeliveryStatus.LOADED
            delivery.loaded_at = datetime.datetime.utcnow()
            if delivery.sales_order_id is not None:
                await StorefrontFulfillmentService(self.db).record_delivery_transition(
                    delivery.sales_order_id, DeliveryStatus.LOADED
                )
        return self._to_response(await self._get_or_404(delivery_id))

    async def update_tracking(
        self,
        delivery_id: uuid.UUID,
        body: DeliveryTrackingUpdate,
    ) -> DeliveryResponse:
        delivery = await self._get_or_404(delivery_id)
        if delivery.status in (DeliveryStatus.CANCELLED, DeliveryStatus.DELIVERED):
            raise ConflictError("Cannot update tracking on this delivery")
        async with unit_of_work(self.db):
            if body.tracking_number is not None:
                delivery.tracking_number = body.tracking_number
            if body.carrier is not None:
                delivery.carrier = body.carrier
        return self._to_response(await self._get_or_404(delivery_id))

    async def complete(
        self,
        delivery_id: uuid.UUID,
        body: DeliveryComplete,
    ) -> DeliveryResponse:
        async with unit_of_work(self.db):
            delivery, source = await self._lock_for_transition(delivery_id)
            if delivery.status not in (DeliveryStatus.PACKED, DeliveryStatus.LOADED):
                raise ConflictError("Delivery is not packed")
            delivery_date = body.delivery_date or shop_today()
            await self._assert_dispatch_coverage(delivery, source)
            delivery.status = DeliveryStatus.DELIVERED
            delivery.delivery_date = delivery_date
            if body.tracking_number is not None:
                delivery.tracking_number = body.tracking_number
            if body.carrier is not None:
                delivery.carrier = body.carrier
            if delivery.sales_order_id is not None:
                await StorefrontFulfillmentService(self.db).record_delivery_transition(
                    delivery.sales_order_id, DeliveryStatus.DELIVERED
                )
        return self._to_response(await self._get_or_404(delivery_id))

    async def cancel(self, delivery_id: uuid.UUID) -> DeliveryResponse:
        async with unit_of_work(self.db):
            delivery, source = await self._lock_for_transition(delivery_id)
            if delivery.status in (DeliveryStatus.PACKED, DeliveryStatus.LOADED):
                try:
                    await self._assert_dispatch_coverage(delivery, source)
                except DeliveryRebookingRequired:
                    # Replace the shipment record without emitting a Storefront
                    # order cancellation or claiming that goods were delivered.
                    pass
                else:
                    raise ConflictError("Delivery is not a draft")
            elif delivery.status != DeliveryStatus.DRAFT:
                raise ConflictError("Delivery is not a draft")
            delivery.status = DeliveryStatus.CANCELLED
        return self._to_response(await self._get_or_404(delivery_id))

    async def _create_from_invoice(
        self,
        data: DeliveryCreate,
        user_id: uuid.UUID,
        lines_override: Optional[list[DeliveryLine]] = None,
        *,
        invoice: TaxInvoice,
    ) -> Delivery:
        from app.services.archive_documents import assert_operational_document

        assert_operational_document(invoice)
        assert_invoice_fulfillable(invoice)

        existing = await self.crud.get_active_by_invoice_id(invoice.id)
        if existing is not None:
            raise DeliveryStagingConflict("Delivery already exists for this invoice")

        deliverable = await self.deliverable_invoice_lines(invoice)
        sku_ids = [line.sku_id for line, _qty in deliverable if line.sku_id is not None]
        skus_by_id = await self._load_skus(sku_ids)
        lines = (
            lines_override
            if lines_override is not None
            else self._lines_from_invoice(deliverable, skus_by_id)
        )

        return Delivery(
            delivery_number="",
            source_type=DeliverySourceType.INVOICE,
            invoice_id=invoice.id,
            layby_id=None,
            sales_order_id=None,
            location_id=data.location_id,
            status=DeliveryStatus.DRAFT,
            notes=data.notes,
            created_by_user_id=user_id,
            lines=lines,
        )

    async def deliverable_invoice_lines(self, invoice: TaxInvoice) -> list[tuple[InvoiceLine, int]]:
        """Each invoice line with what is still to fulfil: invoiced qty less completed returns.

        The one rule deliveries and picks share. Lines returned in full are left out; an
        invoice with nothing left is refused.
        """
        returned = await StockReturnCRUD(self.db).returned_qty_by_invoice_line(invoice.id)
        lines = [
            (line, line.qty - returned.get(line.id, 0))
            for line in invoice.lines
            if line.qty - returned.get(line.id, 0) > 0
        ]
        if not lines:
            raise ValidationError(
                f"{invoice.invoice_number} was returned in full, so there is nothing to fulfil."
            )
        return lines

    async def _create_from_layby(
        self,
        data: DeliveryCreate,
        user_id: uuid.UUID,
        lines_override: Optional[list[DeliveryLine]] = None,
        *,
        layby: Layby,
    ) -> Delivery:
        if layby.status == LaybyStatus.CANCELLED:
            raise ConflictError("Layby is cancelled")

        existing = await self.crud.get_active_by_layby_id(layby.id)
        if existing is not None:
            raise DeliveryStagingConflict("Delivery already exists for this layby")

        lines = (
            lines_override if lines_override is not None else self._lines_from_layby(layby.lines)
        )
        return Delivery(
            delivery_number="",
            source_type=DeliverySourceType.LAYBY,
            invoice_id=None,
            layby_id=layby.id,
            sales_order_id=None,
            location_id=data.location_id,
            status=DeliveryStatus.DRAFT,
            notes=data.notes,
            created_by_user_id=user_id,
            lines=lines,
        )

    async def _create_from_sales_order(
        self,
        data: DeliveryCreate,
        user_id: uuid.UUID,
        lines_override: Optional[list[DeliveryLine]] = None,
        *,
        order: SalesOrder,
    ) -> Delivery:
        from app.services.archive_documents import assert_operational_document

        assert_operational_document(order)
        if order.status == SalesOrderStatus.CANCELLED:
            raise ConflictError("Sales order is cancelled")

        existing = await self.crud.get_active_by_sales_order_id(order.id)
        if existing is not None:
            raise DeliveryStagingConflict("Delivery already exists for this sales order")

        lines = (
            lines_override
            if lines_override is not None
            else self._lines_from_sales_order(order.lines)
        )
        return Delivery(
            delivery_number="",
            source_type=DeliverySourceType.SALES_ORDER,
            invoice_id=None,
            layby_id=None,
            sales_order_id=order.id,
            location_id=data.location_id,
            status=DeliveryStatus.DRAFT,
            notes=data.notes,
            created_by_user_id=user_id,
            lines=lines,
        )

    async def _load_skus(self, sku_ids: list[uuid.UUID]) -> dict[uuid.UUID, Sku]:
        skus_by_id: dict[uuid.UUID, Sku] = {}
        for sku_id in sku_ids:
            sku = await self.sku_crud.get_by_id(sku_id)
            if sku is not None:
                skus_by_id[sku_id] = sku
        return skus_by_id

    @staticmethod
    def _lines_from_invoice(
        invoice_lines: list[tuple[InvoiceLine, int]],
        skus_by_id: dict[uuid.UUID, Sku],
    ) -> list[DeliveryLine]:
        models: list[DeliveryLine] = []
        for sort_order, (line, qty) in enumerate(invoice_lines):
            sku = skus_by_id.get(line.sku_id) if line.sku_id is not None else None
            models.append(
                DeliveryLine(
                    sku_id=line.sku_id,
                    description=DeliveriesService._invoice_line_description(line, sku),
                    qty=qty,
                    sort_order=sort_order,
                )
            )
        return models

    @staticmethod
    def _lines_from_layby(layby_lines: list) -> list[DeliveryLine]:
        models: list[DeliveryLine] = []
        for sort_order, line in enumerate(layby_lines):
            sku = line.sku
            description = sku.name if sku.name else sku.our_ref
            models.append(
                DeliveryLine(
                    sku_id=line.sku_id,
                    description=description,
                    qty=line.qty,
                    sort_order=sort_order,
                )
            )
        return models

    @staticmethod
    def _lines_from_sales_order(order_lines: list) -> list[DeliveryLine]:
        models: list[DeliveryLine] = []
        for sort_order, line in enumerate(order_lines):
            sku = line.sku
            description = line.description or (sku.name if sku.name else sku.our_ref)
            models.append(
                DeliveryLine(
                    sku_id=line.sku_id,
                    description=description,
                    qty=line.qty,
                    sort_order=sort_order,
                )
            )
        return models

    @staticmethod
    def _invoice_line_description(line: InvoiceLine, sku: Optional[Sku]) -> str:
        if line.description and line.description.strip():
            return line.description
        if sku is not None:
            return sku.name if sku.name else sku.our_ref
        return line.description

    async def _get_or_404(self, delivery_id: uuid.UUID, *, for_update: bool = False) -> Delivery:
        delivery = await self.crud.get_by_id(delivery_id, for_update=for_update)
        if delivery is None:
            raise NotFoundError("Delivery not found")
        return delivery

    def _source_fields(
        self, delivery: Delivery
    ) -> tuple[str, Optional[str], Optional[str], Optional[str]]:
        customer_name = ""
        invoice_number: Optional[str] = None
        layby_number: Optional[str] = None
        so_number: Optional[str] = None
        if delivery.source_type == DeliverySourceType.INVOICE and delivery.invoice is not None:
            customer_name = delivery.invoice.customer.name
            invoice_number = delivery.invoice.invoice_number
        elif delivery.source_type == DeliverySourceType.LAYBY and delivery.layby is not None:
            customer_name = delivery.layby.customer.name
            layby_number = delivery.layby.layby_number
        elif (
            delivery.source_type == DeliverySourceType.SALES_ORDER
            and delivery.sales_order is not None
        ):
            customer_name = delivery.sales_order.customer.name
            so_number = delivery.sales_order.so_number
        return customer_name, invoice_number, layby_number, so_number

    def _to_list_item(self, delivery: Delivery, line_count: int) -> DeliveryListItem:
        customer_name, invoice_number, layby_number, so_number = self._source_fields(delivery)
        return DeliveryListItem(
            line_count=line_count,
            id=delivery.id,
            delivery_number=delivery.delivery_number,
            source_type=delivery.source_type,
            invoice_id=delivery.invoice_id,
            invoice_number=invoice_number,
            layby_id=delivery.layby_id,
            layby_number=layby_number,
            sales_order_id=delivery.sales_order_id,
            so_number=so_number,
            customer_name=customer_name,
            location_id=delivery.location_id,
            location_name=delivery.location.name,
            status=delivery.status,
            delivery_date=delivery.delivery_date,
            carton_count=delivery.carton_count,
            loaded_at=delivery.loaded_at,
            tracking_number=delivery.tracking_number,
            carrier=delivery.carrier,
            notes=delivery.notes,
            created_at=delivery.created_at,
            updated_at=delivery.updated_at,
        )

    def _to_response(self, delivery: Delivery) -> DeliveryResponse:
        customer_name, invoice_number, layby_number, so_number = self._source_fields(delivery)
        return DeliveryResponse(
            id=delivery.id,
            delivery_number=delivery.delivery_number,
            source_type=delivery.source_type,
            invoice_id=delivery.invoice_id,
            invoice_number=invoice_number,
            layby_id=delivery.layby_id,
            layby_number=layby_number,
            sales_order_id=delivery.sales_order_id,
            so_number=so_number,
            customer_name=customer_name,
            location_id=delivery.location_id,
            location_name=delivery.location.name,
            status=delivery.status,
            delivery_date=delivery.delivery_date,
            carton_count=delivery.carton_count,
            loaded_at=delivery.loaded_at,
            tracking_number=delivery.tracking_number,
            carrier=delivery.carrier,
            notes=delivery.notes,
            lines=[
                DeliveryLineResponse(
                    id=line.id,
                    sku_id=line.sku_id,
                    description=line.description,
                    qty=line.qty,
                )
                for line in delivery.lines
            ],
            created_at=delivery.created_at,
            updated_at=delivery.updated_at,
        )
