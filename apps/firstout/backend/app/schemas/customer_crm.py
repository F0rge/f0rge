from __future__ import annotations

import datetime
import uuid
from decimal import Decimal
from typing import Literal, Optional

from pydantic import BaseModel, Field

CustomerType = Literal["retail", "trade"]
PriceClassification = Literal["Stockist", "Wholesale", "Decorator", "Retail"]


class CustomerCrmCreate(BaseModel):
    name: str = Field(min_length=1)
    email: Optional[str] = None
    phone: Optional[str] = None
    vat_number: Optional[str] = None
    billing_address: Optional[str] = None
    customer_type: CustomerType = "retail"
    price_classification: Optional[PriceClassification] = None
    price_tier: str = "standard"
    payment_terms_days: Optional[int] = Field(default=None, ge=0, le=365)
    price_list_id: Optional[uuid.UUID] = None


class CustomerCrmUpdate(BaseModel):
    name: Optional[str] = Field(default=None, min_length=1)
    email: Optional[str] = None
    phone: Optional[str] = None
    vat_number: Optional[str] = None
    billing_address: Optional[str] = None
    customer_type: Optional[CustomerType] = None
    price_classification: Optional[PriceClassification] = None
    price_tier: Optional[str] = None
    credit_limit: Optional[Decimal] = None
    on_hold: Optional[bool] = None
    on_hold_reason: Optional[str] = None
    payment_terms_days: Optional[int] = Field(default=None, ge=0, le=365)
    price_list_id: Optional[uuid.UUID] = None


class DraftRepriceResponse(BaseModel):
    quotes: int
    sales_orders: int


class CustomerDuplicateMatch(BaseModel):
    id: uuid.UUID
    name: str
    is_archived: bool
    email: Optional[str] = None
    phone: Optional[str] = None
    matched_fields: list[Literal["name", "email", "phone"]]


class CustomerOption(BaseModel):
    """What customer pickers show and price with. ``GET /customers/{id}`` has the balances."""

    id: uuid.UUID
    name: str
    email: Optional[str]
    phone: Optional[str]
    is_archived: bool
    customer_type: CustomerType
    price_classification: PriceClassification
    price_list_id: Optional[uuid.UUID]
    payment_terms_days: Optional[int]
    on_hold: bool


class CustomerCrmResponse(BaseModel):
    id: uuid.UUID
    name: str
    is_archived: bool
    email: Optional[str] = None
    phone: Optional[str] = None
    vat_number: Optional[str] = None
    billing_address: Optional[str] = None
    customer_type: CustomerType
    price_classification: PriceClassification
    price_tier: str
    draft_quote_count: int = 0
    draft_sales_order_count: int = 0
    credit_limit: Optional[Decimal] = None
    on_hold: bool
    on_hold_reason: Optional[str] = None
    payment_terms_days: Optional[int] = None
    price_list_id: Optional[uuid.UUID] = None
    open_invoices_count: int
    open_invoices_zar: Decimal
    overdue_invoices_count: int
    overdue_invoices_zar: Decimal
    last_purchase_date: Optional[datetime.date] = None
    active_laybys_count: int
    active_laybys_zar: Decimal
    created_at: datetime.datetime
    updated_at: datetime.datetime
