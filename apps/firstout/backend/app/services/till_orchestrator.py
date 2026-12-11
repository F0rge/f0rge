from __future__ import annotations

import datetime
import uuid
from dataclasses import dataclass
from decimal import Decimal
from typing import Optional

from sqlalchemy import select
from sqlalchemy.ext.asyncio import AsyncSession

from app.shop_dates import shop_today
from app.crud.customer import CustomerCRUD
from app.crud.location import LocationCRUD
from app.services.sales_staff import SalesStaffService
from app.services.party_archive import assert_customer_active
from app.services.sellability import assert_sku_sellable
from app.services.sku_archive import SkuArchiveService
from app.services.quantities import whole_available_quantity
from app.crud.payment import PaymentCRUD
from app.crud.pick import PickCRUD
from app.crud.purchase_order import LocationStockCRUD
from app.crud.sku import SkuCRUD
from app.crud.sku_bom_line import SkuBomLineCRUD
from app.crud.tax_invoice import TaxInvoiceCRUD
from app.crud.transfer import TransferCRUD
from app.crud.user import TeamCRUD
from app.models.pick import Pick, PickSourceType, PickStatus
from app.models.books_event import BooksDocumentType, BooksEventAction
from app.models.journal import JournalDocumentType
from app.models.location import LocationType
from app.models.payment import Payment, PaymentDirection
from app.models.quote import QuoteStatus
from app.models.customer import Customer
from app.models.sku import Sku
from app.models.tax_invoice import InvoiceLine, KitComponentWithdrawal
from app.models.transfer import TransferStatus
from app.models.unit_cost_audit import UnitCostAuditSource
from app.schemas.invoice import InvoiceLineResponse
from app.schemas.sale_line_pricing import SaleLinePrice, SalePricePreview
from app.schemas.till import (
    TillPriceRequest,
    TillSaleCreate,
    TillSaleLocationStock,
    TillSaleResponse,
)
from app.services.sku_bom import whole_component_qty
from app.services.books_events import BooksEventService
from app.services.category_posting import CategoryPostingService
from app.services.customer_credit import CustomerCreditService
from app.services.stock_movements import StockMovementService
from app.services.chart_of_accounts import (
    CODE_AR,
    CODE_BANK,
    CODE_INVENTORY,
    LedgerPostingService,
)
from app.services.stocktakes import StocktakeService
from app.services.till_invoice_pick import TillInvoicePick
from app.services.till_kit_pick import (
    REASON_MISSING_PARTS,
    REASON_SPLIT_PICK,
    kit_pick_message,
)
from app.services.till_seed import WALK_IN_CUSTOMER_NAME
from app.exceptions import (
    BasketExpiredSignal,
    KitRequiresPickError,
    TillPriceConflictError,
)
from app.services.sale_line_pricing import PricingAuthority, SaleLinePricing, SaleLineRequest
from app.services.tax_invoice_issue import TaxInvoiceIssue
from app.services.suspect_price import annotate_line_warnings
from app.services.vat import CENT, ex_to_inc
from f0rge_core.exceptions import ConflictError, NotFoundError, ValidationError
from f0rge_db.crud import unit_of_work


@dataclass(frozen=True)
class StockWithdrawal:
    sku_id: uuid.UUID
    location_id: uuid.UUID
    qty: int
    sku_ref: str


@dataclass(frozen=True)
class TillStockLine:
    index: int
    sku: Sku
    withdrawals: list[StockWithdrawal]
    is_kit: bool
    pick: Optional[Pick]


