from __future__ import annotations

import datetime
import uuid
from decimal import Decimal
from typing import Optional

from pydantic import BaseModel

from app.models.vat201_period import Vat201PeriodEventAction
from app.schemas.account import AccountOption
from app.models.account import TaxTreatment
from app.schemas.bank_import import ProfitLossLine


class LedgerAccount(AccountOption):
    is_system: bool
    tax_treatment: TaxTreatment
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


class VatDocument(BaseModel):
    id: uuid.UUID
    number: str
    credit: bool
    party: str
    date: datetime.date
    amount_ex: Decimal
    vat: Decimal


class VatHistoryItem(BaseModel):
    id: uuid.UUID
    action: Vat201PeriodEventAction
    actor: str
    created_at: datetime.datetime
    reason: Optional[str]


class VatSources(BaseModel):
    documents: list[VatDocument]
    events: list[VatHistoryItem]
