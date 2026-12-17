"""Read-only Firstout sales performance over two consecutive shop-calendar periods."""

from __future__ import annotations

import uuid
from collections import defaultdict
from dataclasses import dataclass
from datetime import date, timedelta
from decimal import Decimal
from typing import Optional

from f0rge_core.exceptions import NotFoundError
from f0rge_db.organisation import current_tenant_id
from sqlalchemy import and_, case, exists, func, literal, select, union_all
from sqlalchemy.ext.asyncio import AsyncSession
from sqlalchemy.sql.selectable import CTE

from app.crud.sku import SKU_PHOTO_KEY_COLUMNS
from app.models.account import Account
from app.models.credit_note import CreditNote
from app.models.inventory import LocationStock
from app.models.journal import JournalDocumentType, JournalEntry, JournalLine, JournalStatus
from app.models.layby import Layby
from app.models.location import Location
from app.models.pick import Pick, PickSourceType, PickStatus
from app.models.sales_order import SalesOrder
from app.models.sku import Sku
from app.models.tax_invoice import InvoiceLine, TaxInvoice
from app.permissions import STOCK_COST_VIEW
from app.schemas.home import (
    HomeLowStockItem,
    HomeLowStockResponse,
    HomePerformanceCategory,
    HomePerformanceCategoryLocation,
    HomePerformanceDay,
    HomePerformanceLocation,
    HomePerformanceMetrics,
    HomePerformancePeriod,
    HomePerformanceResponse,
)
from app.services.chart_of_accounts import CODE_INVENTORY
from app.services.home import LOW_STOCK_MAX, LOW_STOCK_MIN
from app.services.permissions import PermissionService
from app.services.settlement import cents
from app.services.skus import photo_version
from app.shop_dates import shop_today

# Home shows the first page; GET /home/low-stock serves the rest.
LOW_STOCK_PAGE_SIZE = 10


@dataclass
class _Sales:
    net: Decimal = Decimal(0)
    orders: int = 0
    cost: Optional[Decimal] = Decimal(0)

    def add(self, net: Decimal, orders: int, cost: Optional[Decimal]) -> None:
        self.net += net
        self.orders += orders
        self.cost = self.cost + cost if self.cost is not None and cost is not None else None

    def metrics(self) -> HomePerformanceMetrics:
        return HomePerformanceMetrics(
            net_sales_zar=cents(self.net),
            orders=self.orders,
            average_order_zar=cents(self.net / self.orders) if self.orders else None,
            gross_margin_percent=(
                cents(100 * (self.net - self.cost) / self.net)
                if self.cost is not None and self.net > 0
                else None
            ),
        )


def _period(start: date, days: int, sales: dict[date, _Sales]) -> HomePerformancePeriod:
    total = _Sales()
    daily = []
    for offset in range(days):
        day = start + timedelta(days=offset)
        row = sales.get(day, _Sales())
        total.add(row.net, row.orders, row.cost)
        daily.append(HomePerformanceDay(date=day, **row.metrics().model_dump()))
    return HomePerformancePeriod(totals=total.metrics(), daily=daily)


