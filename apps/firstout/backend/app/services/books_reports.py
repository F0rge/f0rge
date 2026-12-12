"""Read models for Books. Amounts are debits less credits until projected for a statement."""

from __future__ import annotations

import datetime
import uuid
from collections import defaultdict
from decimal import Decimal

from sqlalchemy import ColumnElement, and_, func, select
from sqlalchemy.ext.asyncio import AsyncSession
from sqlalchemy.orm import aliased

from app.models.account import Account, AccountType
from app.models.bank_import import BankImport, BankImportLine
from app.models.books_event import BooksDocumentType, BooksEvent, BooksEventAction
from app.models.category_account_map import CategoryAccountMap
from app.models.credit_note import CreditNote
from app.models.customer import Customer
from app.models.journal import JournalEntry, JournalLine, JournalStatus
from app.models.tax_invoice import TaxInvoice
from app.models.user import User
from app.models.vat201_period import Vat201Period, Vat201PeriodEvent
from app.schemas.books import (
    BooksLedger,
    BooksMonth,
    BooksProfit,
    LedgerAccount,
    PreLockSummary,
    ReconciliationProgress,
    VatDocument,
    VatHistoryItem,
    VatSources,
)
from app.services.abc import check_report_date_range
from app.services.chart_of_accounts import (
    CATEGORY_ACCOUNTS,
    CODE_COGS,
    CODE_INVENTORY,
    CODE_INVENTORY_CLEARING,
    CODE_SUPPLIER_CLEARING,
    CODE_STOREFRONT_CLEARING,
)
from app.services.journals import journals_visible_to
from app.services.reports import ReportsService
from f0rge_core.exceptions import NotFoundError, ValidationError
from f0rge_db.organisation import tenant_id_ctx

CLEARING = {CODE_INVENTORY_CLEARING, CODE_SUPPLIER_CLEARING, CODE_STOREFRONT_CLEARING}
ZERO = Decimal(0)


def month_start(end: datetime.date, offset: int) -> datetime.date:
    year, month = divmod(end.year * 12 + end.month - 1 + offset, 12)
    return datetime.date(year, month + 1, 1)


