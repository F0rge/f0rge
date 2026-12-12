from __future__ import annotations

import datetime
import uuid
from decimal import Decimal
from typing import Annotated, Optional

from pydantic import BaseModel, ConfigDict, Field, StringConstraints

from app.schemas.invoice import InvoiceResponse


class RepeatingInvoiceLineCreate(BaseModel):
    description: Annotated[
        str, StringConstraints(strip_whitespace=True, min_length=1, max_length=512)
    ]
    qty: int = Field(gt=0)
    unit_ex_vat: Decimal = Field(gt=0, max_digits=14, decimal_places=2)


class RepeatingInvoiceCreate(BaseModel):
    customer_id: uuid.UUID
    name: Optional[str] = Field(default=None, max_length=255)
    day_of_month: int = Field(ge=1, le=28)
    next_date: datetime.date
    end_date: Optional[datetime.date] = None
    lines: list[RepeatingInvoiceLineCreate] = Field(min_length=1)


class RepeatingInvoiceUpdate(BaseModel):
    customer_id: Optional[uuid.UUID] = None
    name: Optional[str] = Field(default=None, max_length=255)
    day_of_month: Optional[int] = Field(default=None, ge=1, le=28)
    next_date: Optional[datetime.date] = None
    end_date: Optional[datetime.date] = None
    lines: Optional[list[RepeatingInvoiceLineCreate]] = Field(default=None, min_length=1)
    is_active: Optional[bool] = None


class RepeatingInvoiceLineResponse(BaseModel):
    id: uuid.UUID
    description: str
    qty: int
    unit_ex_vat: Decimal
    sort_order: int

    model_config = ConfigDict(from_attributes=True)


class RepeatingInvoiceResponse(BaseModel):
    id: uuid.UUID
    customer_id: uuid.UUID
    customer_name: Optional[str] = Field(default=None, max_length=255)
    name: Optional[str]
    day_of_month: int
    next_date: datetime.date
    end_date: Optional[datetime.date]
    is_ended: bool
    has_issued: Optional[bool]
    periods_due: int
    run_issue_date: datetime.date
    is_active: bool
    created_by: Optional[uuid.UUID]
    lines: list[RepeatingInvoiceLineResponse]
    created_at: datetime.datetime
    updated_at: datetime.datetime

    model_config = ConfigDict(from_attributes=True)


class RepeatingInvoiceRun(BaseModel):
    expected_next_date: datetime.date


class RepeatingInvoiceRunResponse(BaseModel):
    schedule: RepeatingInvoiceResponse
    invoice: InvoiceResponse