class HomePerformanceService:
    def __init__(self, db: AsyncSession) -> None:
        self.db = db

    async def performance(
        self, user_id: uuid.UUID, days: int, location_id: Optional[uuid.UUID]
    ) -> HomePerformanceResponse:
        team = current_tenant_id()
        today = shop_today()
        start = today - timedelta(days=days)
        previous = start - timedelta(days=days)
        locations = await self.locations(team, location_id)
        can_view_margin = await PermissionService(self.db).has_permission(user_id, STOCK_COST_VIEW)
        documents = sales_documents(team, previous, today)
        rows = await self.db.execute(_daily_sales(team, documents, can_view_margin))
        sales: dict[date, _Sales] = defaultdict(_Sales)
        by_location = {
            key: HomePerformanceLocation(
                location_id=key, name=name, net_sales_zar=0, previous_net_sales_zar=0, orders=0
            )
            for key, name in locations.items()
        }
        for row in rows:
            if row.location_id is None and None not in by_location:
                by_location[None] = HomePerformanceLocation(
                    location_id=None,
                    name="Unassigned",
                    net_sales_zar=0,
                    previous_net_sales_zar=0,
                    orders=0,
                )
            branch = by_location[row.location_id]
            if row.day < start:
                branch.previous_net_sales_zar += row.net
            else:
                branch.net_sales_zar += row.net
                branch.orders += row.orders
            if location_id is None or location_id == row.location_id:
                sales[row.day].add(row.net, row.orders, row.cost)

        categories = await self._categories(team, documents, start, location_id)
        count, low_stock = await self._low_stock(
            team, location_id, limit=LOW_STOCK_PAGE_SIZE, offset=0
        )
        return HomePerformanceResponse(
            current=_period(start, days, sales),
            previous=_period(previous, days, sales),
            locations=list(by_location.values()),
            categories=categories,
            low_stock_count=count,
            low_stock=low_stock,
            can_view_margin=can_view_margin,
        )

    async def low_stock(
        self, location_id: Optional[uuid.UUID], offset: int
    ) -> HomeLowStockResponse:
        team = current_tenant_id()
        if location_id is not None:
            await self.locations(team, location_id)
        count, rows = await self._low_stock(
            team, location_id, limit=LOW_STOCK_PAGE_SIZE, offset=offset
        )
        return HomeLowStockResponse(low_stock_count=count, low_stock=rows)

    async def locations(
        self, team: uuid.UUID, location_id: Optional[uuid.UUID]
    ) -> dict[uuid.UUID, str]:
        locations = dict(
            (
                await self.db.execute(
                    select(Location.id, Location.name)
                    .where(Location.team_id == team, Location.is_archived.is_(False))
                    .order_by(Location.name)
                )
            ).all()
        )
        if location_id is not None and location_id not in locations:
            raise NotFoundError("Location not found")
        return locations

    async def _categories(
        self, team: uuid.UUID, documents: CTE, start: date, location_id: Optional[uuid.UUID]
    ) -> list[HomePerformanceCategory]:
        # A credit note has no category. Show invoiced line amounts, never a made-up allocation.
        category = func.coalesce(Sku.category, "Uncategorised")
        query = (
            select(
                category.label("name"),
                documents.c.location_id,
                func.sum(InvoiceLine.ex_vat).label("sales"),
            )
            .select_from(documents)
            .join(InvoiceLine, InvoiceLine.invoice_id == documents.c.invoice_id)
            .outerjoin(Sku, and_(Sku.id == InvoiceLine.sku_id, Sku.team_id == team))
            .where(documents.c.is_invoice, documents.c.day >= start, InvoiceLine.team_id == team)
            .group_by(category, documents.c.location_id)
        )
        if location_id is not None:
            query = query.where(documents.c.location_id == location_id)

        # Rank across the whole selection. Merge the remaining categories per branch
        # in SQL, so at most six amounts per branch reach the application.
        amounts = query.cte("category_sales")
        total = func.sum(amounts.c.sales)
        top = (
            select(amounts.c.name, total.label("total"))
            .group_by(amounts.c.name)
            .order_by(total.desc(), amounts.c.name)
            .limit(5)
            .cte("top_categories")
        )
        breakdown = (
            select(top.c.name, amounts.c.location_id, func.sum(amounts.c.sales).label("sales"))
            .select_from(amounts)
            .outerjoin(top, top.c.name == amounts.c.name)
            .group_by(top.c.name, top.c.total, amounts.c.location_id)
            .order_by(top.c.total.desc().nulls_last(), top.c.name, amounts.c.location_id)
        )
        groups: dict[Optional[str], HomePerformanceCategory] = {}
        for row in await self.db.execute(breakdown):
            if row.name not in groups:
                groups[row.name] = HomePerformanceCategory(
                    name=row.name if row.name is not None else "Other categories",
                    sales_zar=0,
                    locations=[],
                )
            group = groups[row.name]
            group.sales_zar += row.sales
            group.locations.append(
                HomePerformanceCategoryLocation(location_id=row.location_id, sales_zar=row.sales)
            )
        return list(groups.values())

    async def _low_stock(
        self, team: uuid.UUID, location_id: Optional[uuid.UUID], *, limit: int, offset: int
    ) -> tuple[int, list[HomeLowStockItem]]:
        on_hand = func.sum(LocationStock.on_hand)
        # One row per SKU, as on /home. A split balance must not be assigned to one branch.
        sole_location = case((func.count() == 1, func.min(Location.name)))
        query = (
            select(
                Sku.id,
                Sku.name,
                Sku.our_ref,
                *SKU_PHOTO_KEY_COLUMNS,
                on_hand.label("qty"),
                sole_location.label("location_name"),
                func.count().over().label("total"),
            )
            .select_from(LocationStock)
            .join(Sku, Sku.id == LocationStock.sku_id)
            .join(Location, Location.id == LocationStock.location_id)
            .where(LocationStock.team_id == team, Sku.team_id == team, Location.team_id == team)
            .where(LocationStock.on_hand > 0)
            .group_by(Sku.id)
            .having(on_hand.between(LOW_STOCK_MIN, LOW_STOCK_MAX))
        )
        if location_id is not None:
            query = query.where(LocationStock.location_id == location_id)
        page = query.order_by(on_hand, Sku.our_ref, Sku.id).limit(limit).offset(offset)
        rows = (await self.db.execute(page)).all()
        if not rows:
            # Empty pages have no window count. Keep the true total if stock changed
            # while the user was paging through the list.
            if not offset:
                return 0, []
            keys = query.with_only_columns(Sku.id).subquery()
            return await self.db.scalar(select(func.count()).select_from(keys)), []
        return rows[0].total, [
            HomeLowStockItem(
                sku_id=r.id,
                our_ref=r.our_ref,
                name=r.name,
                photo_version=photo_version(r),
                on_hand=r.qty,
                location_name=r.location_name,
            )
            for r in rows
        ]


