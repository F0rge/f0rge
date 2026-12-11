from __future__ import annotations

from f0rge_db.organisation import tenant_id_ctx

import uuid
from collections import defaultdict
from decimal import Decimal
from typing import Optional

from fastapi.responses import Response
from sqlalchemy import select
from sqlalchemy.ext.asyncio import AsyncSession

from app.crud.customer import CustomerCRUD
from app.crud.delivery import DeliveryCRUD
from app.crud.layby import LaybyCRUD
from app.crud.location import LocationCRUD
from app.crud.pick import PickCRUD
from app.crud.purchase_order import LocationStockCRUD
from app.crud.sales_order import SalesOrderCRUD
from app.crud.sku import SkuCRUD
from app.crud.sku_bom_line import SkuBomLineCRUD
from app.services.sku_bom import whole_component_qty
from app.crud.tax_invoice import TaxInvoiceCRUD
from app.crud.team_settings import TeamSettingsCRUD
from app.crud.transfer import TransferCRUD
from app.crud.user import UserCRUD
from app.models.delivery import DeliveryLine, DeliverySourceType
from app.models.layby import LaybyStatus
from app.models.inventory import LocationStock
from app.models.location import Location, LocationType
from app.models.pick import Pick, PickAllocation, PickLine, PickSourceType, PickStatus
from app.models.sales_order import SalesOrderStatus
from app.models.tax_invoice import InvoiceLine, KitComponentWithdrawal
from app.models.sku_bom_line import SkuBomLine
from app.models.transfer import Transfer, TransferStatus
from app.schemas.delivery import DeliveryCreate
from app.schemas.pick import (
    PickComplete,
    PickConfirm,
    PickCreate,
    DefaultAllocation,
    DefaultLineAllocations,
    PickDefaultAllocationsResponse,
    PickPreviewRequest,
    PickPreviewResponse,
    PickResponse,
    PickUpdate,
)
from app.schemas.transfer import TransferCreate, TransferLineCreate
from app.services.deliveries import DeliveriesService
from app.services.pick_allocator import (
    AllocationResult,
    ComponentNeed,
    LineAllocation,
    LocationMeta,
    LocationStockRow,
    SuggestedAllocation,
    allocate,
    allocations_need_confirm,
    first_warehouse_id,
)
from app.services.pick_sheet import build_pick_sheet_pdf
from app.services.pick_staging import staging_coverage
from app.services.settings import SettingsService, parse_pick_priority
from app.services.settlement import assert_invoice_fulfillable
from app.services.till_invoice_pick import TillInvoicePick, is_invoice_reserved
from app.services.transfers import TransferService
from app.services.sku_archive import SkuArchiveService
from f0rge_core.exceptions import ConflictError, NotFoundError, ValidationError
from f0rge_db.crud import unit_of_work


