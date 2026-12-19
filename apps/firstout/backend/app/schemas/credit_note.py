from __future__ import annotations

import datetime
import uuid
from decimal import Decimal
from typing import Optional

from pydantic import BaseModel

from app.schemas.base import OrmModel


class CreditNoteCreate(BaseModel):
    invoice_id: uuid.UUID
    reason: Optional[str] = None


class CreditNoteResponse(OrmModel):
    id: uuid.UUID
    credit_note_number: str
    invoice_id: uuid.UUID
    invoice_number: str
    customer_email: Optional[str] = None
    reason: Optional[str]
    issue_date: datetime.date
    subtotal_ex_vat: Decimal
    vat_amount: Decimal
    total_inc_vat: Decimal
    # The rate the amounts use (0.15 is 15%), stored with the document (ADR 0003).
    vat_rate: Decimal
    created_at: datetime.datetime
    updated_at: datetime.datetime