class TillOrchestrator:
    def __init__(self, db: AsyncSession) -> None:
        self.db = db
        self.location_stock_crud = LocationStockCRUD(db)
        self.sku_crud = SkuCRUD(db)
        self.invoice_crud = TaxInvoiceCRUD(db)
        self.payment_crud = PaymentCRUD(db)
        self.customer_crud = CustomerCRUD(db)
        self.posting = LedgerPostingService(db)
        self.category_posting = CategoryPostingService(db)
        self.events = BooksEventService(db)
        self.credit = CustomerCreditService(db)
        self.stock_movements = StockMovementService(db)
        self.bom_crud = SkuBomLineCRUD(db)
        self.pick_crud = PickCRUD(db)

    async def _active_customer(self, request: TillPriceRequest) -> Customer:
        if request.customer_id is None:
            customer = await self._get_walk_in_customer()
        else:
            customer = await self.customer_crud.get_by_id(request.customer_id)
            if customer is None:
                raise NotFoundError("Customer not found")
        assert_customer_active(customer)
        return customer

    async def _price_cart(
        self,
        request: TillPriceRequest,
        customer: Customer,
        user_id: Optional[uuid.UUID],
        *,
        enforce: bool,
    ) -> tuple[list[Sku], SalePricePreview]:
        skus = []
        for line in request.lines:
            sku = await self.sku_crud.get_by_id(line.sku_id)
            if sku is None:
                raise NotFoundError("SKU not found")
            if sku.is_sellable is False:
                assert_sku_sellable(sku)
            skus.append(sku)
        pricing = await SaleLinePricing.for_customer(
            self.db,
            customer,
            await PricingAuthority.of(self.db, user_id),
            enforce_required_list=True,
        )
        # Saved quantities still to hand out, per SKU; each one exempts one line, once.
        kept = await self._kept_quantities(request, customer, user_id)
        requests = []
        for sku, line in zip(skus, request.lines, strict=True):
            pool = kept.get(sku.id, [])
            saved_qty = line.qty if line.qty in pool else None
            if saved_qty is not None:
                pool.remove(saved_qty)
            # Only the quantity is kept: prices and discounts are authorised afresh.
            requests.append(
                SaleLineRequest(
                    sku=sku,
                    qty=line.qty,
                    discount_percent=line.discount_percent,
                    saved_qty=saved_qty,
                )
            )
        preview = await pricing.price(requests, enforce=enforce)
        return skus, preview

    async def _kept_quantities(
        self, request: TillPriceRequest, customer: Customer, user_id: Optional[uuid.UUID]
    ) -> dict[uuid.UUID, list[int]]:
        """Per SKU, the quantities a saved quote or held sale already holds for this cart.

        A line at one of them is not checked against the SKU's selling rule, so a rule
        tightened after saving never blocks finishing the sale (SPEC 5.3, ADR 0002's kept
        values). A quote counts only while it can still be sold and only for its own
        customer; held quantities travel in the caller's basket lines as ``kept_qty``.
        """
        kept: dict[uuid.UUID, list[int]] = {}
        if request.basket_id is not None and user_id is not None:
            from app.services.till_basket import TillBasketService

            basket = await TillBasketService(self.db).get_owned(request.basket_id, user_id)
            for stored in basket.lines:
                if stored.get("kept_qty"):
                    kept.setdefault(uuid.UUID(stored["sku_id"]), []).append(int(stored["kept_qty"]))
        if request.quote_id is not None:
            from app.services.quotes import QuotesService

            quote = await QuotesService(self.db).sellable_quote(request.quote_id)
            if quote is not None and quote.customer_id == customer.id:
                for quote_line in quote.lines:
                    kept.setdefault(quote_line.sku_id, []).append(quote_line.qty)
        return kept

    async def preview_prices(
        self, request: TillPriceRequest, user_id: uuid.UUID
    ) -> SalePricePreview:
        customer = await self._active_customer(request)
        _, preview = await self._price_cart(request, customer, user_id, enforce=False)
        return preview

    async def create_sale(
        self, data: TillSaleCreate, user_id: Optional[uuid.UUID] = None
    ) -> TillSaleResponse:
        # Taken before any lock wait: a request that started before expiry completes.
        started = datetime.datetime.now(datetime.timezone.utc)
        team = await TeamCRUD(self.db).get_first()
        if team is None:
            raise NotFoundError("Team not found")

        await StocktakeService(self.db).assert_location_unlocked(data.location_id)
        location = await LocationCRUD(self.db).get_by_id(data.location_id)
        if location is None:
            raise NotFoundError("Location not found")
        if location.is_archived:
            raise ConflictError("Cannot sell from archived location")
        if location.type != LocationType.SHOWROOM:
            raise ConflictError("Till sales are only allowed at showroom locations")
        await SalesStaffService(self.db).check_sale_colleague(data.sales_staff_id)
        quote = None
        quote_number: Optional[str] = None
        if data.quote_id is not None:
            from app.services.quotes import QuotesService

            # Locked until the sale commits: a quote converts into exactly one invoice.
            quote = await QuotesService(self.db).lock_for_conversion(data.quote_id)
            quote_number = quote.quote_number

        from app.services.till_basket import TillBasketService

        baskets = TillBasketService(self.db)
        basket = None
        if data.basket_id is not None:
            if user_id is None:
                raise ValidationError("A basket sale needs a signed-in user")
            # An expired basket is emptied and refused here, before anything posts.
            try:
                basket = await baskets.lock_live(data.basket_id, user_id, data.location_id, started)
            except BasketExpiredSignal as expired:
                await baskets.refuse_expired(expired)
                raise
            baskets.assert_matches(basket, data.lines, data.basket_version)
            await baskets.prune(started)

        customer = await self._active_customer(data)
        on_account = data.tender == "statement"
        # Pay on statement takes any customer: no credit hold or limit checks.
        credit_checked = not on_account and not self.credit.is_walk_in(customer)
        override_note = None
        if credit_checked:
            override_note = await self.credit.authorize_override(
                credit_override=data.credit_override,
                credit_override_reason=data.credit_override_reason,
                user_id=user_id,
            )
            await self.credit.assert_not_held(customer, credit_override=data.credit_override)
        sale_date = shop_today(started)
        if data.due_date is not None and data.due_date < sale_date:
            raise ValidationError("Due date cannot be before the issue date")

        line_inputs: list[tuple[Sku, SaleLinePrice]] = []
        stock_lines: list[TillStockLine] = []
        non_stock_service_sku_ids: set[uuid.UUID] = set()
        reserved: dict[uuid.UUID, int] = {}
        remainders: dict[uuid.UUID, int] = {}
        picks_to_link: list[Pick] = []
        kit_blocks: list[dict] = []
        used_pick_ids: set[uuid.UUID] = set()
        candidate_pick_ids: list[uuid.UUID] = []
        for candidate in [*data.pick_ids, data.pick_id]:
            if candidate is not None and candidate not in candidate_pick_ids:
                candidate_pick_ids.append(candidate)
        pick_id: Optional[uuid.UUID] = None

        await SkuArchiveService(self.db).lock_skus([line.sku_id for line in data.lines])
        skus, preview = await self._price_cart(data, customer, user_id, enforce=True)
        if data.price_revision is not None and data.price_revision != preview.price_revision:
            raise TillPriceConflictError(
                "Prices changed. Review the new total before completing the sale."
            )
        # Plan explicit picks first so an ordinary basket line cannot claim their units
        # at the showroom, regardless of its position on the invoice.
        picked_lines: dict[int, tuple[Pick, list[StockWithdrawal]]] = {}
        for index, (sku, line) in enumerate(zip(skus, preview.lines, strict=True)):
            if sku.is_archived and sku.is_sellable is not False:
                pick = await self._existing_archived_pick(
                    candidate_pick_ids, sku, line.qty, customer.id, used_pick_ids
                )
            else:
                assert_sku_sellable(sku)
                pick = await self._matching_kit_pick(
                    candidate_pick_ids, sku.id, line.qty, used_pick_ids
                )
            if pick is None:
                continue
            withdrawals = await self._pick_withdrawals(pick)
            picked_lines[index] = (pick, withdrawals)
            picks_to_link.append(pick)
            for item in withdrawals:
                if item.location_id == data.location_id:
                    reserved[item.sku_id] = reserved.get(item.sku_id, 0) + item.qty

        for index, (sku, line) in enumerate(zip(skus, preview.lines, strict=True)):
            picked = picked_lines.get(index)
            pick = None
            if picked is not None:
                pick, withdrawals = picked
                is_kit = True
            elif bom_lines := await self.bom_crud.list_by_parent(sku.id):
                is_kit = True
                withdrawals, block = await self._showroom_kit_plan(
                    sku=sku,
                    line_qty=line.qty,
                    bom_lines=bom_lines,
                    location_id=data.location_id,
                    location_name=location.name,
                    reserved=reserved,
                )
                if block is not None:
                    kit_blocks.append(block)
                    continue
            elif sku.till_no_stock_required:
                non_stock_service_sku_ids.add(sku.id)
                line_inputs.append((sku, line))
                continue
            else:
                is_kit = False
                location_stock = await self.location_stock_crud.get_by_sku_and_location(
                    line.sku_id,
                    data.location_id,
                )
                available = (
                    location_stock.on_hand if location_stock is not None else 0
                ) - reserved.get(sku.id, 0)
                here = line.qty
                if available < line.qty:
                    if basket is None:
                        raise ConflictError(
                            f"Insufficient on-hand quantity for {sku.our_ref} at this location"
                        )
                    # The showroom gives what it has. The rest is picked against the invoice.
                    here = min(line.qty, whole_available_quantity(max(available, 0)))
                    remainders[sku.id] = remainders.get(sku.id, 0) + line.qty - here
                if here == 0:
                    line_inputs.append((sku, line))
                    continue
                reserved[sku.id] = reserved.get(sku.id, 0) + here
                withdrawals = [StockWithdrawal(sku.id, data.location_id, here, sku.our_ref)]

            stock_lines.append(TillStockLine(len(line_inputs), sku, withdrawals, is_kit, pick))
            line_inputs.append((sku, line))

        if kit_blocks:
            raise KitRequiresPickError(kit_blocks)

        subtotal = preview.subtotal_ex_vat
        total_inc = preview.total_inc_vat
        invoice_line_models: list[InvoiceLine] = []

        for index, (sku, line) in enumerate(line_inputs):
            invoice_line_models.append(
                InvoiceLine(
                    description=sku.name,
                    qty=line.qty,
                    unit_ex_vat=line.unit_ex_vat,
                    discount_percent=line.discount_percent,
                    ex_vat=line.ex_vat,
                    inc_vat=line.inc_vat,
                    vat_amount=line.vat_amount,
                    sort_order=index,
                    sku_id=sku.id,
                    price_warning=line.price_warning,
                    till_no_stock_required=sku.id in non_stock_service_sku_ids,
                )
            )

        if subtotal <= 0:
            raise ValidationError("Sale total must be positive")

        if credit_checked:
            await self.credit.assert_within_limit(
                customer, total_inc, credit_override=data.credit_override
            )

        async with unit_of_work(self.db):
            invoice = await TaxInvoiceIssue(self.db).issue(
                customer=customer,
                issue_date=sale_date,
                due_date=data.due_date,
                lines=invoice_line_models,
                vat_rate=preview.vat_rate,
                prices_include_vat=preview.prices_include_vat,
                memo="Till tax invoice",
                actor_user_id=user_id,
                event_note=override_note,
                sales_staff_id=data.sales_staff_id,
                on_account=on_account,
                note_printed=data.note_printed,
                note_internal=data.note_internal,
                source="till",
            )
            invoice_number = invoice.invoice_number

            payment: Optional[Payment] = None
            if not on_account:
                payment = Payment(
                    payment_number=await self.payment_crud.get_next_payment_number(),
                    direction=PaymentDirection.IN,
                    invoice_id=invoice.id,
                    amount=total_inc,
                    currency="ZAR",
                    fx_to_zar=Decimal("1"),
                    amount_zar=total_inc,
                    fx_gain_loss_zar=Decimal(0),
                    paid_on=sale_date,
                    tender=data.tender,
                )
                await self.payment_crud.add_and_flush(payment)
                await self.posting.post(
                    JournalDocumentType.PAYMENT,
                    payment.id,
                    f"Till payment {payment.payment_number} ({data.tender})",
                    [
                        (CODE_BANK, total_inc, Decimal(0)),
                        (CODE_AR, Decimal(0), total_inc),
                    ],
                    entry_date=sale_date,
                )

            # COGS and its invoice snapshot come from the same locked stock rows.
            total_cogs = Decimal(0)
            cogs_parts: list[tuple[str, Decimal, Decimal]] = []
            for plan in stock_lines:
                invoice_line = invoice_line_models[plan.index]
                line_cogs = Decimal(0)
                components: list[KitComponentWithdrawal] = []
                for item in plan.withdrawals:
                    taken = await self.stock_movements.apply_outgoing_qty(
                        sku_id=item.sku_id,
                        location_id=item.location_id,
                        qty=Decimal(item.qty),
                        user_id=user_id,
                        source=UnitCostAuditSource.TILL,
                        note=f"Till sale {invoice_number}",
                        # Keep the existing rollout guard for the till audit enum.
                        record_audit=False,
                    )
                    if taken.unit_cost_zar is None:
                        raise ConflictError(f"No unit cost for {item.sku_ref} at this location")
                    line_cogs += taken.total_zar
                    if plan.is_kit:
                        components.append(
                            KitComponentWithdrawal(
                                sku_id=str(item.sku_id),
                                location_id=str(item.location_id),
                                qty=item.qty,
                                unit_cost_zar=str(taken.unit_cost_zar),
                                total_zar=str(taken.total_zar),
                            )
                        )
                    elif item.qty == invoice_line.qty:
                        invoice_line.unit_cost_zar = taken.unit_cost_zar
                account_code = await self.category_posting.cogs_code_for_sku(plan.sku)
                if plan.is_kit:
                    invoice_line.kit_fulfillment = {
                        "pick_id": str(plan.pick.id) if plan.pick is not None else None,
                        "cogs_account_code": account_code,
                        "components": components,
                    }
                total_cogs += line_cogs
                cogs_parts.append((account_code, line_cogs, Decimal(0)))

            if total_cogs > 0:
                await self.posting.post(
                    JournalDocumentType.INVOICE,
                    invoice.id,
                    f"COGS for till sale {invoice_number}",
                    self.category_posting.collapse(
                        [
                            *cogs_parts,
                            (CODE_INVENTORY, Decimal(0), total_cogs),
                        ]
                    ),
                    entry_date=sale_date,
                )

            for pick in picks_to_link:
                pick.invoice_id = invoice.id

            if quote is not None:
                quote.status = QuoteStatus.CONVERTED
                quote.converted_invoice_id = invoice.id

            if payment is not None:
                invoice.amount_paid = total_inc
            if basket is not None:
                # Releases the basket's reservations in the transaction that deducts stock.
                await baskets.set_contents(basket)
            if remainders:
                # Same transaction: the units are never unreserved, and the pick exists with them.
                assert user_id is not None
                TillInvoicePick(self.db).reserve(invoice.id, data.location_id, remainders)
                from app.services.picks import PickService

                till_pick = await PickService(self.db).stage_till_invoice_pick(
                    invoice.id, customer.id, remainders, user_id
                )
                pick_id = till_pick.id
            if payment is not None:
                await self.events.record(
                    BooksDocumentType.PAYMENT,
                    payment.id,
                    BooksEventAction.CREATED,
                    actor_user_id=user_id,
                )
            await self.invoice_crud.commit_refresh(invoice)

        if user_id is not None:
            from app.services.picks import PickService

            pick_service = PickService(self.db)
            for pick in picks_to_link:
                await pick_service.ensure_delivery(pick.id, user_id)

        reloaded = await self.invoice_crud.get_by_id(invoice.id)
        assert reloaded is not None

        remaining_stock = await self.location_stock_crud.get_by_sku_and_location(
            line_inputs[0][0].id,
            data.location_id,
        )
        on_hand = remaining_stock.on_hand if remaining_stock is not None else 0

        sale = TillSaleResponse(
            invoice_id=reloaded.id,
            pick_id=pick_id,
            invoice_number=reloaded.invoice_number,
            payment_id=payment.id if payment is not None else None,
            payment_number=payment.payment_number if payment is not None else None,
            tender=data.tender,
            issue_date=reloaded.issue_date,
            due_date=reloaded.due_date,
            on_account=reloaded.on_account,
            quote_number=quote_number,
            subtotal_ex_vat=reloaded.subtotal_ex_vat,
            vat_amount=reloaded.vat_amount.quantize(CENT),
            total_inc_vat=reloaded.total_inc_vat.quantize(CENT),
            prices_include_vat=reloaded.prices_include_vat,
            vat_rate=reloaded.vat_rate,
            lines=[
                InvoiceLineResponse(
                    id=line.id,
                    description=line.description,
                    qty=line.qty,
                    unit_ex_vat=line.unit_ex_vat,
                    unit_inc_vat=ex_to_inc(line.unit_ex_vat, reloaded.vat_rate),
                    discount_percent=line.discount_percent,
                    ex_vat=line.ex_vat,
                    inc_vat=line.inc_vat.quantize(CENT),
                    vat_amount=line.vat_amount.quantize(CENT),
                    sort_order=line.sort_order,
                    sku_id=line.sku_id,
                    price_warning=line.price_warning,
                    till_no_stock_required=line.till_no_stock_required,
                )
                for line in reloaded.lines
            ],
            location=TillSaleLocationStock(
                location_id=location.id,
                location_name=location.name,
                on_hand=on_hand,
            ),
        )
        await annotate_line_warnings(
            self.db,
            sale.lines,
            viewer_user_id=user_id,
            inclusive_vat_rate=reloaded.vat_rate if reloaded.prices_include_vat else None,
        )
        return sale

    async def _existing_archived_pick(
        self,
        pick_ids,
        sku,
        qty,
        customer_id,
        used_pick_ids,
    ) -> Pick:
        """Finish an exact pre-archive commitment; never mint another archived sale."""
        if sku.archived_at is None:
            raise ValidationError(f"Restore SKU {sku.our_ref} before adding it to new business")
        for pick_id in sorted(pick_ids, key=str):
            if pick_id in used_pick_ids:
                continue
            # The lifecycle team lock serializes till sales; the pick row lock also
            # protects against an existing pick cancellation during this handoff.
            pick = await self.pick_crud.get_by_id(pick_id, for_update=True)
            if (
                pick is None
                or pick.source_type != PickSourceType.TILL
                or pick.kit_sku_id != sku.id
                or pick.kit_qty != qty
                or pick.invoice_id is not None
                or pick.status not in (PickStatus.CONFIRMED, PickStatus.PICKING, PickStatus.STAGED)
                or pick.created_at > sku.archived_at
                or (pick.customer_id is not None and pick.customer_id != customer_id)
            ):
                continue
            used_pick_ids.add(pick.id)
            return pick
        raise ValidationError(
            f"Restore SKU {sku.our_ref} before adding it to new business; "
            "only its exact, unconsumed pre-archive pick can be completed"
        )

    async def _matching_kit_pick(
        self,
        pick_ids: list[uuid.UUID],
        sku_id: uuid.UUID,
        line_qty: int,
        used_pick_ids: set[uuid.UUID],
    ) -> Optional[Pick]:
        invoiced_match = False
        for pick_id in pick_ids:
            if pick_id in used_pick_ids:
                continue
            pick = await self.pick_crud.get_by_id(pick_id, for_update=True)
            if (
                pick is None
                or pick.source_type != PickSourceType.TILL
                or pick.status not in (PickStatus.CONFIRMED, PickStatus.PICKING, PickStatus.STAGED)
                or pick.kit_sku_id != sku_id
                or pick.kit_qty != line_qty
            ):
                continue
            if pick.invoice_id is not None:
                invoiced_match = True
                continue
            used_pick_ids.add(pick_id)
            return pick
        if invoiced_match:
            raise ConflictError("Pick is already linked to an invoice")
        return None

    async def _component_on_hand_total(self, sku_id: uuid.UUID) -> int:
        rows = await self.location_stock_crud.list_by_sku_id(sku_id)
        total = 0
        for row in rows:
            location = row.location
            if location is not None and location.is_archived:
                continue
            total += whole_available_quantity(row.on_hand)
        return total

    async def _kit_block_reason(
        self,
        bom_lines,
        line_qty: int,
        reserved: dict[uuid.UUID, int],
    ) -> str:
        for bom in bom_lines:
            need = whole_component_qty(bom.qty, line_qty)
            available = await self._component_on_hand_total(bom.component_sku_id)
            available -= reserved.get(bom.component_sku_id, 0)
            if available < need:
                return REASON_MISSING_PARTS
        return REASON_SPLIT_PICK

    async def _showroom_kit_plan(
        self,
        sku: Sku,
        line_qty: int,
        bom_lines,
        location_id: uuid.UUID,
        location_name: str,
        reserved: dict[uuid.UUID, int],
    ) -> tuple[list[StockWithdrawal], Optional[dict]]:
        withdrawals = []
        for bom in bom_lines:
            need = whole_component_qty(bom.qty, line_qty)
            loc_stock = await self.location_stock_crud.get_by_sku_and_location(
                bom.component_sku_id,
                location_id,
            )
            available = (loc_stock.on_hand if loc_stock is not None else 0) - reserved.get(
                bom.component_sku_id, 0
            )
            if available < need:
                reason = await self._kit_block_reason(bom_lines, line_qty, reserved)
                return [], {
                    "sku_id": str(sku.id),
                    "sku_code": sku.our_ref,
                    "sku_name": sku.name,
                    "qty": line_qty,
                    "location_id": str(location_id),
                    "location_name": location_name,
                    "reason": reason,
                    "message": kit_pick_message(sku.name, sku.our_ref, location_name, reason),
                }
            component = await self.sku_crud.get_by_id(bom.component_sku_id)
            if component is None:
                raise NotFoundError("SKU not found")
            withdrawals.append(StockWithdrawal(component.id, location_id, need, component.our_ref))

        for item in withdrawals:
            reserved[item.sku_id] = reserved.get(item.sku_id, 0) + item.qty
        return withdrawals, None

    async def _pick_withdrawals(self, pick: Pick) -> list[StockWithdrawal]:
        if pick.status != PickStatus.STAGED:
            transfers = await TransferCRUD(self.db).list_by_pick_id(pick.id)
            if pick.status == PickStatus.PICKING or any(
                transfer.status != TransferStatus.CANCELLED for transfer in transfers
            ):
                raise ConflictError(
                    f"Receive the staging transfers for pick {pick.number} before selling it"
                )
        staging_id = pick.staging_location_id
        if pick.status == PickStatus.STAGED and staging_id is None:
            raise ConflictError(f"Pick {pick.number} has no staging location")

        withdrawals = []
        for line in pick.lines:
            if sum(item.qty for item in line.allocations) != line.qty_needed:
                raise ConflictError(f"Pick {pick.number} requires a full allocation")
            if pick.status == PickStatus.STAGED:
                assert staging_id is not None
                withdrawals.append(
                    StockWithdrawal(line.sku_id, staging_id, line.qty_needed, line.sku.our_ref)
                )
            else:
                withdrawals.extend(
                    StockWithdrawal(line.sku_id, item.location_id, item.qty, line.sku.our_ref)
                    for item in line.allocations
                )
        if not withdrawals:
            raise ConflictError(f"Pick {pick.number} has no allocations")

        source_locations = {item.location_id for item in withdrawals}
        if len(source_locations) > 1:
            raise ConflictError(f"Stage split pick {pick.number} at one location before selling it")

        stocktakes = StocktakeService(self.db)
        locations = LocationCRUD(self.db)
        for location_id in sorted(source_locations):
            await stocktakes.assert_location_unlocked(location_id)
            location = await locations.get_by_id(location_id)
            if location is None or location.is_archived:
                raise ConflictError(f"Pick {pick.number} uses an archived location")
        return withdrawals

    async def _get_walk_in_customer(self) -> Customer:
        walk_in = (
            await self.db.execute(
                select(Customer).where(Customer.name == WALK_IN_CUSTOMER_NAME).limit(1)
            )
        ).scalar_one_or_none()
        if walk_in is None:
            raise NotFoundError("Walk-in customer not seeded")
        return walk_in