class PickService:
    def __init__(self, db: AsyncSession) -> None:
        self.db = db
        self.crud = PickCRUD(db)
        self.sku_crud = SkuCRUD(db)
        self.bom_crud = SkuBomLineCRUD(db)
        self.location_crud = LocationCRUD(db)
        self.location_stock_crud = LocationStockCRUD(db)
        self.settings_crud = TeamSettingsCRUD(db)
        self.user_crud = UserCRUD(db)
        self.customer_crud = CustomerCRUD(db)
        self.invoice_crud = TaxInvoiceCRUD(db)
        self.layby_crud = LaybyCRUD(db)
        self.sales_order_crud = SalesOrderCRUD(db)
        self.transfer_crud = TransferCRUD(db)
        self.delivery_crud = DeliveryCRUD(db)
        self.transfers = TransferService(db)
        self.deliveries = DeliveriesService(db)

    async def preview(self, data: PickPreviewRequest, user_id: uuid.UUID) -> PickPreviewResponse:
        await self._assert_new_sku_active(data.sku_id)
        kit, qty, needs = await self._explode_sku(data.sku_id, data.qty)
        result = await self._allocate(needs, user_id)
        return PickPreviewResponse(
            kit_sku_id=kit.id,
            kit_qty=qty,
            needs_confirm=result.needs_confirm,
            lines=await self._preview_lines(result),
        )

    async def create(self, data: PickCreate, user_id: uuid.UUID) -> PickResponse:
        # Default settings may commit on first use; initialize before taking
        # catalogue locks so the new-pick validation stays locked until commit.
        await self._settings(user_id)
        if data.invoice_id is not None:
            origin = await self._origin_from_invoice(data.invoice_id)
        elif data.layby_id is not None:
            origin = await self._origin_from_layby(data.layby_id)
        elif data.sales_order_line_id is not None:
            origin = await self._origin_from_sales_order_line(data.sales_order_line_id)
        else:
            assert data.sku_id is not None and data.qty is not None
            origin = await self._origin_from_till(data.sku_id, data.qty, data.customer_id)

        async with unit_of_work(self.db):
            pick = await self.stage_draft(origin, user_id)
        return await self.get(pick.id)

    async def stage_draft(self, origin: "_PickOrigin", user_id: uuid.UUID) -> Pick:
        """Allocate and add a draft pick without committing, so a caller can join its transaction."""
        held = await self._held_sales_order_allocation(origin)
        result = held if held is not None else await self._allocate(origin.needs, user_id)
        lines = [
            PickLine(
                sku_id=line.sku_id,
                qty_needed=line.qty_needed,
                allocations=[
                    PickAllocation(location_id=item.location_id, qty=item.qty)
                    for item in line.allocations
                ],
            )
            for line in result.lines
        ]
        pick = Pick(
            number=await self.crud.get_next_pick_number(),
            source_type=origin.source_type,
            source_id=origin.source_id,
            kit_sku_id=origin.kit_sku_id,
            kit_qty=origin.kit_qty,
            sales_order_line_id=origin.sales_order_line_id,
            status=PickStatus.DRAFT,
            customer_id=origin.customer_id,
            invoice_id=origin.invoice_id,
            lines=lines,
        )
        await self.crud.add_and_flush(pick)
        return pick

    async def stage_till_invoice_pick(
        self,
        invoice_id: uuid.UUID,
        customer_id: uuid.UUID,
        remainders: dict[uuid.UUID, int],
        user_id: uuid.UUID,
    ) -> Pick:
        """Draft pick for the units a till sale left reserved against its invoice."""
        return await self.stage_draft(
            _PickOrigin(
                source_type=PickSourceType.TILL,
                source_id=None,
                kit_sku_id=None,
                kit_qty=None,
                customer_id=customer_id,
                invoice_id=invoice_id,
                needs=[ComponentNeed(sku_id=s, qty_needed=q) for s, q in remainders.items()],
            ),
            user_id,
        )

    async def list(
        self,
        source_type: Optional[PickSourceType] = None,
        *,
        open_only: bool = False,
        exclude_status: Optional[list[PickStatus]] = None,
    ) -> list[PickResponse]:
        rows = await self.crud.list_all(
            source_type, open_only=open_only, exclude_status=exclude_status
        )
        return await self._to_responses(rows, exclude_status=exclude_status)

    async def list_by_ids(self, pick_ids: list[uuid.UUID]) -> list[PickResponse]:
        return await self._to_responses(await self.crud.list_by_ids(pick_ids))

    async def _to_responses(
        self, rows: list[Pick], *, exclude_status: Optional[list[PickStatus]] = None
    ) -> list[PickResponse]:
        by_pick = await self._staging_transfers(
            [row.id for row in rows if row.status == PickStatus.STAGED]
        )
        statuses = {row.id: self._reported_status(row, by_pick.get(row.id, [])) for row in rows}
        if exclude_status:
            rows = [row for row in rows if statuses[row.id] not in exclude_status]
        if not rows:
            return []
        # One stock read for every pick's SKUs, instead of several per pick and per line.
        snapshot = await self._stock_snapshot(
            list({line.sku_id for row in rows for line in row.lines})
        )
        return [await self._to_response(row, snapshot, statuses[row.id]) for row in rows]

    async def reported_staged_statuses(
        self, pick_ids: list[uuid.UUID]
    ) -> dict[uuid.UUID, PickStatus]:
        """Adjust staged list projections only for picks with linked transfers."""
        by_pick = await self._staging_transfers(pick_ids)
        return {
            pick.id: self._reported_status(pick, by_pick[pick.id])
            for pick in await self.crud.staging_by_ids(list(by_pick))
        }

    async def _staging_transfers(
        self, pick_ids: list[uuid.UUID]
    ) -> dict[uuid.UUID, list[Transfer]]:
        by_pick: dict[uuid.UUID, list[Transfer]] = defaultdict(list)
        for transfer in await self.transfer_crud.list_by_pick_ids(pick_ids):
            assert transfer.pick_id is not None
            by_pick[transfer.pick_id].append(transfer)
        return by_pick

    async def get(self, pick_id: uuid.UUID) -> PickResponse:
        return await self._to_response(await self._get_or_404(pick_id))

    async def default_allocations(
        self, pick_id: uuid.UUID, user_id: uuid.UUID
    ) -> PickDefaultAllocationsResponse:
        """What the allocator would pick for this draft's lines on live stock, without saving."""
        pick = await self._get_or_404(pick_id)
        if pick.status != PickStatus.DRAFT:
            raise ConflictError("Pick is not a draft")
        needs = [
            ComponentNeed(sku_id=line.sku_id, qty_needed=line.qty_needed) for line in pick.lines
        ]
        result = await self._allocate(needs, user_id)
        names = {loc.id: loc.name for loc in await self.location_crud.list_all()}
        return PickDefaultAllocationsResponse(
            lines=[
                DefaultLineAllocations(
                    sku_id=line.sku_id,
                    allocations=[
                        DefaultAllocation(
                            location_id=a.location_id,
                            location_name=names[a.location_id],
                            qty=a.qty,
                        )
                        for a in line.allocations
                    ],
                )
                for line in result.lines
            ]
        )

    async def update(self, pick_id: uuid.UUID, data: PickUpdate) -> PickResponse:
        pick = await self._get_or_404(pick_id, for_update=True)
        if pick.status != PickStatus.DRAFT:
            raise ConflictError("Pick is not a draft")

        if await self._kit_order_hold_location(pick) is not None:
            raise ConflictError("Pick allocations come from the sales order's existing kit hold")

        incoming = {line.sku_id: line.allocations for line in data.lines}
        expected = {line.sku_id for line in pick.lines}
        if set(incoming.keys()) != expected:
            raise ValidationError("PATCH must include every pick line")

        stocks = await self._stock_rows(list(expected))
        on_hand = {
            (row.sku_id, row.location_id): row.on_hand for row in stocks if not row.is_archived
        }
        for line in pick.lines:
            replacements = incoming[line.sku_id]
            total = sum(item.qty for item in replacements)
            if total > line.qty_needed:
                raise ValidationError("Allocated qty exceeds need")
            seen: set[uuid.UUID] = set()
            new_allocs: list[PickAllocation] = []
            for item in replacements:
                if item.location_id in seen:
                    raise ValidationError("Duplicate allocation location")
                seen.add(item.location_id)
                available = on_hand.get((line.sku_id, item.location_id), 0)
                if item.qty > available:
                    raise ValidationError("Allocated qty exceeds on-hand")
                location = await self.location_crud.get_by_id(item.location_id)
                if location is None:
                    raise NotFoundError("Location not found")
                if location.is_archived:
                    raise ConflictError("Cannot allocate from archived location")
                new_allocs.append(PickAllocation(location_id=item.location_id, qty=item.qty))
            line.allocations.clear()
            line.allocations.extend(new_allocs)

        async with unit_of_work(self.db):
            await self.db.flush()
        return await self.get(pick_id)

    async def confirm(
        self,
        pick_id: uuid.UUID,
        data: PickConfirm,
        user_id: uuid.UUID,
    ) -> PickResponse:
        pick = await self.crud.get_by_id(pick_id, for_update=True)
        if pick is None:
            raise NotFoundError("Pick not found")
        if pick.status != PickStatus.DRAFT:
            raise ConflictError("Pick is not a draft")
        for line in pick.lines:
            allocated = sum(item.qty for item in line.allocations)
            if allocated != line.qty_needed:
                raise ValidationError("Confirm requires a full allocation")
        if is_invoice_reserved(pick):
            # Its stock is reserved against the invoice: deduct it here, so there is no split to confirm.
            async with unit_of_work(self.db):
                await TillInvoicePick(self.db).deduct(pick, user_id)
                pick.status = PickStatus.CONFIRMED
            return await self.get(pick_id)
        held_kit_location = await self._kit_order_hold_location(pick)
        if held_kit_location is None and await self._needs_confirm(pick) and not data.confirm_split:
            raise ConflictError("confirm_split required")
        async with unit_of_work(self.db):
            pick.status = PickStatus.CONFIRMED
        return await self.get(pick_id)

    async def complete(
        self,
        pick_id: uuid.UUID,
        data: PickComplete,
        user_id: uuid.UUID,
    ) -> PickResponse:
        pick = await self._get_or_404(pick_id, for_update=True)
        existing = await self.transfer_crud.list_by_pick_id(pick.id, for_update=True)
        if pick.status not in (PickStatus.CONFIRMED, PickStatus.PICKING) and not (
            pick.status == PickStatus.STAGED and existing
        ):
            raise ConflictError("Pick is not confirmed")

        alloc_locations = {item.location_id for line in pick.lines for item in line.allocations}
        if not alloc_locations:
            raise ValidationError("Pick has no allocations")

        sold_locations = await self._sold_kit_locations(pick)
        if existing:
            if sold_locations is not None or is_invoice_reserved(pick):
                raise ConflictError("Stock for this pick has already been sold")
            staging_id = self._transfer_staging_location(pick, existing)
            if staging_id is not None and data.staging_location_id not in (None, staging_id):
                raise ConflictError("Retry staging at the pick's original staging location")
            staging_id = staging_id or data.staging_location_id
            skip_transfers = False
        else:
            if sold_locations is not None:
                if len(sold_locations) != 1:
                    raise ConflictError(
                        "This kit was sold from multiple locations and has no single staging location"
                    )
                sold_location = next(iter(sold_locations))
                if data.staging_location_id not in (None, sold_location):
                    raise ConflictError("Use the location where this kit was sold")
                staging_id = sold_location
                skip_transfers = True
            else:
                held_kit_location = await self._kit_order_hold_location(pick)
                skip_transfers = held_kit_location is not None
                staging_id = held_kit_location or data.staging_location_id
                if (
                    held_kit_location is None
                    and data.collect_from_showroom
                    and len(alloc_locations) == 1
                ):
                    only_id = next(iter(alloc_locations))
                    only = await self._active_location(only_id)
                    if only.type == LocationType.SHOWROOM:
                        staging_id = only.id
                        skip_transfers = True

        if staging_id is None:
            staging_id = await self._default_staging(user_id)
        if staging_id is None:
            raise ValidationError("No warehouse staging location")
        await self._active_location(staging_id)

        coverage = None
        if not existing:
            skip_transfers = skip_transfers or (
                (pick.source_type == PickSourceType.SALES_ORDER and pick.kit_sku_id is None)
                or is_invoice_reserved(pick)
            )
        if not skip_transfers:
            coverage = staging_coverage(pick, staging_id, existing)
            if coverage is None:
                raise ConflictError("Pick transfers do not match its staging allocations")
            if pick.status == PickStatus.STAGED and coverage.ready:
                raise ConflictError("Pick is already staged")

        if skip_transfers or (coverage is not None and coverage.ready):
            async with unit_of_work(self.db):
                pick.status = PickStatus.STAGED
                pick.staging_location_id = staging_id
            await self.ensure_delivery(pick.id, user_id)
            return await self.get(pick_id)

        assert coverage is not None
        if not coverage.missing:
            raise ConflictError("Receive the pending staging transfers first")
        grouped: dict[uuid.UUID, dict[uuid.UUID, Decimal]] = defaultdict(dict)
        for (from_id, sku_id), qty in coverage.missing.items():
            grouped[from_id][sku_id] = qty
        async with unit_of_work(self.db):
            for from_id, qty_by_sku in sorted(grouped.items()):
                created = await self.transfers.stage_draft(
                    TransferCreate(
                        from_location_id=from_id,
                        to_location_id=staging_id,
                        pick_id=pick.id,
                        lines=[
                            TransferLineCreate(sku_id=sku_id, qty=qty)
                            for sku_id, qty in qty_by_sku.items()
                        ],
                    ),
                    user_id,
                )
                await self.transfers.stage_dispatch(created.id, user_id)
            pick.status = PickStatus.PICKING
            pick.staging_location_id = staging_id
        return await self.get(pick_id)

    async def _sold_kit_locations(self, pick: Pick) -> Optional[set[uuid.UUID]]:
        components = await self._sold_kit_components(pick)
        if components is None:
            return None
        return {uuid.UUID(component["location_id"]) for component in components}

    async def _sold_kit_components(self, pick: Pick) -> Optional[list[KitComponentWithdrawal]]:
        if pick.invoice_id is None or pick.source_type not in (
            PickSourceType.TILL,
            PickSourceType.LAYBY,
            PickSourceType.SALES_ORDER,
        ):
            return None
        snapshots = (
            await self.db.scalars(
                select(InvoiceLine.kit_fulfillment).where(
                    InvoiceLine.invoice_id == pick.invoice_id,
                    InvoiceLine.kit_fulfillment["pick_id"].astext == str(pick.id),
                )
            )
        ).all()
        if not snapshots:
            return None
        return [component for snapshot in snapshots for component in snapshot["components"]]

    async def cancel(self, pick_id: uuid.UUID) -> PickResponse:
        await SkuArchiveService(self.db).lock_skus([])
        pick = await self._get_or_404(pick_id, for_update=True)
        if pick.invoice_id is not None:
            raise ConflictError("An invoiced pick cannot be cancelled")
        if pick.status not in (PickStatus.DRAFT, PickStatus.CONFIRMED):
            raise ConflictError("Pick cannot be cancelled")
        async with unit_of_work(self.db):
            pick.status = PickStatus.CANCELLED
        return await self.get(pick_id)

    async def serve_pdf(self, pick_id: uuid.UUID) -> Response:
        pick = await self._get_or_404(pick_id)
        sections_map: dict[str, list[tuple[str, str, int]]] = {}
        completeness: list[tuple[str, int, int]] = []
        for line in pick.lines:
            allocated = sum(item.qty for item in line.allocations)
            completeness.append((line.sku.name, allocated, line.qty_needed))
            for item in line.allocations:
                sections_map.setdefault(item.location.name, []).append(
                    (line.sku.our_ref, line.sku.name, item.qty)
                )
        customer_name = pick.customer.name if pick.customer is not None else None
        if pick.kit_sku is not None and pick.kit_qty is not None:
            kit_label = f"{pick.kit_sku.our_ref} {pick.kit_sku.name} × {pick.kit_qty}"
        elif pick.lines:
            first = pick.lines[0]
            kit_label = f"{first.sku.our_ref} {first.sku.name} × {first.qty_needed}"
        else:
            kit_label = pick.number
        seller = await SettingsService(self.db).build_seller_details()
        pdf_bytes = build_pick_sheet_pdf(
            pick_number=pick.number,
            customer_name=customer_name,
            kit_label=kit_label,
            sections=list(sections_map.items()),
            completeness=completeness,
            seller=seller,
        )
        return Response(content=pdf_bytes, media_type="application/pdf")

    @staticmethod
    def _transfer_staging_location(pick: Pick, transfers: list[Transfer]) -> Optional[uuid.UUID]:
        if pick.staging_location_id is not None:
            return pick.staging_location_id
        destinations = {
            transfer.to_location_id
            for transfer in transfers
            if transfer.status != TransferStatus.CANCELLED
        }
        return next(iter(destinations)) if len(destinations) == 1 else None

    @classmethod
    def _reported_status(cls, pick: Pick, transfers: list[Transfer]) -> PickStatus:
        if pick.status == PickStatus.STAGED and transfers:
            destination = cls._transfer_staging_location(pick, transfers)
            coverage = staging_coverage(pick, destination, transfers) if destination else None
            if coverage is None or not coverage.ready:
                return PickStatus.PICKING
        return pick.status

    async def stage_after_transfer_received(
        self,
        pick_id: uuid.UUID,
        user_id: uuid.UUID,
    ) -> None:
        async with unit_of_work(self.db):
            pick = await self.crud.get_by_id(pick_id, for_update=True)
            if pick is None or pick.status not in (PickStatus.CONFIRMED, PickStatus.PICKING):
                return
            transfers = await self.transfer_crud.list_by_pick_id(pick_id)
            destination = self._transfer_staging_location(pick, transfers)
            if destination is None:
                return
            coverage = staging_coverage(pick, destination, transfers)
            if coverage is None or not coverage.ready:
                return
            pick.status = PickStatus.STAGED
            pick.staging_location_id = destination
        await self.ensure_delivery(pick_id, user_id)

    async def ensure_delivery(self, pick_id: uuid.UUID, user_id: uuid.UUID) -> None:
        pick = await self._get_or_404(pick_id)
        if pick.status != PickStatus.STAGED:
            return
        location_id = pick.staging_location_id
        if location_id is None:
            return
        transfers = await self.transfer_crud.list_by_pick_id(pick.id)
        if transfers:
            coverage = staging_coverage(pick, location_id, transfers)
            if coverage is None or not coverage.ready:
                return
        sold_components = await self._sold_kit_components(pick)
        retain_document_source = pick.invoice_id is None or sold_components is not None
        if pick.invoice_id is not None:
            existing = await self.delivery_crud.get_active_by_invoice_id(pick.invoice_id)
            if existing is not None:
                return
        invoice_id = None
        layby_id = None
        sales_order_id = None
        if (
            retain_document_source
            and pick.source_type == PickSourceType.LAYBY
            and pick.source_id is not None
        ):
            existing = await self.delivery_crud.get_active_by_layby_id(pick.source_id)
            if existing is not None:
                return
            source_type = DeliverySourceType.LAYBY
            layby_id = pick.source_id
        elif (
            retain_document_source
            and pick.source_type == PickSourceType.SALES_ORDER
            and pick.source_id is not None
        ):
            existing = await self.delivery_crud.get_active_by_sales_order_id(pick.source_id)
            if existing is not None:
                return
            source_type = DeliverySourceType.SALES_ORDER
            sales_order_id = pick.source_id
        elif pick.invoice_id is not None:
            source_type = DeliverySourceType.INVOICE
            invoice_id = pick.invoice_id
        else:
            return

        if invoice_id is None and pick.invoice_id is not None:
            from app.services.archive_documents import assert_operational_document

            invoice = await self.invoice_crud.get_by_id(pick.invoice_id)
            if invoice is None:
                raise NotFoundError("Invoice not found")
            assert_operational_document(invoice)
            assert_invoice_fulfillable(invoice)
            await self.deliveries.deliverable_invoice_lines(invoice)

        quantities = {line.sku_id: line.qty_needed for line in pick.lines}
        if sold_components is not None:
            quantities = defaultdict(int)
            for component in sold_components:
                quantities[uuid.UUID(component["sku_id"])] += component["qty"]
        overrides = [
            DeliveryLine(
                sku_id=line.sku_id,
                description=line.sku.name if line.sku.name else line.sku.our_ref,
                qty=quantities[line.sku_id],
                sort_order=index,
            )
            for index, line in enumerate(pick.lines)
        ]
        await self.deliveries.create_from_pick(
            DeliveryCreate(
                source_type=source_type,
                invoice_id=invoice_id,
                layby_id=layby_id,
                sales_order_id=sales_order_id,
                location_id=location_id,
            ),
            user_id,
            lines_override=overrides,
        )

    async def _assert_new_sku_active(self, sku_id: uuid.UUID) -> None:
        await SkuArchiveService(self.db).lock_skus([sku_id])
        sku = await self.sku_crud.get_by_id(sku_id)
        if sku is None:
            raise NotFoundError("SKU not found")
        if sku.is_archived:
            raise ValidationError(f"Restore SKU {sku.our_ref} before creating a new pick")

    async def _origin_from_till(
        self,
        sku_id: uuid.UUID,
        qty: int,
        customer_id: Optional[uuid.UUID],
    ) -> "_PickOrigin":
        await self._assert_new_sku_active(sku_id)
        kit, kit_qty, needs = await self._explode_sku(sku_id, qty)
        if customer_id is not None:
            customer = await self.customer_crud.get_by_id(customer_id)
            if customer is None:
                raise NotFoundError("Customer not found")
        return _PickOrigin(
            source_type=PickSourceType.TILL,
            source_id=None,
            kit_sku_id=kit.id,
            kit_qty=kit_qty,
            customer_id=customer_id,
            invoice_id=None,
            needs=needs,
        )

    async def _origin_from_invoice(self, invoice_id: uuid.UUID) -> "_PickOrigin":
        invoice = await self.invoice_crud.get_by_id(invoice_id, for_update=True)
        if invoice is None:
            raise NotFoundError("Invoice not found")
        from app.services.archive_documents import assert_operational_document

        assert_operational_document(invoice)
        assert_invoice_fulfillable(invoice)
        deliverable = await self.deliveries.deliverable_invoice_lines(invoice)
        kit_sku_id, kit_qty, needs = await self._explode_document_lines(
            [(line.sku_id, qty) for line, qty in deliverable if line.sku_id is not None]
        )
        return _PickOrigin(
            source_type=PickSourceType.INVOICE,
            source_id=invoice.id,
            kit_sku_id=kit_sku_id,
            kit_qty=kit_qty,
            customer_id=invoice.customer_id,
            invoice_id=invoice.id,
            needs=needs,
        )

    async def _origin_from_layby(self, layby_id: uuid.UUID) -> "_PickOrigin":
        layby = await self.layby_crud.get_by_id(layby_id, for_update=True)
        if layby is None:
            raise NotFoundError("Layby not found")
        if layby.status not in (LaybyStatus.OPEN, LaybyStatus.READY):
            raise ConflictError("Layby is not open")
        kit_sku_id, kit_qty, needs = await self._explode_document_lines(
            [(line.sku_id, line.qty) for line in layby.lines]
        )
        return _PickOrigin(
            source_type=PickSourceType.LAYBY,
            source_id=layby.id,
            kit_sku_id=kit_sku_id,
            kit_qty=kit_qty,
            customer_id=layby.customer_id,
            invoice_id=None,
            needs=needs,
        )

    async def _kit_order_hold_location(self, pick: Pick) -> Optional[uuid.UUID]:
        if pick.sales_order_line_id is None or pick.kit_sku_id is None:
            return None
        line = await self.sales_order_crud.get_line_by_id(pick.sales_order_line_id)
        if line is None or line.kit_hold is None:
            return None
        if line.held_qty < line.qty or line.hold_location_id is None:
            raise ConflictError("Sales order kit hold has been released")
        expected = {(part["sku_id"], part["location_id"], part["qty"]) for part in line.kit_hold}
        allocated = {
            (str(part.sku_id), str(item.location_id), item.qty)
            for part in pick.lines
            for item in part.allocations
        }
        if allocated != expected:
            raise ConflictError("Pick allocations do not match the sales order's kit hold")
        return line.hold_location_id

    async def _held_sales_order_allocation(
        self,
        origin: "_PickOrigin",
    ) -> Optional[AllocationResult]:
        if origin.sales_order_line_id is None:
            return None
        line = await self.sales_order_crud.get_line_by_id(origin.sales_order_line_id)
        if line is None or line.hold_location_id is None or line.held_qty < line.qty:
            return None
        if origin.kit_sku_id is not None and line.kit_hold is None:
            return None
        return AllocationResult(
            lines=[
                LineAllocation(
                    sku_id=need.sku_id,
                    qty_needed=need.qty_needed,
                    qty_allocated=need.qty_needed,
                    qty_short=0,
                    allocations=[
                        SuggestedAllocation(
                            sku_id=need.sku_id,
                            location_id=line.hold_location_id,
                            qty=need.qty_needed,
                        )
                    ],
                )
                for need in origin.needs
            ],
            needs_confirm=False,
        )

    async def _origin_from_sales_order_line(self, line_id: uuid.UUID) -> "_PickOrigin":
        line = await self.sales_order_crud.get_line_by_id(line_id)
        if line is None:
            raise NotFoundError("Sales order line not found")
        order = await self.sales_order_crud.get_by_id(line.sales_order_id, for_update=True)
        if order is None:
            raise NotFoundError("Sales order not found")
        from app.services.archive_documents import assert_operational_document

        assert_operational_document(order)
        if order.status == SalesOrderStatus.CANCELLED:
            raise ConflictError("Sales order is cancelled")
        existing = await self.crud.get_active_by_sales_order_line_id(line.id)
        if existing is not None:
            raise ConflictError("Pick already exists for this sales order line")
        if line.kit_hold is not None:
            needs = [
                ComponentNeed(sku_id=uuid.UUID(part["sku_id"]), qty_needed=part["qty"])
                for part in line.kit_hold
            ]
        else:
            bom = await self.bom_crud.list_by_parent(line.sku_id)
            needs = [
                ComponentNeed(
                    sku_id=row.component_sku_id, qty_needed=whole_component_qty(row.qty, line.qty)
                )
                for row in bom
            ]
        kit_sku_id = line.sku_id if needs else None
        kit_qty = line.qty if needs else None
        if not needs:
            needs = [ComponentNeed(sku_id=line.sku_id, qty_needed=line.qty)]
        return _PickOrigin(
            source_type=PickSourceType.SALES_ORDER,
            source_id=order.id,
            kit_sku_id=kit_sku_id,
            kit_qty=kit_qty,
            customer_id=order.customer_id,
            invoice_id=None,
            needs=needs,
            sales_order_line_id=line.id,
        )

    async def _explode_document_lines(
        self,
        lines: list[tuple[uuid.UUID, int]],
    ) -> tuple[uuid.UUID, int, list[ComponentNeed]]:
        kit_qty_by_sku: dict[uuid.UUID, int] = {}
        bom_by_parent: dict[uuid.UUID, list[SkuBomLine]] = {}
        for sku_id, qty in lines:
            bom = await self.bom_crud.list_by_parent(sku_id)
            if not bom:
                continue
            kit_qty_by_sku[sku_id] = kit_qty_by_sku.get(sku_id, 0) + qty
            bom_by_parent[sku_id] = bom
        if not kit_qty_by_sku:
            raise ValidationError("Document has no kit lines")
        if len(kit_qty_by_sku) != 1:
            raise ValidationError("Pick supports one kit SKU")
        kit_sku_id, kit_qty = next(iter(kit_qty_by_sku.items()))
        needs_map: dict[uuid.UUID, int] = {}
        for parent_id, qty in kit_qty_by_sku.items():
            for bom in bom_by_parent[parent_id]:
                needs_map[bom.component_sku_id] = needs_map.get(
                    bom.component_sku_id, 0
                ) + whole_component_qty(bom.qty, qty)
        return (
            kit_sku_id,
            kit_qty,
            [ComponentNeed(sku_id=sku_id, qty_needed=qty) for sku_id, qty in needs_map.items()],
        )

    async def _explode_sku(
        self,
        sku_id: uuid.UUID,
        qty: int,
    ) -> tuple[object, int, list[ComponentNeed]]:
        sku = await self.sku_crud.get_by_id(sku_id)
        if sku is None:
            raise NotFoundError("SKU not found")
        bom = await self.bom_crud.list_by_parent(sku.id)
        if not bom:
            raise ValidationError("SKU is not a kit")
        needs = [
            ComponentNeed(
                sku_id=line.component_sku_id,
                qty_needed=whole_component_qty(line.qty, qty),
            )
            for line in bom
        ]
        return sku, qty, needs

    async def _allocate(
        self,
        needs: list[ComponentNeed],
        user_id: uuid.UUID,
    ) -> AllocationResult:
        prefer, priority = await self._settings(user_id)
        stocks = await self._stock_rows([need.sku_id for need in needs])
        return allocate(needs, stocks, prefer, priority)

    async def _settings(self, user_id: uuid.UUID) -> tuple[bool, list[uuid.UUID]]:
        user = await self.user_crud.get_by_id(user_id)
        if user is None:
            raise NotFoundError("User not found")
        settings = await self.settings_crud.get_or_create_for_team(
            (tenant_id_ctx.get() or user.team_id)
        )
        return bool(settings.always_prefer_warehouse), parse_pick_priority(settings.pick_priority)

    async def _stock_snapshot(self, sku_ids: list[uuid.UUID]) -> "_StockSnapshot":
        locations = await self.location_crud.list_all()
        stocks = await self.location_stock_crud.list_for_sku_ids(sku_ids)
        return locations, {(row.sku_id, row.location_id): row for row in stocks}

    async def _stock_rows(
        self, sku_ids: list[uuid.UUID], snapshot: Optional["_StockSnapshot"] = None
    ) -> list[LocationStockRow]:
        """Every location × SKU; ``snapshot`` must cover ``sku_ids`` when given."""
        locations, by_key = snapshot or await self._stock_snapshot(sku_ids)
        rows: list[LocationStockRow] = []
        for location in locations:
            for sku_id in sku_ids:
                stock = by_key.get((sku_id, location.id))
                rows.append(
                    LocationStockRow(
                        location_id=location.id,
                        sku_id=sku_id,
                        on_hand=stock.on_hand if stock is not None else 0,
                        location_type=location.type.value,
                        location_name=location.name,
                        is_archived=location.is_archived,
                    )
                )
        return rows

    async def _default_staging(self, user_id: uuid.UUID) -> Optional[uuid.UUID]:
        prefer, priority = await self._settings(user_id)
        locations = await self.location_crud.list_all()
        metas = [
            LocationMeta(
                location_id=location.id,
                location_type=location.type.value,
                location_name=location.name,
                is_archived=location.is_archived,
            )
            for location in locations
        ]
        return first_warehouse_id(metas, priority, prefer)

    async def _active_location(self, location_id: uuid.UUID):
        location = await self.location_crud.get_by_id(location_id)
        if location is None:
            raise NotFoundError("Location not found")
        if location.is_archived:
            raise ConflictError("Location is archived")
        return location

    async def _needs_confirm(self, pick: Pick, snapshot: Optional["_StockSnapshot"] = None) -> bool:
        needs = [
            ComponentNeed(sku_id=line.sku_id, qty_needed=line.qty_needed) for line in pick.lines
        ]
        stocks = await self._stock_rows([line.sku_id for line in pick.lines], snapshot)
        allocs = [
            SuggestedAllocation(sku_id=line.sku_id, location_id=item.location_id, qty=item.qty)
            for line in pick.lines
            for item in line.allocations
        ]
        return allocations_need_confirm(needs, stocks, allocs)

    async def _allocation_cells(
        self,
        sku_id: uuid.UUID,
        qty_by_location: dict[uuid.UUID, int],
        snapshot: Optional["_StockSnapshot"] = None,
    ) -> list:
        from app.schemas.pick import PickAllocationResponse

        stocks = {row.location_id: row for row in await self._stock_rows([sku_id], snapshot)}
        cells = []
        for location_id, stock in stocks.items():
            if stock.is_archived:
                continue
            cells.append(
                PickAllocationResponse(
                    location_id=location_id,
                    location_name=stock.location_name,
                    qty=qty_by_location.get(location_id, 0),
                    on_hand=stock.on_hand,
                )
            )
        return cells

    async def _preview_lines(self, result: AllocationResult) -> list:
        from app.schemas.pick import PickLineResponse

        lines = []
        for line in result.lines:
            sku = await self.sku_crud.get_by_id(line.sku_id)
            if sku is None:
                raise NotFoundError("SKU not found")
            qty_by_location = {item.location_id: item.qty for item in line.allocations}
            lines.append(
                PickLineResponse(
                    sku_id=line.sku_id,
                    sku_our_ref=sku.our_ref,
                    sku_name=sku.name,
                    qty_needed=line.qty_needed,
                    qty_allocated=line.qty_allocated,
                    qty_short=line.qty_short,
                    allocations=await self._allocation_cells(line.sku_id, qty_by_location),
                )
            )
        return lines

    async def _get_or_404(self, pick_id: uuid.UUID, *, for_update: bool = False) -> Pick:
        pick = await self.crud.get_by_id(pick_id, for_update=for_update)
        if pick is None:
            raise NotFoundError("Pick not found")
        return pick

    async def _to_response(
        self,
        pick: Pick,
        snapshot: Optional["_StockSnapshot"] = None,
        status: Optional[PickStatus] = None,
    ) -> PickResponse:
        from app.schemas.pick import PickLineResponse

        needs_confirm = await self._needs_confirm(pick, snapshot) if pick.lines else False
        lines = []
        for line in pick.lines:
            allocated = sum(item.qty for item in line.allocations)
            qty_by_location = {item.location_id: item.qty for item in line.allocations}
            lines.append(
                PickLineResponse(
                    sku_id=line.sku_id,
                    sku_our_ref=line.sku.our_ref,
                    sku_name=line.sku.name,
                    qty_needed=line.qty_needed,
                    qty_allocated=allocated,
                    qty_short=max(line.qty_needed - allocated, 0),
                    allocations=await self._allocation_cells(
                        line.sku_id, qty_by_location, snapshot
                    ),
                )
            )
        if status is None:
            transfers = (
                await self.transfer_crud.list_by_pick_id(pick.id)
                if pick.status == PickStatus.STAGED
                else []
            )
            status = self._reported_status(pick, transfers)
        return PickResponse(
            id=pick.id,
            number=pick.number,
            source_type=pick.source_type,
            source_id=pick.source_id,
            kit_sku_id=pick.kit_sku_id,
            kit_sku_our_ref=pick.kit_sku.our_ref if pick.kit_sku is not None else None,
            kit_sku_name=pick.kit_sku.name if pick.kit_sku is not None else None,
            kit_qty=pick.kit_qty,
            sales_order_line_id=pick.sales_order_line_id,
            status=status,
            staging_location_id=pick.staging_location_id,
            customer_id=pick.customer_id,
            customer_name=pick.customer.name if pick.customer is not None else None,
            invoice_id=pick.invoice_id,
            needs_confirm=needs_confirm,
            lines=lines,
            created_at=pick.created_at,
            updated_at=pick.updated_at,
        )


# Locations and stock rows keyed by (sku_id, location_id), read once for a list of picks.
_StockSnapshot = tuple[list[Location], dict[tuple[uuid.UUID, uuid.UUID], LocationStock]]


class _PickOrigin:
    def __init__(
        self,
        source_type: PickSourceType,
        source_id: Optional[uuid.UUID],
        kit_sku_id: Optional[uuid.UUID],
        kit_qty: Optional[int],
        customer_id: Optional[uuid.UUID],
        invoice_id: Optional[uuid.UUID],
        needs: list[ComponentNeed],
        sales_order_line_id: Optional[uuid.UUID] = None,
    ) -> None:
        self.source_type = source_type
        self.source_id = source_id
        self.kit_sku_id = kit_sku_id
        self.kit_qty = kit_qty
        self.customer_id = customer_id
        self.invoice_id = invoice_id
        self.needs = needs
        self.sales_order_line_id = sales_order_line_id
