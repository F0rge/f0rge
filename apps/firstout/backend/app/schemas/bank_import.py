from __future__ import annotations

import datetime
import uuid
from decimal import Decimal
from typing import Literal, Optional

from pydantic import BaseModel, ConfigDict, Field, model_validator


class BankDocumentSuggestion(BaseModel):
    kind: Literal["invoice", "bill"]
    document_id: uuid.UUID
    document_number: str
    contact_name: str
    outstanding_zar: Decimal
    confidence: int
    reason: str
    auto_match: bool = False
    currency: str = "ZAR"
    outstanding_foreign: Optional[Decimal] = None
    fx_to_zar: Optional[Decimal] = None


class BankLineAllocationResponse(BaseModel):
    payment_id: uuid.UUID
    payment_number: Optional[str] = None
    amount_zar: Decimal
    document_number: Optional[str] = None


class BankImportLineResponse(BaseModel):
    id: uuid.UUID
    import_id: uuid.UUID
    transaction_date: datetime.date
    description: str
    reference: Optional[str]
    amount_zar: Decimal
    matched_payment_id: Optional[uuid.UUID]
    excluded_at: datetime.datetime | None = None
    matched_journal_id: Optional[uuid.UUID] = None
    matched_payment_number: Optional[str] = None
    matched_journal_number: Optional[str] = None
    # True when the match recorded the payment or posted the journal, so unmatching voids it.
    match_created: bool = False
    suggested_payment_id: Optional[uuid.UUID] = None
    suggested_payment_number: Optional[str] = None
    suggested_payment_exact: bool = False
    needs_payment_review: bool = False
    suggested_rule_id: Optional[uuid.UUID] = None
    suggested_rule_pattern: Optional[str] = None
    suggested_account_code: Optional[str] = None
    suggested_account_name: Optional[str] = None
    suggested_rule_blocked: Optional[str] = None
    document_suggestions: list[BankDocumentSuggestion] = Field(default_factory=list)
    allocations: list[BankLineAllocationResponse] = Field(default_factory=list)

    model_config = ConfigDict(from_attributes=True)


class BankImportResponse(BaseModel):
    id: uuid.UUID
    filename: str
    line_count: int
    account_id: uuid.UUID
    account_code: str
    account_name: str
    lines: list[BankImportLineResponse]
    created_at: datetime.datetime
    updated_at: datetime.datetime
    skipped_duplicate_count: int = 0
    closing_balance_zar: Decimal | None = None
    closing_date: datetime.date | None = None

    model_config = ConfigDict(from_attributes=True)


class BankImportSummary(BaseModel):
    id: uuid.UUID
    filename: str
    line_count: int
    matched_count: int
    unmatched_count: int
    excluded_count: int = 0
    account_id: uuid.UUID
    account_code: str
    account_name: str
    created_at: datetime.datetime

    model_config = ConfigDict(from_attributes=True)


class BankUnmatchedCount(BaseModel):
    account_id: uuid.UUID
    account_code: str
    account_name: str
    unmatched_count: int


class BankStatementClosing(BaseModel):
    closing_balance_zar: Decimal | None = Field(max_digits=14, decimal_places=2)
    closing_date: datetime.date | None


class BankStatementBalance(BaseModel):
    closing_date: datetime.date
    closing_balance_zar: Decimal
    books_balance_zar: Decimal
    difference_zar: Decimal


class BankMatchCandidate(BaseModel):
    id: uuid.UUID
    number: Optional[str]
    description: Optional[str]
    posted_on: datetime.date
    amount_zar: Decimal

    model_config = ConfigDict(from_attributes=True)


class BankMatchCandidates(BaseModel):
    payments: list[BankMatchCandidate]
    journals: list[BankMatchCandidate]
    # Every open invoice (money in) or bill (money out), best match first.
    documents: list[BankDocumentSuggestion] = Field(default_factory=list)


class BankImportMatchRequest(BaseModel):
    payment_id: Optional[uuid.UUID] = None
    journal_id: Optional[uuid.UUID] = None

    @model_validator(mode="after")
    def exactly_one_target(self) -> BankImportMatchRequest:
        if (self.payment_id is None) == (self.journal_id is None):
            raise ValueError("Provide exactly one of payment_id or journal_id")
        return self


class BankApplyRuleRequest(BaseModel):
    rule_id: uuid.UUID


class BankLineJournalRequest(BaseModel):
    account_id: uuid.UUID
    memo: Optional[str] = Field(default=None, max_length=512)


class BankLineExclusionRequest(BaseModel):
    excluded: bool


class BankRecodeRequest(BaseModel):
    account_id: uuid.UUID


class BankMatchDocumentRequest(BaseModel):
    invoice_id: Optional[uuid.UUID] = None
    bill_id: Optional[uuid.UUID] = None
    # Settle the document in full and post the bank line's difference here (a bank fee).
    difference_account_id: Optional[uuid.UUID] = None
    # A foreign bill: the part of the foreign amount this line pays (default: all still owing).
    foreign_amount: Optional[Decimal] = Field(default=None, gt=0, max_digits=14, decimal_places=2)

    @model_validator(mode="after")
    def exactly_one_document(self) -> BankMatchDocumentRequest:
        if (self.invoice_id is None) == (self.bill_id is None):
            raise ValueError("Provide exactly one of invoice_id or bill_id")
        return self


class BankSplitAllocation(BaseModel):
    invoice_id: Optional[uuid.UUID] = None
    bill_id: Optional[uuid.UUID] = None
    amount: Decimal

    @model_validator(mode="after")
    def exactly_one_document(self) -> BankSplitAllocation:
        if (self.invoice_id is None) == (self.bill_id is None):
            raise ValueError("Provide exactly one of invoice_id or bill_id")
        return self


