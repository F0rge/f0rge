from __future__ import annotations

import uuid
from collections.abc import Sequence
from dataclasses import dataclass
from decimal import ROUND_HALF_UP, Decimal
from typing import Optional

from sqlalchemy import select
from sqlalchemy.ext.asyncio import AsyncSession

from app.crud.credit_note import CreditNoteCRUD
from app.crud.location import LocationCRUD
from app.crud.purchase_order import LocationStockCRUD
from app.crud.sku import SkuCRUD
from app.crud.sku_bom_line import SkuBomLineCRUD
from app.crud.stock_return import StockReturnCRUD
from app.crud.tax_invoice import TaxInvoiceCRUD
from app.models.journal import JournalDocumentType
from app.models.pick import Pick, PickSourceType
from app.models.stock_return import (
    StockReturn,
    StockReturnDisposition,
    StockReturnLine,
    StockReturnStatus,
)
from app.models.tax_invoice import InvoiceLine
from app.models.unit_cost_audit import UnitCostAuditSource
from app.schemas.page import Page, PageParams
from app.schemas.stock_return import (
    StockReturnCreate,
    StockReturnLineCreate,
    StockReturnLineResponse,
    StockReturnListItem,
    StockReturnResponse,
)
from app.services.archive_documents import assert_operational_document
from app.services.category_posting import CategoryPostingService
from app.services.chart_of_accounts import CODE_INVENTORY, LedgerPostingService
from app.services.credit_notes import CreditNoteService
from app.services.stock_movements import StockCost, StockMovementService
from app.services.stocktakes import StocktakeService
from app.services.till_invoice_pick import TillInvoicePick
from app.services.vat import CENT
from f0rge_core.exceptions import ConflictError, NotFoundError, ValidationError
from f0rge_db.crud import unit_of_work


@dataclass(frozen=True)
class RestockMovement:
    sku_id: uuid.UUID
    qty: Decimal
    unit_cost_zar: Decimal
    cogs_code: str
    cogs_zar: Decimal


