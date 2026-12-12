from __future__ import annotations

from f0rge_core.exceptions import NotFoundError

import datetime
import uuid
from decimal import Decimal
from typing import Optional

from sqlalchemy import and_, func, select
from sqlalchemy.ext.asyncio import AsyncSession
from sqlalchemy.orm import selectinload

from app.crud.account import AccountCRUD
from app.crud.purchase_order import PurchaseOrderCRUD
from app.crud.team_settings import TeamSettingsCRUD
from app.models.account import Account, AccountType
from app.models.bill import Bill, BillApprovalStatus
from app.models.customer import Customer
from app.models.inventory import LocationStock
from app.models.journal import JournalEntry, JournalLine, JournalStatus
from app.models.location import Location
from app.models.sku import Sku
from app.models.supplier import Supplier
from app.models.tax_invoice import InvoiceLine, TaxInvoice
from app.models.team_settings import DEFAULT_LEGAL_NAME, DEFAULT_VAT_NUMBER
from app.schemas.bank_import import (
    AgedBucket,
    AgedLine,
    AgedReport,
    BalanceSheetLine,
    BalanceSheetReport,
    ProfitLossLine,
    ProfitLossReport,
    Vat201Draft,
)
from app.schemas.reports_books import (
    CashSummaryAccount,
    CashSummaryReport,
    JournalReport,
    JournalReportEntry,
    JournalReportLine,
    TrialBalanceLine,
    TrialBalanceReport,
)
from app.schemas.reports_criticality import (
    SkuCriticalityCategoryLine,
    SkuCriticalityLine,
    SkuCriticalityReport,
)
from app.schemas.reports_lead import SkuLeadTimesReport, SupplierLeadTimesReport
from app.schemas.reports_stock import (
    AgedStockBucket,
    AgedStockLine,
    AgedStockReport,
    SalesBySkuLine,
    SalesBySkuReport,
    SalesVatReport,
    StockValuationLine,
    StockValuationReport,
)
from app.services.abc import (
    AbcSkuInput,
    build_abc_report,
    check_report_date_range,
    resolve_report_date_range,
)
from app.services.journals import journals_visible_to
from app.services.lead_times import build_sku_lead_times, build_supplier_lead_times
from app.services.vat201_control import reconcile_vat, visible_worksheet
from app.services.vat201_fields import sars_fields
from app.services.vat201_late import open_return
from app.services.vat201_sales import worksheet_sales
from f0rge_db.organisation import tenant_id_ctx

AGED_STOCK_BUCKET_SPECS: tuple[tuple[str, str], ...] = (
    ("0-90", "0–90 days"),
    ("91-180", "91–180 days"),
    ("180+", "180+ days"),
)


def _aging_bucket(days: int) -> str:
    if days <= 0:
        return "current"
    if days <= 30:
        return "1-30"
    if days <= 60:
        return "31-60"
    if days <= 90:
        return "61-90"
    return "90+"


def _bucket_label(bucket: str) -> str:
    labels = {
        "current": "Current",
        "1-30": "1–30 days",
        "31-60": "31–60 days",
        "61-90": "61–90 days",
        "90+": "90+ days",
    }
    return labels.get(bucket, bucket)


def _line_stock_value(on_hand: Decimal, unit_cost_zar: Optional[Decimal]) -> Decimal:
    if unit_cost_zar is None or on_hand <= 0:
        return Decimal(0)
    return (Decimal(on_hand) * Decimal(unit_cost_zar)).quantize(Decimal("0.01"))


def _aged_stock_bucket(
    updated_at: datetime.datetime,
    cutoff_90: datetime.datetime,
    cutoff_180: datetime.datetime,
) -> str:
    if updated_at > cutoff_90:
        return "0-90"
    if updated_at > cutoff_180:
        return "91-180"
    return "180+"