class BankSplitRequest(BaseModel):
    allocations: list[BankSplitAllocation] = Field(min_length=2)


AutoMatchKind = Literal["invoice", "bill", "payment"]


class AutoMatchPreviewItem(BaseModel):
    import_id: uuid.UUID
    line_id: uuid.UUID
    transaction_date: datetime.date
    description: str
    amount_zar: Decimal
    kind: AutoMatchKind
    document_id: uuid.UUID
    document_number: str
    contact_name: str
    confidence: int
    reason: str


class AutoMatchPreview(BaseModel):
    matches: list[AutoMatchPreviewItem]


class AutoMatchExpectedTarget(BaseModel):
    kind: AutoMatchKind
    document_id: uuid.UUID


class AutoMatchConfirmRequest(BaseModel):
    line_ids: list[uuid.UUID] = Field(min_length=1)
    expected_targets: dict[uuid.UUID, AutoMatchExpectedTarget] = Field(default_factory=dict)


class AutoMatchConfirmResult(BaseModel):
    applied: list[AutoMatchPreviewItem]
    skipped: list[str]


class AgedBucket(BaseModel):
    label: str
    amount_zar: Decimal


class AgedLine(BaseModel):
    document_id: uuid.UUID
    contact_id: uuid.UUID
    document_number: str
    contact_name: str
    issue_date: datetime.date
    balance_zar: Decimal
    days_outstanding: int
    bucket: str


class AgedReport(BaseModel):
    as_of: datetime.date
    total_zar: Decimal
    buckets: list[AgedBucket]
    lines: list[AgedLine]


class ProfitLossLine(BaseModel):
    code: str
    name: str
    amount_zar: Decimal


class ProfitLossReport(BaseModel):
    from_date: datetime.date
    to_date: datetime.date
    income: list[ProfitLossLine]
    expenses: list[ProfitLossLine]
    total_income_zar: Decimal
    total_expenses_zar: Decimal
    net_profit_zar: Decimal


class BalanceSheetLine(BaseModel):
    code: str
    name: str
    type: Literal["asset", "liability", "equity", "income", "expense"]
    balance_zar: Decimal


class BalanceSheetReport(BaseModel):
    as_of: datetime.date
    assets: list[BalanceSheetLine]
    liabilities: list[BalanceSheetLine]
    # Total equity: the equity lines plus profit this year and from earlier years.
    equity_zar: Decimal
    total_assets_zar: Decimal
    total_liabilities_zar: Decimal
    # Credit-positive equity accounts (3000 Opening balances and any others).
    equity: list[BalanceSheetLine] = []
    financial_year_start: Optional[datetime.date] = None
    # Income less expenses from the financial year start to as_of, and before it.
    # No year-end close moves these into an equity account.
    profit_this_year_zar: Decimal = Decimal(0)
    profit_earlier_years_zar: Decimal = Decimal(0)


VAT201_WORKSHEET_GUIDANCE = "Reconcile these totals before completing your return in SARS eFiling."


class VatDocument(BaseModel):
    id: uuid.UUID
    number: str
    credit: bool
    party: str
    date: datetime.date
    amount_ex: Decimal
    vat: Decimal
    supply_field: Optional[str] = None
    tax_field: Optional[str] = None


class LateVatSource(BaseModel):
    source_id: uuid.UUID
    source_from: datetime.date
    source_to: datetime.date
    target_id: Optional[uuid.UUID]


class LateVatDocument(VatDocument, LateVatSource):
    pass


class VatControlEntry(BaseModel):
    id: uuid.UUID
    number: Optional[str]
    memo: Optional[str]
    date: datetime.date
    amount: Decimal


class LateVatPurchase(VatControlEntry, LateVatSource):
    pass


class VatControl(BaseModel):
    opening: Decimal
    closing: Decimal
    difference: Decimal
    settlements: Decimal
    sales_difference: Decimal
    timing: Decimal = Decimal("0.00")
    purchases: list[VatControlEntry]
    late_purchases: list[LateVatPurchase] = Field(default_factory=list)
    # Snapshot membership includes offsetting pairs. Never expose unscoped journal IDs.
    purchase_ids: list[uuid.UUID] = Field(default_factory=list, exclude=True)
    other: list[VatControlEntry]
    other_total: Decimal
    restricted: bool = False


class Vat201Field(BaseModel):
    number: Optional[str] = None
    label: str
    amount: Decimal
    note: Optional[str] = None


class Vat201Draft(BaseModel):
    period_from: datetime.date
    period_to: datetime.date
    vendor_name: str = "Firstout"
    vendor_vat_number: str = "4123456789"
    standard_rated_supplies_ex_vat: Decimal = Field(
        description="Net non-zero-rated sales excluding VAT on live returns. Older locks include all net sales."
    )
    output_tax: Decimal = Field(description="Net sales VAT for ledger reconciliation")
    input_tax: Decimal = Field(description="Purchase VAT for ledger reconciliation")
    net_vat_payable: Decimal = Field(
        description="Worksheet VAT balance (output VAT less input VAT)"
    )
    invoice_count: int
    credit_note_count: int
    disclaimer: str = VAT201_WORKSHEET_GUIDANCE
    document_ids: Optional[list[uuid.UUID]] = None
    late_items: list[LateVatDocument] = Field(default_factory=list)
    control: Optional[VatControl] = None  # Older locks stored totals only.
    fields: list[Vat201Field] = Field(default_factory=list)
    field_note: Optional[str] = None