class StockReturnsService:
    def __init__(self, db: AsyncSession) -> None:
        self.db = db
        self.crud = StockReturnCRUD(db)
        self.invoice_crud = TaxInvoiceCRUD(db)
        self.credit_note_crud = CreditNoteCRUD(db)
        self.location_crud = LocationCRUD(db)
        self.location_stock_crud = LocationStockCRUD(db)
        self.stock_movements = StockMovementService(db)
        self.stocktakes = StocktakeService(db)
        self.posting = LedgerPostingService(db)
        self.credit_notes = CreditNoteService(db)
        self.category_posting = CategoryPostingService(db)

    async def list(
        self,
        params: PageParams,
        status: Optional[StockReturnStatus] = None,
    ) -> Page[StockReturnListItem]:
        rows, total = await self.crud.list_page(
            limit=params.limit,
            offset=params.offset,
            q=params.q,
            status=status,
        )
        return Page(
            items=[self._to_list_item(row) for row in rows],
            total=total,
        )

    async def list_by_ids(self, return_ids: list[uuid.UUID]) -> list[StockReturnListItem]:
        return [self._to_list_item(row) for row in await self.crud.list_by_ids(return_ids)]

    async def get(self, return_id: uuid.UUID) -> StockReturnResponse:
        return self._to_response(await self._get_or_404(return_id))

    async def create(self, data: StockReturnCreate, user_id: uuid.UUID) -> StockReturnResponse:
        invoice = await self.invoice_crud.get_by_id(data.invoice_id, for_update=True)
        if invoice is None:
            raise NotFoundError("Invoice not found")
        assert_operational_document(invoice)
        await TillInvoicePick(self.db).assert_picks_confirmed(invoice.id, invoice.invoice_number)

        await self._assert_invoice_not_credited(data.invoice_id)
        await self._assert_no_active_return(data.invoice_id)

        location = await self.location_crud.get_by_id(data.location_id)
        if location is None:
            raise NotFoundError("Location not found")
        if location.is_archived:
            raise ConflictError("Cannot return to archived location")

        invoice_lines_by_id = {line.id: line for line in invoice.lines}
        self._validate_lines(data.lines, invoice_lines_by_id)
        line_models = await self._build_line_models(data.lines, invoice_lines_by_id)
        if data.disposition == StockReturnDisposition.RESTOCK:
            await self._restock_movements(line_models, invoice_lines_by_id, data.location_id)

        stock_return = StockReturn(
            return_number="",
            invoice_id=invoice.id,
            location_id=data.location_id,
            reason=data.reason,
            disposition=data.disposition,
            notes=data.notes,
            status=StockReturnStatus.DRAFT,
            created_by_user_id=user_id,
            lines=line_models,
        )

        async with unit_of_work(self.db):
            stock_return.return_number = await self.crud.get_next_return_number()
            await self.crud.add_and_flush(stock_return)

        return self._to_response(await self._get_or_404(stock_return.id))

    async def complete(self, return_id: uuid.UUID, user_id: uuid.UUID) -> StockReturnResponse:
        invoice_id = await self.db.scalar(
            select(StockReturn.invoice_id).where(StockReturn.id == return_id)
        )
        if invoice_id is None:
            raise NotFoundError("Return not found")
        await self.invoice_crud.get_by_id(invoice_id, for_update=True)
        async with unit_of_work(self.db):
            stock_return = await self.crud.get_by_id(return_id, for_update=True)
            if stock_return is None:
                raise NotFoundError("Return not found")
            if stock_return.status != StockReturnStatus.DRAFT:
                raise ConflictError("Return is not a draft")
            if not stock_return.lines:
                raise ValidationError("Return has no lines")

            await self._assert_invoice_not_credited(stock_return.invoice_id)
            invoice = await self.invoice_crud.get_by_id(stock_return.invoice_id, for_update=True)
            assert invoice is not None
            await TillInvoicePick(self.db).assert_picks_confirmed(
                invoice.id, invoice.invoice_number
            )
            invoice_lines_by_id = {line.id: line for line in invoice.lines}
            self._validate_lines(stock_return.lines, invoice_lines_by_id)
            movements: list[RestockMovement] = []
            if stock_return.disposition == StockReturnDisposition.RESTOCK:
                movements = await self._restock_movements(
                    stock_return.lines, invoice_lines_by_id, stock_return.location_id
                )
                await self.stocktakes.assert_location_unlocked(stock_return.location_id)
            subtotal, vat_amount, total_inc, sales_splits = self._compute_credit_amounts(
                stock_return.lines,
                invoice_lines_by_id,
            )
            credit_note = await self.credit_notes.create_for_return(
                invoice=invoice,
                reason=stock_return.reason.value,
                subtotal_ex_vat=subtotal,
                vat_amount=vat_amount,
                total_inc_vat=total_inc,
                sales_splits=sales_splits,
            )
            stock_return.credit_note_id = credit_note.id
            stock_return.status = StockReturnStatus.COMPLETED

            if movements:
                total_cogs = Decimal(0)
                cogs_parts: list[tuple[str, Decimal, Decimal]] = []
                for movement in sorted(movements, key=lambda row: row.sku_id):
                    await self.stock_movements.apply_incoming_qty(
                        sku_id=movement.sku_id,
                        location_id=stock_return.location_id,
                        qty=movement.qty,
                        unit_cost_zar=movement.unit_cost_zar,
                        user_id=user_id,
                        source=UnitCostAuditSource.RETURN,
                        note=f"Return {stock_return.return_number} restock",
                    )
                    total_cogs += movement.cogs_zar
                    cogs_parts.append((movement.cogs_code, Decimal(0), movement.cogs_zar))

                if total_cogs > 0:
                    await self.posting.post(
                        JournalDocumentType.CREDIT_NOTE,
                        credit_note.id,
                        f"COGS reverse for return {stock_return.return_number}",
                        self.category_posting.collapse(
                            [
                                (CODE_INVENTORY, total_cogs, Decimal(0)),
                                *cogs_parts,
                            ]
                        ),
                        entry_date=credit_note.issue_date,
                    )

        return self._to_response(await self._get_or_404(stock_return.id))

    async def cancel(self, return_id: uuid.UUID) -> StockReturnResponse:
        async with unit_of_work(self.db):
            stock_return = await self.crud.get_by_id(return_id, for_update=True)
            if stock_return is None:
                raise NotFoundError("Return not found")
            if stock_return.status != StockReturnStatus.DRAFT:
                raise ConflictError("Return is not a draft")
            stock_return.status = StockReturnStatus.CANCELLED
        return self._to_response(await self._get_or_404(stock_return.id))

    async def _get_or_404(self, return_id: uuid.UUID) -> StockReturn:
        stock_return = await self.crud.get_by_id(return_id)
        if stock_return is None:
            raise NotFoundError("Return not found")
        return stock_return

    async def _require_draft(self, return_id: uuid.UUID) -> StockReturn:
        stock_return = await self._get_or_404(return_id)
        if stock_return.status != StockReturnStatus.DRAFT:
            raise ConflictError("Return is not a draft")
        return stock_return

    async def _assert_invoice_not_credited(self, invoice_id: uuid.UUID) -> None:
        existing_cn = await self.credit_note_crud.get_by_invoice_id(invoice_id)
        if existing_cn is not None:
            raise ConflictError("This invoice has already been credited")

    async def _assert_no_active_return(self, invoice_id: uuid.UUID) -> None:
        existing = await self.crud.get_active_by_invoice_id(invoice_id)
        if existing is not None:
            raise ConflictError("This invoice already has a return")

    @staticmethod
    def _validate_lines(
        lines: Sequence[StockReturnLineCreate | StockReturnLine],
        invoice_lines_by_id: dict[uuid.UUID, InvoiceLine],
    ) -> None:
        seen_invoice_lines: set[uuid.UUID] = set()

        for line in lines:
            if line.invoice_line_id in seen_invoice_lines:
                raise ValidationError("Duplicate invoice line on return")
            seen_invoice_lines.add(line.invoice_line_id)

            invoice_line = invoice_lines_by_id.get(line.invoice_line_id)
            if invoice_line is None:
                raise ValidationError("Invoice line does not belong to this invoice")
            if line.qty > invoice_line.qty:
                raise ValidationError("Return quantity exceeds invoice line quantity")

    async def _build_line_models(
        self,
        lines: list[StockReturnLineCreate],
        invoice_lines_by_id: dict[uuid.UUID, InvoiceLine],
    ) -> list[StockReturnLine]:
        models: list[StockReturnLine] = []
        for line in lines:
            invoice_line = invoice_lines_by_id[line.invoice_line_id]
            sku_id = invoice_line.sku_id
            if sku_id is None and line.sku_id is not None:
                if await SkuCRUD(self.db).get_by_id(line.sku_id) is None:
                    raise NotFoundError("SKU not found")
                sku_id = line.sku_id

            models.append(
                StockReturnLine(
                    invoice_line_id=line.invoice_line_id,
                    sku_id=sku_id,
                    qty=line.qty,
                )
            )

        return models

    async def _restock_movements(
        self,
        lines: list[StockReturnLine],
        invoice_lines_by_id: dict[uuid.UUID, InvoiceLine],
        location_id: uuid.UUID,
    ) -> list[RestockMovement]:
        movements: list[RestockMovement] = []
        for line in lines:
            invoice_line = invoice_lines_by_id[line.invoice_line_id]
            if invoice_line.till_no_stock_required:
                continue
            sku_id = invoice_line.sku_id
            if sku_id is None:
                raise ValidationError("Restock is only available for till sales")
            if invoice_line.kit_fulfillment is not None:
                movements.extend(self._kit_restock_movements(invoice_line, line.qty))
                continue
            unit_cost = invoice_line.unit_cost_zar
            if unit_cost is None:
                unit_cost = await self._legacy_restock_cost(invoice_line, sku_id, location_id)
            qty = Decimal(line.qty)
            movements.append(
                RestockMovement(
                    sku_id,
                    qty,
                    unit_cost,
                    await self.category_posting.cogs_code_for_sku(line.sku),
                    StockCost(qty, unit_cost).total_zar,
                )
            )
        if not movements:
            raise ValidationError("Non-stock till services cannot be restocked. Select Write off.")
        return movements

    async def _legacy_restock_cost(
        self, invoice_line: InvoiceLine, sku_id: uuid.UUID, location_id: uuid.UUID
    ) -> Decimal:
        # A current recipe can flag a likely historical kit, but cannot supply its components.
        has_bom = await SkuBomLineCRUD(self.db).parent_ids_with_bom([sku_id])
        kit_pick_id = await self.db.scalar(
            select(Pick.id)
            .where(
                Pick.invoice_id == invoice_line.invoice_id,
                Pick.source_type == PickSourceType.TILL,
                Pick.kit_sku_id == sku_id,
            )
            .limit(1)
        )
        if has_bom or kit_pick_id is not None:
            raise ValidationError(
                "This kit's original stock movements are unavailable. Select Write off to credit it."
            )

        # Older and part-picked ordinary stock lines still use the destination's average cost.
        loc_stock = await self.location_stock_crud.get_by_sku_and_location(sku_id, location_id)
        if loc_stock is None or loc_stock.unit_cost_zar is None:
            raise ValidationError(
                "Original stock cost is unavailable for this line. Select Write off to credit it."
            )
        return loc_stock.unit_cost_zar

    @staticmethod
    def _kit_restock_movements(invoice_line: InvoiceLine, return_qty: int) -> list[RestockMovement]:
        fulfillment = invoice_line.kit_fulfillment
        assert fulfillment is not None
        components = fulfillment["components"]
        totals: dict[str, int] = {}
        for component in components:
            sku_id = component["sku_id"]
            totals[sku_id] = totals.get(sku_id, 0) + component["qty"]

        remaining: dict[str, int] = {}
        for sku_id, sold_qty in totals.items():
            qty, remainder = divmod(sold_qty * return_qty, invoice_line.qty)
            if remainder:
                raise ValidationError(
                    "This kit quantity would return part of a component. "
                    "Change the return quantity or select Write off."
                )
            remaining[sku_id] = qty

        movements = []
        for component in components:
            sku_id = component["sku_id"]
            sold_qty = component["qty"]
            qty = min(remaining[sku_id], sold_qty)
            if not qty:
                continue
            remaining[sku_id] -= qty
            # The invoice permits one credit note. Take whole units in recorded withdrawal
            # order, using the original cents for a whole lot and prorating a partial lot.
            cogs = (Decimal(component["total_zar"]) * qty / sold_qty).quantize(
                CENT, rounding=ROUND_HALF_UP
            )
            movements.append(
                RestockMovement(
                    uuid.UUID(sku_id),
                    Decimal(qty),
                    Decimal(component["unit_cost_zar"]),
                    fulfillment["cogs_account_code"],
                    cogs,
                )
            )
        return movements

    @staticmethod
    def _compute_credit_amounts(
        lines: list[StockReturnLine],
        invoice_lines_by_id: dict[uuid.UUID, InvoiceLine],
    ) -> tuple[Decimal, Decimal, Decimal, list[tuple[Optional[uuid.UUID], Decimal]]]:
        subtotal = Decimal(0)
        vat_total = Decimal(0)
        total_inc = Decimal(0)
        sales_splits: list[tuple[Optional[uuid.UUID], Decimal]] = []
        for line in lines:
            invoice_line = invoice_lines_by_id[line.invoice_line_id]
            if line.qty == invoice_line.qty:
                ex_vat = invoice_line.ex_vat
                line_vat = invoice_line.vat_amount
                inc_vat = invoice_line.inc_vat
            else:
                # The posted extended line is authoritative. The stored unit
                # is rounded for display and can differ when multiplied back.
                ex_vat = (invoice_line.ex_vat * line.qty / invoice_line.qty).quantize(
                    CENT, rounding=ROUND_HALF_UP
                )
                line_vat = (invoice_line.vat_amount * line.qty / invoice_line.qty).quantize(
                    CENT, rounding=ROUND_HALF_UP
                )
                inc_vat = ex_vat + line_vat
            subtotal += ex_vat
            vat_total += line_vat
            total_inc += inc_vat
            sales_splits.append((invoice_line.sku_id, ex_vat))
        return subtotal, vat_total, total_inc, sales_splits

    @staticmethod
    def _to_list_item(stock_return: StockReturn) -> StockReturnListItem:
        return StockReturnListItem(
            id=stock_return.id,
            return_number=stock_return.return_number,
            invoice_id=stock_return.invoice_id,
            invoice_number=stock_return.invoice.invoice_number,
            location_id=stock_return.location_id,
            location_name=stock_return.location.name,
            credit_note_id=stock_return.credit_note_id,
            reason=stock_return.reason,
            disposition=stock_return.disposition,
            status=stock_return.status,
            notes=stock_return.notes,
            created_at=stock_return.created_at,
            updated_at=stock_return.updated_at,
        )

    def _to_response(self, stock_return: StockReturn) -> StockReturnResponse:
        return StockReturnResponse(
            id=stock_return.id,
            return_number=stock_return.return_number,
            invoice_id=stock_return.invoice_id,
            invoice_number=stock_return.invoice.invoice_number,
            location_id=stock_return.location_id,
            location_name=stock_return.location.name,
            credit_note_id=stock_return.credit_note_id,
            reason=stock_return.reason,
            disposition=stock_return.disposition,
            status=stock_return.status,
            notes=stock_return.notes,
            lines=[
                StockReturnLineResponse(
                    id=line.id,
                    invoice_line_id=line.invoice_line_id,
                    sku_id=line.sku_id,
                    description=line.invoice_line.description,
                    qty=line.qty,
                    unit_ex_vat=line.invoice_line.unit_ex_vat,
                )
                for line in stock_return.lines
            ],
            created_at=stock_return.created_at,
            updated_at=stock_return.updated_at,
        )