class ReportsService:
    def __init__(self, db: AsyncSession) -> None:
        self.db = db
        self.account_crud = AccountCRUD(db)
        self.po_crud = PurchaseOrderCRUD(db)

    async def aged_ar(self, as_of: datetime.date) -> AgedReport:
        result = await self.db.execute(
            select(TaxInvoice, Customer.name)
            .join(Customer, TaxInvoice.customer_id == Customer.id)
            .where(TaxInvoice.is_archive.is_(False))
            # Customers in credit too (negative balance), so the total matches account 1200.
            .where(TaxInvoice.balance != 0)
            .order_by(TaxInvoice.issue_date)
        )
        lines: list[AgedLine] = []
        bucket_totals: dict[str, Decimal] = {
            "current": Decimal(0),
            "1-30": Decimal(0),
            "31-60": Decimal(0),
            "61-90": Decimal(0),
            "90+": Decimal(0),
        }

        for invoice, customer_name in result.all():
            balance = invoice.balance.quantize(Decimal("0.01"))
            if balance == 0:
                continue
            days = (as_of - invoice.issue_date).days
            bucket = _aging_bucket(days)
            bucket_totals[bucket] += balance
            lines.append(
                AgedLine(
                    document_id=invoice.id,
                    contact_id=invoice.customer_id,
                    document_number=invoice.invoice_number,
                    contact_name=customer_name,
                    issue_date=invoice.issue_date,
                    balance_zar=balance,
                    days_outstanding=days,
                    bucket=bucket,
                )
            )

        total = sum(bucket_totals.values(), Decimal(0))
        buckets = [
            AgedBucket(label=_bucket_label(key), amount_zar=bucket_totals[key])
            for key in ("current", "1-30", "31-60", "61-90", "90+")
        ]
        return AgedReport(as_of=as_of, total_zar=total, buckets=buckets, lines=lines)

    async def aged_ap(self, as_of: datetime.date) -> AgedReport:
        result = await self.db.execute(
            select(Bill, Supplier.name)
            .join(Supplier, Bill.supplier_id == Supplier.id)
            .where(Bill.is_archive.is_(False))
            # Drafts are not posted to accounts payable yet.
            .where(Bill.approval_status == BillApprovalStatus.APPROVED)
            .where(Bill.amount_zar > Bill.amount_paid_zar)
            .order_by(Bill.issue_date)
        )
        lines: list[AgedLine] = []
        bucket_totals: dict[str, Decimal] = {
            "current": Decimal(0),
            "1-30": Decimal(0),
            "31-60": Decimal(0),
            "61-90": Decimal(0),
            "90+": Decimal(0),
        }

        for bill, supplier_name in result.all():
            balance = bill.amount_zar - bill.amount_paid_zar
            if balance <= 0:
                continue
            days = (as_of - bill.issue_date).days
            bucket = _aging_bucket(days)
            bucket_totals[bucket] += balance
            lines.append(
                AgedLine(
                    document_id=bill.id,
                    contact_id=bill.supplier_id,
                    document_number=bill.bill_number,
                    contact_name=supplier_name,
                    issue_date=bill.issue_date,
                    balance_zar=balance,
                    days_outstanding=days,
                    bucket=bucket,
                )
            )

        total = sum(bucket_totals.values(), Decimal(0))
        buckets = [
            AgedBucket(label=_bucket_label(key), amount_zar=bucket_totals[key])
            for key in ("current", "1-30", "31-60", "61-90", "90+")
        ]
        return AgedReport(as_of=as_of, total_zar=total, buckets=buckets, lines=lines)

    async def profit_loss(
        self, from_date: datetime.date, to_date: datetime.date
    ) -> ProfitLossReport:
        check_report_date_range(from_date, to_date)

        balances = await self.account_crud.get_balances(from_date=from_date, as_of=to_date)
        accounts = await self.account_crud.list_all()

        return self.project_profit_loss(accounts, balances, from_date, to_date)

    @staticmethod
    def project_profit_loss(
        accounts: list[Account],
        balances: dict[uuid.UUID, Decimal],
        from_date: datetime.date,
        to_date: datetime.date,
    ) -> ProfitLossReport:
        income_lines: list[ProfitLossLine] = []
        expense_lines: list[ProfitLossLine] = []
        total_income = Decimal(0)
        total_expenses = Decimal(0)

        for account in accounts:
            if account.id not in balances:
                continue
            balance = balances[account.id]
            if account.type == AccountType.INCOME:
                income_lines.append(
                    ProfitLossLine(code=account.code, name=account.name, amount_zar=-balance)
                )
                total_income -= balance
            elif account.type == AccountType.EXPENSE:
                expense_lines.append(
                    ProfitLossLine(code=account.code, name=account.name, amount_zar=balance)
                )
                total_expenses += balance

        return ProfitLossReport(
            from_date=from_date,
            to_date=to_date,
            income=income_lines,
            expenses=expense_lines,
            total_income_zar=total_income,
            total_expenses_zar=total_expenses,
            net_profit_zar=total_income - total_expenses,
        )

    async def balance_sheet(self, as_of: datetime.date) -> BalanceSheetReport:
        balances = await self.account_crud.get_balances(as_of=as_of)
        accounts = await self.account_crud.list_all()
        settings = await TeamSettingsCRUD(self.db).get_by_team_id(tenant_id_ctx.get())
        start_month = settings.financial_year_start_month if settings else 3
        year = as_of.year if as_of.month >= start_month else as_of.year - 1
        year_start = datetime.date(year, start_month, 1)
        earlier = await self.account_crud.get_balances(
            as_of=year_start - datetime.timedelta(days=1)
        )
        assets: list[BalanceSheetLine] = []
        liabilities: list[BalanceSheetLine] = []
        equity: list[BalanceSheetLine] = []
        total_assets = Decimal(0)
        total_liabilities = Decimal(0)
        profit_total = Decimal(0)
        profit_earlier = Decimal(0)

        for account in accounts:
            if account.id not in balances:
                continue
            balance = balances[account.id]

            if account.type == AccountType.ASSET:
                assets.append(
                    BalanceSheetLine(
                        code=account.code, name=account.name, type="asset", balance_zar=balance
                    )
                )
                total_assets += balance
            elif account.type == AccountType.LIABILITY:
                # Liabilities read credit-positive; a debit balance (e.g. VAT refund due)
                # is negative and reduces the total.
                liabilities.append(
                    BalanceSheetLine(
                        code=account.code, name=account.name, type="liability", balance_zar=-balance
                    )
                )
                total_liabilities -= balance
            elif account.type == AccountType.EQUITY:
                equity.append(
                    BalanceSheetLine(
                        code=account.code, name=account.name, type="equity", balance_zar=-balance
                    )
                )
            else:
                # Income and expenses are never closed into equity, so profit to date
                # is their credit-positive net, split at the financial year start.
                profit_total -= balance
                profit_earlier -= earlier.get(account.id, Decimal(0))

        # Worked from the equity side, so the closing check compares two independent
        # sums: they agree because every journal balances.
        equity_total = sum((line.balance_zar for line in equity), Decimal(0)) + profit_total
        return BalanceSheetReport(
            as_of=as_of,
            assets=assets,
            liabilities=liabilities,
            equity_zar=equity_total,
            total_assets_zar=total_assets,
            total_liabilities_zar=total_liabilities,
            equity=equity,
            financial_year_start=year_start,
            profit_this_year_zar=profit_total - profit_earlier,
            profit_earlier_years_zar=profit_earlier,
        )

    async def vat201_for_viewer(
        self, period_from: datetime.date, period_to: datetime.date, viewer: uuid.UUID
    ) -> Vat201Draft:
        draft = await self.vat201_draft(period_from, period_to)
        return await visible_worksheet(self.db, draft, viewer)

    async def vat201_draft(
        self, period_from: datetime.date, period_to: datetime.date
    ) -> Vat201Draft:
        check_report_date_range(period_from, period_to)

        target = await open_return(self.db, period_from, period_to)
        current, late, timing = await worksheet_sales(self.db, period_from, period_to, target)
        documents = [*current, *late]
        standard_rated = sum(
            (d.amount_ex for d in documents if d.supply_field != "2"), Decimal("0.00")
        )
        output_tax = sum((d.vat for d in documents), Decimal(0)).quantize(Decimal("0.01"))
        input_tax, control = await reconcile_vat(
            self.db, period_from, period_to, output_tax, target
        )
        control.timing += timing
        control.sales_difference -= timing
        # A settings creation would commit in the middle of a VAT lock.
        settings = await TeamSettingsCRUD(self.db).get_by_team_id(tenant_id_ctx.get())
        cn_count = sum(d.credit for d in documents)
        return Vat201Draft(
            period_from=period_from,
            period_to=period_to,
            vendor_name=settings.legal_name if settings else DEFAULT_LEGAL_NAME,
            vendor_vat_number=settings.vat_number if settings else DEFAULT_VAT_NUMBER,
            standard_rated_supplies_ex_vat=standard_rated,
            output_tax=output_tax,
            input_tax=input_tax,
            control=control,
            net_vat_payable=output_tax - input_tax,
            document_ids=[d.id for d in documents],
            late_items=late,
            fields=sars_fields(documents, input_tax),
            invoice_count=len(documents) - cn_count,
            credit_note_count=cn_count,
        )

    async def stock_valuation(self) -> StockValuationReport:
        result = await self.db.execute(
            select(
                LocationStock,
                Location.name,
                Sku.our_ref,
                Sku.name,
            )
            .join(Location, LocationStock.location_id == Location.id)
            .join(Sku, LocationStock.sku_id == Sku.id)
            .where(LocationStock.on_hand > 0)
            .order_by(Location.name, Sku.our_ref)
        )

        lines: list[StockValuationLine] = []
        total_on_hand = 0
        total_value = Decimal(0)

        for stock, location_name, our_ref, sku_name in result.all():
            value = _line_stock_value(stock.on_hand, stock.unit_cost_zar)
            total_on_hand += stock.on_hand
            total_value += value
            lines.append(
                StockValuationLine(
                    location_id=stock.location_id,
                    location_name=location_name,
                    sku_id=stock.sku_id,
                    our_ref=our_ref,
                    name=sku_name,
                    on_hand=stock.on_hand,
                    unit_cost_zar=stock.unit_cost_zar,
                    value_zar=value,
                )
            )

        return StockValuationReport(
            lines=lines,
            total_on_hand=total_on_hand,
            total_value_zar=total_value.quantize(Decimal("0.01")),
        )

    async def aged_stock(self) -> AgedStockReport:
        now = datetime.datetime.utcnow()
        cutoff_90 = now - datetime.timedelta(days=90)
        cutoff_180 = now - datetime.timedelta(days=180)

        result = await self.db.execute(
            select(
                LocationStock,
                Location.name,
                Sku.our_ref,
                Sku.name,
            )
            .join(Location, LocationStock.location_id == Location.id)
            .join(Sku, LocationStock.sku_id == Sku.id)
            .where(LocationStock.on_hand > 0)
            .order_by(LocationStock.updated_at, Sku.our_ref)
        )

        bucket_lines: dict[str, list[AgedStockLine]] = {
            key: [] for key, _ in AGED_STOCK_BUCKET_SPECS
        }
        bucket_qty: dict[str, Decimal] = {key: Decimal(0) for key, _ in AGED_STOCK_BUCKET_SPECS}
        bucket_value: dict[str, Decimal] = {key: Decimal(0) for key, _ in AGED_STOCK_BUCKET_SPECS}

        for stock, location_name, our_ref, sku_name in result.all():
            updated_at = stock.updated_at
            bucket = _aged_stock_bucket(updated_at, cutoff_90, cutoff_180)
            days = max(0, (now - updated_at).days)
            value = _line_stock_value(stock.on_hand, stock.unit_cost_zar)
            line = AgedStockLine(
                sku_id=stock.sku_id,
                our_ref=our_ref,
                name=sku_name,
                location_id=stock.location_id,
                location_name=location_name,
                on_hand=stock.on_hand,
                value_zar=value,
                days=days,
                bucket=bucket,
            )
            bucket_lines[bucket].append(line)
            bucket_qty[bucket] += stock.on_hand
            bucket_value[bucket] += value

        buckets = [
            AgedStockBucket(
                bucket=key,
                label=label,
                qty=bucket_qty[key],
                value_zar=bucket_value[key].quantize(Decimal("0.01")),
                lines=bucket_lines[key],
            )
            for key, label in AGED_STOCK_BUCKET_SPECS
        ]
        total_qty = sum(bucket_qty.values())
        total_value = sum(bucket_value.values(), Decimal(0))

        return AgedStockReport(
            buckets=buckets,
            total_qty=total_qty,
            total_value_zar=total_value.quantize(Decimal("0.01")),
        )

    async def sales_by_sku(
        self, from_date: datetime.date, to_date: datetime.date
    ) -> SalesBySkuReport:
        check_report_date_range(from_date, to_date)

        result = await self.db.execute(
            select(
                InvoiceLine.sku_id,
                Sku.our_ref,
                Sku.name,
                func.coalesce(func.sum(InvoiceLine.qty), 0),
                func.coalesce(func.sum(InvoiceLine.ex_vat), 0),
                func.coalesce(func.sum(InvoiceLine.inc_vat), 0),
            )
            .join(TaxInvoice, InvoiceLine.invoice_id == TaxInvoice.id)
            .join(Sku, InvoiceLine.sku_id == Sku.id)
            .where(
                and_(
                    InvoiceLine.sku_id.isnot(None),
                    TaxInvoice.issue_date >= from_date,
                    TaxInvoice.issue_date <= to_date,
                )
            )
            .group_by(InvoiceLine.sku_id, Sku.our_ref, Sku.name)
            .order_by(Sku.our_ref)
        )

        lines: list[SalesBySkuLine] = []
        total_qty = 0
        total_ex = Decimal(0)
        total_inc = Decimal(0)

        for sku_id, our_ref, name, qty, ex_vat, inc_vat in result.all():
            qty_int = int(qty)
            ex = Decimal(ex_vat)
            inc = Decimal(inc_vat)
            total_qty += qty_int
            total_ex += ex
            total_inc += inc
            lines.append(
                SalesBySkuLine(
                    sku_id=sku_id,
                    our_ref=our_ref,
                    name=name,
                    qty=qty_int,
                    ex_vat_zar=ex,
                    inc_vat_zar=inc,
                )
            )

        return SalesBySkuReport(
            from_date=from_date,
            to_date=to_date,
            lines=lines,
            total_qty=total_qty,
            total_ex_vat_zar=total_ex,
            total_inc_vat_zar=total_inc,
        )

    async def sku_criticality(
        self,
        from_date: Optional[datetime.date],
        to_date: Optional[datetime.date],
    ) -> SkuCriticalityReport:
        resolved_from, resolved_to = resolve_report_date_range(from_date, to_date)

        result = await self.db.execute(
            select(
                InvoiceLine.sku_id,
                Sku.our_ref,
                Sku.name,
                Sku.category,
                func.coalesce(func.sum(InvoiceLine.qty), 0),
                func.coalesce(func.sum(InvoiceLine.ex_vat), 0),
            )
            .join(TaxInvoice, InvoiceLine.invoice_id == TaxInvoice.id)
            .join(Sku, InvoiceLine.sku_id == Sku.id)
            .where(
                and_(
                    InvoiceLine.sku_id.isnot(None),
                    TaxInvoice.issue_date >= resolved_from,
                    TaxInvoice.issue_date <= resolved_to,
                )
            )
            .group_by(InvoiceLine.sku_id, Sku.our_ref, Sku.name, Sku.category)
            .order_by(Sku.our_ref)
        )

        inputs: list[AbcSkuInput] = []
        for sku_id, our_ref, name, category, qty, ex_vat in result.all():
            inputs.append(
                AbcSkuInput(
                    sku_id=sku_id,
                    our_ref=our_ref,
                    name=name,
                    category=category,
                    qty=int(qty),
                    value_zar=Decimal(ex_vat),
                )
            )

        ranked = build_abc_report(inputs)
        return SkuCriticalityReport(
            from_date=resolved_from,
            to_date=resolved_to,
            sku_count_for_50pct=ranked.sku_count_for_50pct,
            sku_count_for_80pct=ranked.sku_count_for_80pct,
            top_sku_share_pct=ranked.top_sku_share_pct,
            lines=[
                SkuCriticalityLine(
                    sku_id=line.sku_id,
                    our_ref=line.our_ref,
                    name=line.name,
                    category=line.category,
                    qty=line.qty,
                    value_zar=line.value_zar,
                    share_pct=line.share_pct,
                    cumulative_pct=line.cumulative_pct,
                    abc_class=line.abc_class,
                    hits_50pct_band=line.hits_50pct_band,
                    is_a=line.is_a,
                )
                for line in ranked.lines
            ],
            categories=[
                SkuCriticalityCategoryLine(
                    category=line.category,
                    qty=line.qty,
                    value_zar=line.value_zar,
                    share_pct=line.share_pct,
                    cumulative_pct=line.cumulative_pct,
                    abc_class=line.abc_class,
                )
                for line in ranked.categories
            ],
        )

    async def sales_vat(self, from_date: datetime.date, to_date: datetime.date) -> SalesVatReport:
        check_report_date_range(from_date, to_date)

        result = await self.db.execute(
            select(
                func.count(),
                func.coalesce(func.sum(TaxInvoice.subtotal_ex_vat), 0),
                func.coalesce(func.sum(TaxInvoice.vat_amount), 0),
                func.coalesce(func.sum(TaxInvoice.total_inc_vat), 0),
                func.coalesce(func.sum(TaxInvoice.amount_paid), 0),
            ).where(
                and_(
                    TaxInvoice.is_archive.is_(False),
                    TaxInvoice.issue_date >= from_date,
                    TaxInvoice.issue_date <= to_date,
                )
            )
        )
        invoice_count, subtotal, vat_amount, total_inc, amount_paid = result.one()

        return SalesVatReport(
            from_date=from_date,
            to_date=to_date,
            invoice_count=int(invoice_count),
            subtotal_ex_vat=Decimal(subtotal),
            vat_amount=Decimal(vat_amount).quantize(Decimal("0.01")),
            total_inc_vat=Decimal(total_inc).quantize(Decimal("0.01")),
            amount_paid=Decimal(amount_paid),
        )

    async def trial_balance(self, as_of: datetime.date) -> TrialBalanceReport:
        balances = await self.account_crud.get_balances(as_of=as_of)
        accounts = await self.account_crud.list_all()
        lines: list[TrialBalanceLine] = []
        total_debit = Decimal(0)
        total_credit = Decimal(0)
        for account in accounts:
            if account.id not in balances:
                continue
            net = balances[account.id]
            if net > 0:
                debit = net
                credit = Decimal(0)
            else:
                debit = Decimal(0)
                credit = -net
            lines.append(
                TrialBalanceLine(
                    code=account.code,
                    name=account.name,
                    debit_zar=debit,
                    credit_zar=credit,
                )
            )
            total_debit += debit
            total_credit += credit
        return TrialBalanceReport(
            as_of=as_of,
            lines=lines,
            total_debit_zar=total_debit,
            total_credit_zar=total_credit,
        )

    async def journal_report(
        self,
        from_date: datetime.date,
        to_date: datetime.date,
        viewer_id: uuid.UUID,
        source: Optional[str] = None,
    ) -> JournalReport:
        check_report_date_range(from_date, to_date)

        filters = [
            JournalEntry.status != JournalStatus.DRAFT,
            JournalEntry.entry_date >= from_date,
            JournalEntry.entry_date <= to_date,
            *await journals_visible_to(self.db, viewer_id),
        ]
        if source is not None:
            filters.append(JournalEntry.source == source)

        result = await self.db.execute(
            select(JournalEntry)
            .options(selectinload(JournalEntry.lines).selectinload(JournalLine.account))
            .where(and_(*filters))
            .order_by(
                JournalEntry.entry_date,
                JournalEntry.journal_number,
                JournalEntry.created_at,
                JournalEntry.id,
            )
        )
        entries: list[JournalReportEntry] = []
        for entry in result.scalars().unique().all():
            entries.append(
                JournalReportEntry(
                    entry_date=entry.entry_date,
                    journal_number=entry.journal_number,
                    document_type=entry.document_type,
                    source=entry.source,
                    memo=entry.memo,
                    status=entry.status,
                    lines=[
                        JournalReportLine(
                            account_code=line.account.code,
                            account_name=line.account.name,
                            debit_zar=line.debit_zar,
                            credit_zar=line.credit_zar,
                        )
                        for line in entry.lines
                    ],
                )
            )
        return JournalReport(
            from_date=from_date,
            to_date=to_date,
            source=source,
            entries=entries,
        )

    async def cash_summary(
        self,
        from_date: datetime.date,
        to_date: datetime.date,
        *,
        account_id: uuid.UUID | None = None,
    ) -> CashSummaryReport:
        check_report_date_range(from_date, to_date)

        if account_id is None:
            bank_accounts = [
                account for account in await self.account_crud.list_all() if account.is_bank
            ]
        else:
            account = await self.account_crud.get_by_id(account_id)
            if account is None or not account.is_bank:
                raise NotFoundError("Bank account not found")
            bank_accounts = [account]
        accounts: list[CashSummaryAccount] = []
        total_in = Decimal(0)
        total_out = Decimal(0)
        for account in bank_accounts:
            activity = await self._period_debit_credit(account.id, from_date, to_date)
            if activity is None and account.is_archived:
                continue
            cash_in, cash_out = activity or (Decimal(0), Decimal(0))
            accounts.append(
                CashSummaryAccount(
                    code=account.code,
                    name=account.name,
                    cash_in_zar=cash_in,
                    cash_out_zar=cash_out,
                    net_zar=cash_in - cash_out,
                )
            )
            total_in += cash_in
            total_out += cash_out
        return CashSummaryReport(
            from_date=from_date,
            to_date=to_date,
            accounts=accounts,
            total_cash_in_zar=total_in,
            total_cash_out_zar=total_out,
            total_net_zar=total_in - total_out,
        )

    async def supplier_lead_times(self) -> SupplierLeadTimesReport:
        orders = await self.po_crud.list_received_dated()
        return build_supplier_lead_times(orders)

    async def sku_lead_times(self, sku_id: Optional[uuid.UUID] = None) -> SkuLeadTimesReport:
        return build_sku_lead_times(await self.po_crud.list_received_sku_lines(sku_id))

    async def _period_debit_credit(
        self,
        account_id: uuid.UUID,
        from_date: datetime.date,
        to_date: datetime.date,
    ) -> Optional[tuple[Decimal, Decimal]]:
        result = await self.db.execute(
            select(
                func.sum(JournalLine.debit_zar),
                func.sum(JournalLine.credit_zar),
            )
            .select_from(JournalLine)
            .join(JournalEntry, JournalLine.entry_id == JournalEntry.id)
            .where(
                and_(
                    JournalLine.account_id == account_id,
                    JournalEntry.status != JournalStatus.DRAFT,
                    JournalEntry.entry_date >= from_date,
                    JournalEntry.entry_date <= to_date,
                )
            )
            .group_by(JournalLine.account_id)
        )
        activity = result.one_or_none()
        if activity is None:
            return None
        debits, credits = activity
        return Decimal(debits), Decimal(credits)