class BooksReports:
    def __init__(self, db: AsyncSession) -> None:
        self.db = db

    async def ledger(
        self, start: datetime.date, end: datetime.date, viewer: uuid.UUID
    ) -> BooksLedger:
        check_report_date_range(start, end)
        if end.year < 2:
            raise ValidationError("Select a date with twelve months of history")
        team = tenant_id_ctx.get()
        scope = await journals_visible_to(self.db, viewer)
        accounts = list(
            await self.db.scalars(
                select(Account).where(Account.team_id == team).order_by(Account.code)
            )
        )
        maps = (
            await self.db.scalars(
                select(CategoryAccountMap).where(CategoryAccountMap.team_id == team)
            )
        ).all()
        cogs = {
            CODE_COGS,
            *(code for code, _, _ in CATEGORY_ACCOUNTS if code.startswith("50")),
            *(m.cogs_code for m in maps),
        }
        restricted = {
            CODE_INVENTORY,
            *cogs,
            *(code for code, _, kind in CATEGORY_ACCOUNTS if kind == AccountType.EXPENSE),
            *(m.stock_adj_code for m in maps),
            *(m.count_var_code for m in maps),
        }
        months = [month_start(end, i) for i in range(-11, 1)]
        # One grouped scan for opening, activity and the chart. Earlier months
        # form a single opening bucket. Alias the line so the cost EXISTS is independent.
        line = aliased(JournalLine)
        date = JournalEntry.entry_date
        bucket = func.greatest(func.date_trunc("month", date), month_start(end, -12))
        in_period = date >= start
        rows = await self.db.execute(
            select(
                line.account_id,
                bucket,
                func.sum(line.debit_zar - line.credit_zar),
                func.sum(line.debit_zar).filter(in_period),
                func.sum(line.credit_zar).filter(in_period),
            )
            .join_from(line, JournalEntry, line.entry_id == JournalEntry.id)
            .where(
                line.team_id == team,
                JournalEntry.team_id == team,
                JournalEntry.status != JournalStatus.DRAFT,
                date <= end,
                *scope,
            )
            .group_by(line.account_id, bucket)
        )
        debits: dict[uuid.UUID, Decimal] = defaultdict(Decimal)
        credits: dict[uuid.UUID, Decimal] = defaultdict(Decimal)
        by_month: dict[datetime.date, dict[uuid.UUID, Decimal]] = defaultdict(dict)
        for aid, stamp, net, debit, credit in rows:
            by_month[stamp.date()][aid] = net
            if debit is not None:
                debits[aid] += debit
                credits[aid] += credit
        movement = {aid: amount - credits[aid] for aid, amount in debits.items()}
        pl = ReportsService.project_profit_loss(accounts, movement, start, end)
        cost = [line for line in pl.expenses if line.code in cogs]
        profit = BooksProfit(
            income=pl.income,
            sales=pl.total_income_zar,
            cost_of_sales=None if scope else cost,
            operating_expenses=None
            if scope
            else [line for line in pl.expenses if line.code not in cogs],
            gross_profit=None
            if scope
            else pl.total_income_zar - sum((line.amount_zar for line in cost), ZERO),
            net_profit=None if scope else pl.net_profit_zar,
        )
        series = []
        for month in months:
            report = ReportsService.project_profit_loss(accounts, by_month[month], month, end)
            series.append(
                BooksMonth(
                    month=month,
                    sales=report.total_income_zar,
                    net_profit=None if scope else report.net_profit_zar,
                )
            )
        since = await self._clearing_since(
            end, [a.id for a in accounts if a.code in CLEARING], scope
        )
        result = []
        for account in accounts:
            aid = account.id
            hidden = bool(scope) and account.code in restricted
            closing = by_month[month_start(end, -12)].get(aid, ZERO)
            history = []
            for month in months:
                closing += by_month[month].get(aid, ZERO)
                history.append(closing)
            delta = movement.get(aid, ZERO)
            result.append(
                LedgerAccount(
                    id=aid,
                    code=account.code,
                    name=account.name,
                    type=account.type,
                    is_bank=account.is_bank,
                    is_archived=account.is_archived,
                    is_system=account.is_system,
                    tax_treatment=account.tax_treatment,
                    created_at=account.created_at,
                    updated_at=account.updated_at,
                    opening=None if hidden else closing - delta,
                    movement=None if hidden else delta,
                    closing=None if hidden else closing,
                    debit=None if hidden else debits[aid],
                    credit=None if hidden else credits[aid],
                    active=not hidden and aid in movement,
                    month_ends=[] if hidden else history,
                    clearing_since=None if hidden else since.get(aid),
                )
            )
        return BooksLedger(accounts=result, profit=profit, months=series)

    async def _clearing_since(
        self, end: datetime.date, ids: list[uuid.UUID], scope: list[ColumnElement[bool]]
    ) -> dict[uuid.UUID, datetime.date]:
        # The start of the current non-zero run, not the first ever posting.
        team = tenant_id_ctx.get()
        line = aliased(JournalLine)
        date = JournalEntry.entry_date
        rows = await self.db.execute(
            select(line.account_id, date, func.sum(line.debit_zar - line.credit_zar))
            .join_from(line, JournalEntry, line.entry_id == JournalEntry.id)
            .where(
                line.team_id == team,
                JournalEntry.team_id == team,
                line.account_id.in_(ids),
                date <= end,
                JournalEntry.status != JournalStatus.DRAFT,
                *scope,
            )
            .group_by(line.account_id, date)
            .order_by(date)
        )
        running = defaultdict(Decimal)
        since = {}
        for aid, day, delta in rows:
            running[aid] += delta
            if running[aid]:
                since.setdefault(aid, day)
            else:
                since.pop(aid, None)
        return since

    async def pre_lock(
        self, start: datetime.date, end: datetime.date, viewer: uuid.UUID
    ) -> PreLockSummary:
        check_report_date_range(start, end)
        team = tenant_id_ctx.get()
        # A draft can be posted much later. System entries are born posted.
        posted = (
            select(func.min(BooksEvent.created_at))
            .where(
                BooksEvent.team_id == team,
                BooksEvent.document_type == BooksDocumentType.JOURNAL,
                BooksEvent.document_id == JournalEntry.id,
                BooksEvent.action == BooksEventAction.POSTED,
            )
            .scalar_subquery()
        )
        local_post = func.timezone(
            "Africa/Johannesburg",
            func.timezone("UTC", func.coalesce(posted, JournalEntry.created_at)),
        )
        late = (
            await self.db.execute(
                select(JournalEntry.id, func.count().over())
                .where(
                    JournalEntry.team_id == team,
                    JournalEntry.status != JournalStatus.DRAFT,
                    JournalEntry.entry_date.between(start, end),
                    func.date_trunc("month", local_post)
                    > func.date_trunc("month", JournalEntry.entry_date),
                    *await journals_visible_to(self.db, viewer),
                )
                .order_by(JournalEntry.entry_date, JournalEntry.id)
                .limit(20)
            )
        ).all()
        d = BankImportLine.transaction_date
        unmatched = and_(
            BankImportLine.matched_journal_id.is_(None), BankImportLine.matched_payment_id.is_(None)
        )
        lines = (
            select(
                BankImport.account_id.label("aid"),
                d.label("day"),
                func.min(d).filter(unmatched).over(partition_by=BankImport.account_id).label("gap"),
            )
            .join(BankImportLine, BankImportLine.import_id == BankImport.id)
            .where(BankImport.team_id == team, BankImportLine.team_id == team, d <= end)
            .subquery()
        )
        rows = await self.db.execute(
            select(
                Account.code,
                Account.name,
                func.max(lines.c.day),
                func.min(lines.c.gap),
                func.max(lines.c.day).filter((lines.c.gap.is_(None)) | (lines.c.day < lines.c.gap)),
            )
            .outerjoin(lines, lines.c.aid == Account.id)
            .where(
                Account.team_id == team,
                Account.is_bank,
                ~Account.is_archived,
                Account.code.not_in(CLEARING),
            )
            .group_by(Account.id)
            .order_by(Account.code)
        )
        return PreLockSummary(
            late_count=late[0][1] if late else 0,
            late_journals=[r[0] for r in late],
            banks=[
                ReconciliationProgress(
                    code=c, name=n, last_imported=last, first_unmatched=gap, matched_through=matched
                )
                for c, n, last, gap, matched in rows
            ],
        )

    async def vat_sources(self, period_id: uuid.UUID) -> VatSources:
        team = tenant_id_ctx.get()
        period = await self.db.scalar(
            select(Vat201Period).where(Vat201Period.id == period_id, Vat201Period.team_id == team)
        )
        if period is None:
            raise NotFoundError("VAT201 period not found")
        events = await self.db.execute(
            select(Vat201PeriodEvent, func.coalesce(User.display_name, User.email))
            .join(User, User.id == Vat201PeriodEvent.actor_user_id)
            .where(
                Vat201PeriodEvent.team_id == team,
                User.team_id == team,
                Vat201PeriodEvent.period_id == period.id,
            )
            .order_by(Vat201PeriodEvent.created_at.desc())
        )
        documents = []
        for model, number, credit in [
            (TaxInvoice, TaxInvoice.invoice_number, False),
            (CreditNote, CreditNote.credit_note_number, True),
        ]:
            statement = select(
                model.id,
                number,
                Customer.name,
                model.issue_date,
                model.subtotal_ex_vat,
                model.vat_amount,
            ).select_from(model)
            if credit:
                statement = statement.join(TaxInvoice, TaxInvoice.id == CreditNote.invoice_id)
            else:
                statement = statement.where(~TaxInvoice.is_archive)
            statement = (
                statement.join(Customer, Customer.id == TaxInvoice.customer_id)
                .where(
                    model.team_id == team,
                    TaxInvoice.team_id == team,
                    Customer.team_id == team,
                    model.issue_date.between(period.period_from, period.period_to),
                )
                .order_by(model.issue_date, number)
            )
            for doc_id, num, party, day, amount, vat in await self.db.execute(statement):
                documents.append(
                    VatDocument(
                        id=doc_id,
                        number=num,
                        credit=credit,
                        party=party,
                        date=day,
                        amount_ex=-amount if credit else amount,
                        vat=-vat if credit else vat,
                    )
                )
        return VatSources(
            documents=documents,
            events=[
                VatHistoryItem(
                    id=e.id, action=e.action, actor=actor, created_at=e.created_at, reason=e.reason
                )
                for e, actor in events
            ],
        )
