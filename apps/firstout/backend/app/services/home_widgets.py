"""What each Home widget draws. Every figure reuses the definition of the page it summarises."""

from __future__ import annotations

import math
import uuid
from collections import defaultdict
from dataclasses import dataclass, field
from datetime import date, datetime, timedelta, timezone
from decimal import Decimal
from typing import Optional

from f0rge_db.organisation import current_tenant_id
from sqlalchemy import and_, exists, func, null, select
from sqlalchemy.ext.asyncio import AsyncSession
from sqlalchemy.orm import aliased

from app.crud.sku import SKU_PHOTO_KEY_COLUMNS
from app.crud.sku_stock_figures import ARRIVING_STATUSES, on_order_by_sku_id
from app.crud.stock_reservation import SELLABLE_LOCATION_TYPES, StockReservationCRUD
from app.models.bill import Bill, BillApprovalStatus
from app.models.customer import Customer
from app.models.delivery import Delivery, DeliveryStatus
from app.models.inventory import LocationStock
from app.models.layby import Layby, LaybyLine, LaybyStatus
from app.models.location import Location
from app.models.payment import Payment, PaymentDirection
from app.models.purchase_order import PoLine, PurchaseOrder
from app.models.sales_order import SalesOrder, SalesOrderLine, SalesOrderStatus
from app.models.sku import Sku
from app.models.sku_bom_line import SkuBomLine
from app.models.storefront_stock_request_report import StorefrontStockRequestReport
from app.models.supplier import Supplier
from app.models.tax_invoice import InvoiceLine, TaxInvoice
from app.permissions import STOCK_COST_VIEW
from app.schemas.home_widgets import (
    HomeArrivingOrder,
    HomeArrivingResponse,
    HomeArrivingWeek,
    HomeBestSeller,
    HomeBestSellersResponse,
    HomeBillsResponse,
    HomeBillsWeek,
    HomeBillToPay,
    HomeCashResponse,
    HomeCashWeek,
    HomeNeedsOrderingDocument,
    HomeNeedsOrderingItem,
    HomeNeedsOrderingResponse,
    HomeOrderInProgress,
    HomeOrdersInProgressResponse,
    HomeOrderStage,
    HomeOwedBucket,
    HomeOwedCustomer,
    HomeOwedResponse,
    HomeRunningLowItem,
    HomeRunningLowResponse,
    HomeRunningLowRule,
    HomeStockAgeCategory,
    HomeStockAgeResponse,
)
from app.services.archive_documents import bill_display_number
from app.services.bills import bill_status
from app.services.home_performance import HomePerformanceService, sales_documents
from app.services.payment_terms import effective_due_date
from app.services.permissions import PermissionService
from app.services.reports import line_stock_value
from app.services.sale_line_pricing import line_amounts
from app.services.settlement import cents
from app.services.skus import photo_version
from app.shop_dates import shop_date, shop_today

WEEKS = 8
CASH_WEEKS = 12
BEST_SELLERS = 10
# Stands in for a product without a lead time; the item says so.
DEFAULT_LEAD_TIME_DAYS = 30
# Upper bounds of the first three stock-age bands, in days since the stock last arrived.
STOCK_AGE_BANDS = (60, 120, 180)
# The Bills page's statuses that still owe money: approved and not paid, or awaiting approval.
BILL_OWING = {"unpaid", "partially_paid", "overdue", "awaiting_approval"}
_ZERO = Decimal("0.00")


def _monday(day: date) -> date:
    return day - timedelta(days=day.weekday())


def split_cents(total: Decimal, weights: list[Decimal]) -> list[Decimal]:
    """Split an amount over weights to the cent; the parts always sum to the amount."""
    if not weights:
        return []
    whole = sum(weights, _ZERO)
    if whole <= 0:
        weights, whole = [Decimal(1)] * len(weights), Decimal(len(weights))
    total_cents = int(cents(total) * 100)
    raw = [total_cents * w / whole for w in weights]
    parts = [math.floor(r) for r in raw]
    by_remainder = sorted(range(len(raw)), key=lambda i: raw[i] - parts[i], reverse=True)
    for i in by_remainder[: total_cents - sum(parts)]:
        parts[i] += 1
    return [Decimal(p).scaleb(-2) for p in parts]