def sales_documents(team: uuid.UUID, start: date, end: date) -> CTE:
    """One event per issued invoice or credit, on its own date and net of VAT."""
    events = union_all(
        select(
            TaxInvoice.id.label("id"),
            TaxInvoice.id.label("invoice_id"),
            TaxInvoice.issue_date.label("day"),
            TaxInvoice.subtotal_ex_vat.label("net"),
            literal(True).label("is_invoice"),
        ).where(
            TaxInvoice.team_id == team,
            TaxInvoice.is_archive.is_(False),
            TaxInvoice.issue_date >= start,
            TaxInvoice.issue_date < end,
        ),
        select(
            CreditNote.id,
            CreditNote.invoice_id,
            CreditNote.issue_date,
            -CreditNote.subtotal_ex_vat,
            literal(False),
        )
        .join(TaxInvoice, TaxInvoice.id == CreditNote.invoice_id)
        .where(
            CreditNote.team_id == team,
            TaxInvoice.team_id == team,
            TaxInvoice.is_archive.is_(False),
            CreditNote.issue_date >= start,
            CreditNote.issue_date < end,
        ),
    ).cte("events")

    # Invoices don't store the selling branch. Only the originating order or layby
    # can tell us. A pick, delivery, or return location isn't the point of sale.
    origins = union_all(
        *(
            select(model.invoice_id, model.location_id).where(
                model.team_id == team, model.invoice_id.in_(select(events.c.invoice_id))
            )
            for model in (SalesOrder, Layby)
        )
    ).subquery()
    # Both FKs are non-unique. Collapse first to avoid multiplying an invoice, and
    # leave conflicting links unassigned rather than arbitrarily picking a branch.
    unique_origin = (
        select(origins.c.invoice_id, func.array_agg(origins.c.location_id)[1].label("location_id"))
        .where(origins.c.location_id.is_not(None))
        .group_by(origins.c.invoice_id)
        .having(func.count(origins.c.location_id.distinct()) == 1)
        .subquery()
    )
    return (
        select(events, Location.id.label("location_id"))
        .outerjoin(unique_origin, unique_origin.c.invoice_id == events.c.invoice_id)
        .outerjoin(
            Location,
            and_(
                Location.id == unique_origin.c.location_id,
                Location.team_id == team,
                Location.is_archived.is_(False),
            ),
        )
        .cte("documents")
    )


def _daily_sales(team: uuid.UUID, documents: CTE, can_view_margin: bool):
    query = select(
        documents.c.day,
        documents.c.location_id,
        func.sum(documents.c.net).label("net"),
        func.count().filter(documents.c.is_invoice).label("orders"),
    ).group_by(documents.c.day, documents.c.location_id)
    if not can_view_margin:
        return query.add_columns(literal(None).label("cost"))

    # Sum the booked cost of sales, including kit withdrawals, later till picks
    # and cost reversals on restock. Never reprice historical sales at today's cost.
    cost = (
        select(
            documents.c.id,
            documents.c.is_invoice,
            func.sum(JournalLine.credit_zar - JournalLine.debit_zar).label("amount"),
        )
        .select_from(documents)
        .join(
            JournalEntry,
            and_(
                JournalEntry.document_id == documents.c.id,
                JournalEntry.document_type
                == case(
                    (documents.c.is_invoice, JournalDocumentType.INVOICE.value),
                    else_=JournalDocumentType.CREDIT_NOTE.value,
                ),
            ),
        )
        .join(JournalLine, JournalLine.entry_id == JournalEntry.id)
        .join(Account, Account.id == JournalLine.account_id)
        .where(
            JournalEntry.team_id == team,
            JournalLine.team_id == team,
            Account.team_id == team,
            JournalEntry.status == JournalStatus.POSTED,
            Account.code == CODE_INVENTORY,
        )
        .group_by(documents.c.id, documents.c.is_invoice)
        .subquery()
    )
    # A missing cost posting, or a till invoice waiting for its remaining stock
    # to be picked, makes a margin incomplete for the whole affected day/period.
    pending_pick = exists().where(
        Pick.team_id == team,
        Pick.invoice_id == documents.c.invoice_id,
        Pick.source_type == PickSourceType.TILL,
        Pick.kit_sku_id.is_(None),
        Pick.status == PickStatus.DRAFT,
    )
    missing = documents.c.is_invoice & (cost.c.amount.is_(None) | pending_pick)
    known_cost = case(
        (func.count().filter(missing) == 0, func.coalesce(func.sum(cost.c.amount), 0)),
    )
    return query.outerjoin(
        cost, and_(cost.c.id == documents.c.id, cost.c.is_invoice == documents.c.is_invoice)
    ).add_columns(known_cost.label("cost"))
