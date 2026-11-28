from __future__ import annotations

import datetime
import uuid
from decimal import Decimal
from typing import Literal, Optional

from pydantic import BaseModel, ConfigDict, Field

from app.models.sales_order import SalesOrderStatus


class SalesOrderLineCreate(BaseModel):
    sku_id: uuid.UUID
    qty: int = Field(gt=0)
    notes: Optional[str] = None


class SalesOrderCreate(BaseModel):
    customer_id: uuid.UUID
    lines: list[SalesOrderLineCreate] = Field(min_length=1)
    notes: Optional[str] = None


class SalesOrderPaymentCreate(BaseModel):
    amount: Decimal = Field(gt=0)
    tender: Literal["cash", "eft"]


class SalesOrderConfirm(BaseModel):
    location_id: Optional[uuid.UUID] = None
    hold_stock: bool = False
    deposit: Optional[SalesOrderPaymentCreate] = None


class SalesOrderLineResponse(BaseModel):
    id: uuid.UUID
    sku_id: uuid.UUID
    our_ref: str
    name: str
    qty: int
    unit_ex_vat: Decimal
    # Line discount %. None on lines stored before it was kept: their unit is already net.
    discount_percent: Optional[Decimal] = None
    description: str
    notes: Optional[str]
    price_warning: Optional[str] = None
    # Computed on read. Not stored, and not printed on the customer PDF.
    suspect_price_warning: Optional[str] = None
    held_qty: int
    hold_location_id: Optional[uuid.UUID]

    model_config = ConfigDict(from_attributes=True)


class SalesOrderPaymentResponse(BaseModel):
    id: uuid.UUID
    amount: Decimal
    tender: str
    paid_on: datetime.date

    model_config = ConfigDict(from_attributes=True)


class SalesOrderListItem(BaseModel):
    is_archive: bool = False
    source_amounts_known: bool = True
    source_currency_known: bool = True
    id: uuid.UUID
    so_number: str
    customer_id: uuid.UUID
    customer_name: str
    quote_id: Optional[uuid.UUID]
    location_id: Optional[uuid.UUID]
    location_name: Optional[str]
    invoice_id: Optional[uuid.UUID]
    hold_stock: bool
    awaiting_stock: bool
    status: SalesOrderStatus
    subtotal_ex_vat: Decimal
    vat_amount: Decimal
    total_inc_vat: Decimal
    amount_paid: Decimal
    balance: Decimal
    notes: Optional[str]
    items_label: str
    created_at: datetime.datetime
    updated_at: datetime.datetime

    model_config = ConfigDict(from_attributes=True)


class SalesOrderResponse(BaseModel):
    is_archive: bool = False
    source_amounts_known: bool = True
    source_currency_known: bool = True
    id: uuid.UUID
    so_number: str
    customer_id: uuid.UUID
    customer_name: str
    quote_id: Optional[uuid.UUID]
    location_id: Optional[uuid.UUID]
    location_name: Optional[str]
    invoice_id: Optional[uuid.UUID]
    # The tax invoice's number once the order is invoiced.
    invoice_number: Optional[str] = None
    # Storefront orders only: the handoff's status (pending, processing, stock_conflict,
    # imported or failed). Staff may cancel none of them and invoice only an imported one.
    storefront_handoff_status: Optional[
        Literal["pending", "processing", "stock_conflict", "imported", "failed"]
    ] = None
    hold_stock: bool
    awaiting_stock: bool
    status: SalesOrderStatus
    subtotal_ex_vat: Decimal
    vat_amount: Decimal
    total_inc_vat: Decimal
    # The rate the amounts use (0.15 is 15%), stored with the document (ADR 0003).
    vat_rate: Decimal
    amount_paid: Decimal
    balance: Decimal
    notes: Optional[str]
    prices_include_vat: bool
    lines: list[SalesOrderLineResponse]
    payments: list[SalesOrderPaymentResponse]
    created_at: datetime.datetime
    updated_at: datetime.datetime

    model_config = ConfigDict(from_attributes=True)
