from __future__ import annotations

import datetime
import uuid
from decimal import Decimal
from typing import Optional

from pydantic import BaseModel

from app.models.journal import JournalDocumentType, JournalStatus
from app.models.vat201_period import Vat201PeriodEventAction
from app.schemas.account import AccountOption
from app.schemas.bank_import import ProfitLossLine, VatDocument


class LedgerAccount(AccountOption):
    is_system: bool
    created_at: datetime.datetime
    updated_at: datetime.datetime
    opening: Optional[Decimal]
    movement: Optional[Decimal]
    closing: Optional[Decimal]
    debit: Optional[Decimal]
    credit: Optional[Decimal]
    active: bool
    month_ends: list[Decimal]
    clearing_since: Optional[datetime.date]


class BooksMonth(BaseModel):
    month: datetime.date
    sales: Decimal
    net_profit: Optional[Decimal]


class BooksProfit(BaseModel):
    income: list[ProfitLossLine]
    sales: Decimal
    cost_of_sales: Optional[list[ProfitLossLine]]
    operating_expenses: Optional[list[ProfitLossLine]]
    gross_profit: Optional[Decimal]
    net_profit: Optional[Decimal]


class BooksLedger(BaseModel):
    accounts: list[LedgerAccount]
    profit: BooksProfit
    months: list[BooksMonth]


class ReconciliationProgress(BaseModel):
    code: str
    name: str
    last_imported: Optional[datetime.date]
    first_unmatched: Optional[datetime.date]
    matched_through: Optional[datetime.date]


class PreLockSummary(BaseModel):
    late_count: int
    late_journals: list[uuid.UUID]
    banks: list[ReconciliationProgress]


class VatHistoryItem(BaseModel):
    id: uuid.UUID
    action: Vat201PeriodEventAction
    actor: str
    created_at: datetime.datetime
    reason: Optional[str]


class VatSources(BaseModel):
    documents: list[VatDocument]
    events: list[VatHistoryItem]


class AccountLedgerRow(BaseModel):
    line_id: uuid.UUID
    entry_id: uuid.UUID
    entry_date: datetime.date
    journal_number: Optional[str]
    document_type: JournalDocumentType
    document_id: uuid.UUID
    document_number: Optional[str]
    source: Optional[str]
    party: Optional[str]
    memo: Optional[str]
    status: JournalStatus
    debit_zar: Decimal
    credit_zar: Decimal
    balance_zar: Decimal
    reconciled: Optional[bool]


class AccountLedger(BaseModel):
    """Debit-minus-credit amounts. The running balance counts every posting in the
    period, so it does not change with the search or source filter."""

    account_id: uuid.UUID
    from_date: datetime.date
    to_date: datetime.date
    opening_zar: Decimal
    debit_zar: Decimal
    credit_zar: Decimal
    closing_zar: Decimal
    items: list[AccountLedgerRow]
    total: int