@dataclass
class _Demand:
    """One product's unmet demand from open documents and the shop."""

    documents: dict[uuid.UUID, HomeNeedsOrderingDocument] = field(default_factory=dict)
    deposits: Decimal = _ZERO
    shoppers: int = 0
    shopper_qty: Decimal = _ZERO
    shopper_days: int = 0

    @property
    def sold(self) -> Decimal:
        return sum((d.qty for d in self.documents.values()), _ZERO)


class HomeWidgetsService:
    def __init__(self, db: AsyncSession) -> None:
        self.db = db

    async def on_hand(self, sku_ids: list[uuid.UUID]) -> dict[uuid.UUID, Decimal]:
        """Positive shelf balances at active showrooms and warehouses, less live till and
        held-sale reservations: units another customer has been promised are not counted again.
        Held stock is already off the shelf. A negative balance at one branch never cancels
        stock at another, as on Home's low-stock list."""
        if not sku_ids:
            return {}
        rows = await self.db.execute(
            select(LocationStock.sku_id, func.sum(func.greatest(LocationStock.on_hand, 0)))
            .join(Location, Location.id == LocationStock.location_id)
            .where(
                LocationStock.team_id == current_tenant_id(),
                LocationStock.sku_id.in_(sku_ids),
                Location.is_archived.is_(False),
                Location.type.in_(SELLABLE_LOCATION_TYPES),
            )
            .group_by(LocationStock.sku_id)
        )
        shelf = dict(rows.tuples().all())
        reserved = await StockReservationCRUD(self.db).reserved_by_others(
            datetime.now(timezone.utc), None, sku_ids
        )
        return {s: max(_ZERO, Decimal(shelf.get(s, 0)) - reserved.get(s, 0)) for s in sku_ids}

    async def needs_ordering(self) -> HomeNeedsOrderingResponse:
        """Sold = unheld lines of open and awaiting-stock sales orders, plus open and ready
        laybys that hold no stock (a ready layby is paid up but still collects from the shelf).
        A kit is never ordered: its components are, so kit lines count as their components."""
        team = current_tenant_id()
        today = shop_today()
        lines = await self._open_document_lines(team)
        report = (
            await self.db.execute(
                select(
                    StorefrontStockRequestReport.received_at, StorefrontStockRequestReport.items
                ).where(StorefrontStockRequestReport.team_id == team)
            )
        ).one_or_none()
        wanted = {}
        for item in report.items if report is not None else []:
            try:
                wanted[uuid.UUID(item["sku_id"])] = item
            except (KeyError, TypeError, ValueError):
                continue
        bom = await self._bom({line[1] for line in lines} | set(wanted))

        def parts(sku: uuid.UUID) -> list[tuple[uuid.UUID, Decimal]]:
            return bom.get(sku) or [(sku, Decimal(1))]

        demand: dict[uuid.UUID, _Demand] = defaultdict(_Demand)
        by_document: dict[uuid.UUID, list] = defaultdict(list)
        for row in lines:
            by_document[row[0].id].append(row)
        for rows in by_document.values():
            doc = rows[0][0]
            shares = split_cents(doc.amount_paid, [value for *_, value in rows])
            for (_, sku, unheld, _), share in zip(rows, shares):
                if unheld <= 0:
                    continue
                components = parts(sku)
                component_shares = split_cents(share, [qty for _, qty in components])
                for (component, per_kit), component_share in zip(components, component_shares):
                    entry = demand[component]
                    entry.deposits += component_share
                    # The same product on two lines of one document is one entry.
                    found = entry.documents.setdefault(doc.id, doc.model_copy())
                    found.qty += unheld * per_kit
        for sku, item in wanted.items():
            waiting = int(item.get("waiting") or 0)
            if waiting < 1:
                continue
            days = (today - shop_date(datetime.fromisoformat(item["oldest_at"]))).days
            for component, per_kit in parts(sku):
                entry = demand[component]
                entry.shoppers += waiting
                entry.shopper_qty = max(entry.shopper_qty, per_kit)
                entry.shopper_days = max(entry.shopper_days, days)

        if not demand:
            return HomeNeedsOrderingResponse(
                items=[], shoppers_as_of=report.received_at if report else None
            )
        ids = list(demand)
        on_hand = await self.on_hand(ids)
        on_order = await on_order_by_sku_id(self.db, ids)
        items = []
        for sku in await self._products(team, ids, exclude_kits=False):
            entry = demand[sku.id]
            sold = entry.sold
            cover = on_hand[sku.id] + on_order.get(sku.id, _ZERO)
            # Orders say how many. Shoppers ask for one (one kit's worth of a component) to be
            # free once every order is served; the units short already bring that one in.
            free = max(_ZERO, cover - sold)
            to_order = max(_ZERO, sold - cover, entry.shopper_qty - free)
            if to_order <= 0:
                continue
            documents = sorted(entry.documents.values(), key=lambda d: (-d.days_waiting, d.number))
            items.append(
                HomeNeedsOrderingItem(
                    sku_id=sku.id,
                    our_ref=sku.our_ref,
                    name=sku.name,
                    photo_version=photo_version(sku),
                    supplier_name=sku.supplier_name,
                    on_hand=on_hand[sku.id],
                    on_order=on_order.get(sku.id, _ZERO),
                    sold_qty=sold,
                    covered_qty=min(sold, cover),
                    to_order_qty=to_order,
                    deposits_zar=entry.deposits,
                    shoppers_waiting=entry.shoppers,
                    oldest_wait_days=max(
                        [entry.shopper_days if entry.shoppers else 0]
                        + [d.days_waiting for d in documents]
                    ),
                    documents=documents,
                )
            )
        items.sort(key=lambda i: (-i.to_order_qty, -i.deposits_zar, i.name))
        return HomeNeedsOrderingResponse(
            items=items, shoppers_as_of=report.received_at if report else None
        )

    async def _open_document_lines(self, team: uuid.UUID) -> list[tuple]:
        """(document, sku, unheld qty, line value) for every line of each open document with
        anything not held, so the document's payments split over all of its lines."""
        today = shop_today()
        found = []
        unheld = aliased(SalesOrderLine)
        orders = (
            select(
                SalesOrder.id,
                SalesOrder.so_number,
                SalesOrder.amount_paid,
                SalesOrder.total_inc_vat,
                SalesOrder.created_at,
                SalesOrder.vat_rate,
                Customer.name,
                SalesOrderLine.sku_id,
                SalesOrderLine.qty - SalesOrderLine.held_qty,
                SalesOrderLine.unit_ex_vat,
                SalesOrderLine.qty,
                SalesOrderLine.discount_percent,
            )
            .join(SalesOrderLine, SalesOrderLine.sales_order_id == SalesOrder.id)
            .join(Customer, Customer.id == SalesOrder.customer_id)
            .where(
                SalesOrder.team_id == team,
                SalesOrderLine.team_id == team,
                SalesOrder.is_archive.is_(False),
                SalesOrder.status.in_((SalesOrderStatus.OPEN, SalesOrderStatus.AWAITING_STOCK)),
                select(unheld.id)
                .where(unheld.sales_order_id == SalesOrder.id, unheld.qty > unheld.held_qty)
                .exists(),
            )
            .order_by(SalesOrder.id, SalesOrderLine.created_at, SalesOrderLine.id)
        )
        laybys = (
            select(
                Layby.id,
                Layby.layby_number,
                Layby.amount_paid,
                Layby.total_inc_vat,
                Layby.created_at,
                Layby.vat_rate,
                Customer.name,
                LaybyLine.sku_id,
                LaybyLine.qty,
                LaybyLine.unit_ex_vat,
                LaybyLine.qty,
                null(),
            )
            .join(LaybyLine, LaybyLine.layby_id == Layby.id)
            .join(Customer, Customer.id == Layby.customer_id)
            .where(
                Layby.team_id == team,
                LaybyLine.team_id == team,
                Layby.hold_stock.is_(False),
                Layby.status.in_((LaybyStatus.OPEN, LaybyStatus.READY)),
            )
            .order_by(Layby.id, LaybyLine.created_at, LaybyLine.id)
        )
        for kind, statement in (("sales_order", orders), ("layby", laybys)):
            for row in await self.db.execute(statement):
                (id_, number, paid, total, created, rate, customer, sku, unheld) = row[:9]
                unit, qty, discount = row[9:]
                document = HomeNeedsOrderingDocument(
                    id=id_,
                    kind=kind,
                    number=number,
                    customer_name=customer,
                    qty=0,
                    amount_paid=paid,
                    total_inc_vat=total,
                    days_waiting=(today - shop_date(created)).days,
                )
                value = line_amounts(unit, qty, discount, rate)[2]
                found.append((document, sku, Decimal(unheld), value))
        return found

    async def _bom(
        self, sku_ids: set[uuid.UUID]
    ) -> dict[uuid.UUID, list[tuple[uuid.UUID, Decimal]]]:
        if not sku_ids:
            return {}
        rows = await self.db.execute(
            select(SkuBomLine.parent_sku_id, SkuBomLine.component_sku_id, SkuBomLine.qty).where(
                SkuBomLine.team_id == current_tenant_id(),
                SkuBomLine.parent_sku_id.in_(sku_ids),
            )
        )
        found: dict[uuid.UUID, list[tuple[uuid.UUID, Decimal]]] = defaultdict(list)
        for parent, component, qty in rows:
            found[parent].append((component, qty))
        return found

    async def _products(self, team: uuid.UUID, ids: list[uuid.UUID], *, exclude_kits: bool):
        """This business's live products among ``ids``, with their supplier's name."""
        query = (
            select(
                Sku.id,
                Sku.our_ref,
                Sku.name,
                Sku.lead_time_days,
                *SKU_PHOTO_KEY_COLUMNS,
                Supplier.name.label("supplier_name"),
            )
            .outerjoin(
                Supplier, and_(Supplier.id == Sku.preferred_supplier_id, Supplier.team_id == team)
            )
            .where(Sku.team_id == team, Sku.id.in_(ids), Sku.is_archived.is_(False))
        )
        if exclude_kits:
            query = query.where(
                ~exists().where(SkuBomLine.parent_sku_id == Sku.id, SkuBomLine.team_id == team)
            )
        return (await self.db.execute(query)).all()

    async def running_low(self, rule: HomeRunningLowRule) -> HomeRunningLowResponse:
        """Invoiced quantities as on the Sales by SKU report (credit notes carry no SKU lines),
        over the last ``days`` shop days including today. Kits are left out: their components
        are what runs low and what is bought."""
        team = current_tenant_id()
        today = shop_today()
        sold_qty = func.sum(InvoiceLine.qty)
        query = (
            select(InvoiceLine.sku_id, sold_qty)
            .join(TaxInvoice, TaxInvoice.id == InvoiceLine.invoice_id)
            .join(Sku, Sku.id == InvoiceLine.sku_id)
            .where(
                TaxInvoice.team_id == team,
                InvoiceLine.sku_id.is_not(None),
                TaxInvoice.issue_date > today - timedelta(days=rule.days),
                TaxInvoice.issue_date <= today,
            )
            .group_by(InvoiceLine.sku_id)
            .having(sold_qty > 0)
        )
        if not rule.include_do_not_reorder:
            query = query.where(Sku.do_not_reorder.is_(False))
        sold = dict((await self.db.execute(query)).tuples().all())
        ids = list(sold)
        on_hand = await self.on_hand(ids)
        low = [s for s in ids if on_hand[s] <= rule.max_on_hand]
        on_order = await on_order_by_sku_id(self.db, low)
        items = []
        for sku in await self._products(team, low, exclude_kits=True):
            qty = Decimal(sold[sku.id])
            items.append(
                HomeRunningLowItem(
                    sku_id=sku.id,
                    our_ref=sku.our_ref,
                    name=sku.name,
                    photo_version=photo_version(sku),
                    supplier_name=sku.supplier_name,
                    on_hand=on_hand[sku.id],
                    on_order=on_order.get(sku.id, _ZERO),
                    sold_qty=qty,
                    days_left=math.floor(on_hand[sku.id] * rule.days / qty),
                    lead_time_days=sku.lead_time_days or DEFAULT_LEAD_TIME_DAYS,
                    lead_time_is_default=not sku.lead_time_days,
                )
            )
        items.sort(key=lambda i: (i.days_left, -i.sold_qty, i.name))
        return HomeRunningLowResponse(items=items)

    async def best_sellers(
        self, days: int, location_id: Optional[uuid.UUID]
    ) -> HomeBestSellersResponse:
        """The documents and branch rule of Home performance: issued invoices net of VAT."""
        team = current_tenant_id()
        if location_id is not None:
            await HomePerformanceService(self.db).locations(team, location_id)
        today = shop_today()
        start = today - timedelta(days=days)
        documents = sales_documents(team, start - timedelta(days=days), today)
        current = documents.c.day >= start
        totals = (
            select(
                InvoiceLine.sku_id,
                func.sum(InvoiceLine.qty).filter(current).label("qty"),
                func.sum(InvoiceLine.ex_vat).filter(current).label("net"),
                func.sum(InvoiceLine.ex_vat).filter(~current).label("previous"),
            )
            .join(documents, documents.c.invoice_id == InvoiceLine.invoice_id)
            .where(documents.c.is_invoice, InvoiceLine.team_id == team)
            .where(InvoiceLine.sku_id.is_not(None))
            .group_by(InvoiceLine.sku_id)
        )
        if location_id is not None:
            totals = totals.where(documents.c.location_id == location_id)
        top = totals.subquery()
        rows = await self.db.execute(
            select(
                Sku.id,
                Sku.our_ref,
                Sku.name,
                *SKU_PHOTO_KEY_COLUMNS,
                top.c.qty,
                top.c.net,
                top.c.previous,
            )
            .join(top, top.c.sku_id == Sku.id)
            .where(Sku.team_id == team, top.c.net > 0)
            .order_by(top.c.net.desc(), Sku.name, Sku.id)
            .limit(BEST_SELLERS)
        )
        return HomeBestSellersResponse(
            items=[
                HomeBestSeller(
                    sku_id=r.id,
                    our_ref=r.our_ref,
                    name=r.name,
                    photo_version=photo_version(r),
                    qty=r.qty,
                    net_zar=r.net,
                    previous_net_zar=cents(r.previous or _ZERO),
                )
                for r in rows
            ]
        )

    async def orders_in_progress(self) -> HomeOrdersInProgressResponse:
        """Open sales orders at their furthest stage: a loaded delivery is on the way, a packed
        one packed, else waiting for stock or ready. Delivered orders only wait for an invoice."""
        team = current_tenant_id()
        today = shop_today()
        stages = {
            key: HomeOrderStage(stage=key, count=0, value_zar=_ZERO, oldest_days=None)
            for key in ("awaiting_stock", "ready", "packed", "on_the_way")
        }
        items = []
        rows = await self.db.execute(
            select(
                SalesOrder.id,
                SalesOrder.so_number,
                Customer.name,
                SalesOrder.total_inc_vat,
                SalesOrder.created_at,
                SalesOrder.status,
                SalesOrder.awaiting_stock,
                Delivery.status.label("delivery"),
            )
            .join(Customer, Customer.id == SalesOrder.customer_id)
            # At most one delivery per order is not cancelled (a unique partial index).
            .outerjoin(
                Delivery,
                and_(
                    Delivery.sales_order_id == SalesOrder.id,
                    Delivery.team_id == team,
                    Delivery.status != DeliveryStatus.CANCELLED,
                ),
            )
            .where(
                SalesOrder.team_id == team,
                SalesOrder.is_archive.is_(False),
                SalesOrder.status.in_((SalesOrderStatus.OPEN, SalesOrderStatus.AWAITING_STOCK)),
            )
        )
        for r in rows:
            if r.delivery == DeliveryStatus.DELIVERED:
                continue
            if r.delivery == DeliveryStatus.LOADED:
                key = "on_the_way"
            elif r.delivery == DeliveryStatus.PACKED:
                key = "packed"
            elif r.awaiting_stock or r.status == SalesOrderStatus.AWAITING_STOCK:
                key = "awaiting_stock"
            else:
                key = "ready"
            age = (today - shop_date(r.created_at)).days
            stage = stages[key]
            stage.count += 1
            stage.value_zar += r.total_inc_vat
            stage.oldest_days = max(stage.oldest_days or 0, age)
            items.append(
                HomeOrderInProgress(
                    id=r.id,
                    number=r.so_number,
                    customer_name=r.name,
                    stage=key,
                    value_zar=r.total_inc_vat,
                    days=age,
                )
            )
        items.sort(key=lambda o: (-o.days, o.number))
        return HomeOrdersInProgressResponse(stages=list(stages.values()), items=items)

    async def arriving(self) -> HomeArrivingResponse:
        """Firstout keeps no arrival date: a line is expected its product's lead time after the
        order date. Without a lead time it is unknown."""
        team = current_tenant_id()
        today = shop_today()
        this_week = _monday(today)
        weeks = [_ZERO] * WEEKS
        late = later = unknown = _ZERO
        orders: dict[uuid.UUID, dict] = {}
        rows = await self.db.execute(
            select(
                PurchaseOrder.id,
                PurchaseOrder.po_number,
                PurchaseOrder.status,
                Supplier.name,
                func.coalesce(PurchaseOrder.ordered_at, PurchaseOrder.created_at).label("ordered"),
                Sku.lead_time_days,
                PoLine.qty,
            )
            .join(PoLine, PoLine.po_id == PurchaseOrder.id)
            .join(Supplier, Supplier.id == PurchaseOrder.supplier_id)
            .outerjoin(Sku, and_(Sku.id == PoLine.sku_id, Sku.team_id == team))
            .where(
                PurchaseOrder.team_id == team,
                PoLine.team_id == team,
                PurchaseOrder.is_archive.is_(False),
                PurchaseOrder.status.in_(ARRIVING_STATUSES),
            )
        )
        for r in rows:
            units = Decimal(r.qty)
            expected = (
                None
                if r.lead_time_days is None
                else shop_date(r.ordered) + timedelta(days=r.lead_time_days)
            )
            if expected is None:
                unknown += units
            elif expected < today:
                late += units
            elif (expected - this_week).days // 7 < WEEKS:
                weeks[(expected - this_week).days // 7] += units
            else:
                later += units
            order = orders.setdefault(
                r.id,
                {
                    "id": r.id,
                    "po_number": r.po_number,
                    "supplier_name": r.name,
                    "status": r.status.value,
                    "units": _ZERO,
                    "expected_on": None,
                },
            )
            order["units"] += units
            if expected is not None and (
                order["expected_on"] is None or expected > order["expected_on"]
            ):
                order["expected_on"] = expected
        items = sorted(
            (
                HomeArrivingOrder(
                    **order,
                    late_days=max(0, (today - order["expected_on"]).days)
                    if order["expected_on"]
                    else 0,
                )
                for order in orders.values()
            ),
            key=lambda o: (o.expected_on is None, o.expected_on or today, o.po_number),
        )
        return HomeArrivingResponse(
            late_units=late,
            weeks=[
                HomeArrivingWeek(week_start=this_week + timedelta(weeks=i), units=units)
                for i, units in enumerate(weeks)
            ],
            later_units=later,
            unknown_units=unknown,
            items=items,
        )

    async def stock_age(self, user_id: uuid.UUID) -> HomeStockAgeResponse:
        """The Stock valuation report's rows (every positive balance, valued per row), aged by
        the product's last purchase-order receipt, else the day it was created."""
        team = current_tenant_id()
        today = shop_today()
        can_cost = await PermissionService(self.db).has_permission(user_id, STOCK_COST_VIEW)
        last_receipt = (
            select(PoLine.sku_id, func.max(PurchaseOrder.received_at).label("received"))
            .join(PurchaseOrder, PurchaseOrder.id == PoLine.po_id)
            .where(PoLine.team_id == team, PurchaseOrder.received_at.is_not(None))
            .group_by(PoLine.sku_id)
            .subquery()
        )
        rows = await self.db.execute(
            select(
                func.coalesce(Sku.category, "Uncategorised").label("category"),
                func.coalesce(last_receipt.c.received, Sku.created_at).label("since"),
                LocationStock.on_hand,
                LocationStock.unit_cost_zar,
            )
            .join(Sku, Sku.id == LocationStock.sku_id)
            .outerjoin(last_receipt, last_receipt.c.sku_id == Sku.id)
            .where(LocationStock.team_id == team, Sku.team_id == team, LocationStock.on_hand > 0)
        )
        units: dict[str, list[Decimal]] = defaultdict(lambda: [_ZERO] * 4)
        costs: dict[str, list[Decimal]] = defaultdict(lambda: [_ZERO] * 4)
        for r in rows:
            age = (today - shop_date(r.since)).days
            band = sum(age > limit for limit in STOCK_AGE_BANDS)
            units[r.category][band] += Decimal(r.on_hand)
            costs[r.category][band] += line_stock_value(r.on_hand, r.unit_cost_zar)
        # Without the cost permission the order must not hint at cost either.
        weight = costs if can_cost else units
        return HomeStockAgeResponse(
            items=[
                HomeStockAgeCategory(
                    category=name,
                    units=units[name],
                    cost_zar=costs[name] if can_cost else None,
                )
                for name in sorted(units, key=lambda n: (-sum(weight[n]), n))
            ]
        )

    async def owed(self) -> HomeOwedResponse:
        """The Invoices page's owing (rounded Balance above zero) and overdue (past a due
        date) rules; an invoice without a due date is not overdue there either."""
        team = current_tenant_id()
        today = shop_today()
        balance = func.round(TaxInvoice.balance, 2)
        buckets = {
            key: HomeOwedBucket(key=key, zar=_ZERO, count=0)
            for key in ("not_due", "1_30", "31_60", "61_plus")
        }
        customers: dict[uuid.UUID, HomeOwedCustomer] = {}
        rows = await self.db.execute(
            select(
                TaxInvoice.customer_id, Customer.name, balance.label("balance"), TaxInvoice.due_date
            )
            .join(Customer, Customer.id == TaxInvoice.customer_id)
            .where(TaxInvoice.team_id == team, TaxInvoice.is_archive.is_(False), balance > 0)
        )
        for r in rows:
            late = (today - r.due_date).days if r.due_date is not None else 0
            key = (
                "not_due"
                if late <= 0
                else "1_30"
                if late <= 30
                else "31_60"
                if late <= 60
                else "61_plus"
            )
            buckets[key].zar += r.balance
            buckets[key].count += 1
            customer = customers.setdefault(
                r.customer_id,
                HomeOwedCustomer(
                    id=r.customer_id,
                    customer_name=r.name,
                    owed_zar=_ZERO,
                    overdue_zar=_ZERO,
                    oldest_days=0,
                ),
            )
            customer.owed_zar += r.balance
            if late > 0:
                customer.overdue_zar += r.balance
                customer.oldest_days = max(customer.oldest_days, late)
        return HomeOwedResponse(
            buckets=list(buckets.values()),
            items=sorted(customers.values(), key=lambda c: (-c.owed_zar, c.customer_name)),
        )

    async def bills(self) -> HomeBillsResponse:
        """The Bills page's owing bills and statuses. A bill without a due date is never
        overdue there; it is placed by the usual terms, and in this week at the latest."""
        team = current_tenant_id()
        today = shop_today()
        this_week = _monday(today)
        weeks = [
            HomeBillsWeek(week_start=this_week + timedelta(weeks=i), zar=_ZERO, count=0)
            for i in range(WEEKS)
        ]
        overdue = later = _ZERO
        overdue_count = 0
        items = []
        rows = await self.db.execute(
            select(Bill, Supplier.name)
            .join(Supplier, Supplier.id == Bill.supplier_id)
            .where(
                Bill.team_id == team,
                Bill.is_archive.is_(False),
                Bill.archived_at.is_(None),
                Bill.voided_at.is_(None),
                Bill.approval_status != BillApprovalStatus.DRAFT,
            )
        )
        for bill, supplier in rows.tuples():
            status = bill_status(bill, today)
            if status not in BILL_OWING:
                continue
            balance = bill.amount_zar - bill.amount_paid_zar
            due = effective_due_date(bill.issue_date, bill.due_date)
            if status == "overdue":
                overdue += balance
                overdue_count += 1
            else:
                week = max(0, (due - this_week).days // 7)
                if week < WEEKS:
                    weeks[week].zar += balance
                    weeks[week].count += 1
                else:
                    later += balance
            items.append(
                HomeBillToPay(
                    id=bill.id,
                    bill_number=bill_display_number(bill),
                    supplier_name=supplier,
                    due_date=due,
                    balance_zar=balance,
                    overdue_days=(today - due).days if status == "overdue" else 0,
                )
            )
        items.sort(key=lambda b: (b.due_date, b.bill_number))
        return HomeBillsResponse(
            overdue_zar=overdue,
            overdue_count=overdue_count,
            weeks=weeks,
            later_zar=later,
            items=items,
        )

    async def cash(self) -> HomeCashResponse:
        """Live payments in and out by the day paid, as on the Payments page."""
        team = current_tenant_id()
        today = shop_today()
        first = _monday(today) - timedelta(weeks=CASH_WEEKS - 1)
        weeks = [
            HomeCashWeek(week_start=first + timedelta(weeks=i), in_zar=_ZERO, out_zar=_ZERO)
            for i in range(CASH_WEEKS)
        ]
        rows = await self.db.execute(
            select(Payment.paid_on, Payment.direction, func.sum(Payment.amount_zar))
            .where(
                Payment.team_id == team,
                Payment.voided_at.is_(None),
                Payment.paid_on >= first,
                Payment.paid_on <= today,
            )
            .group_by(Payment.paid_on, Payment.direction)
        )
        for paid_on, direction, amount in rows:
            row = weeks[(paid_on - first).days // 7]
            if direction == PaymentDirection.IN:
                row.in_zar += amount
            else:
                row.out_zar += amount
        return HomeCashResponse(weeks=weeks)
