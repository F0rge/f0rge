from __future__ import annotations

import datetime
import uuid

from pydantic import BaseModel

from app.schemas.base import OrmModel


class ProformaOption(BaseModel):
    id: uuid.UUID
    supplier_id: uuid.UUID
    invoice_number: str
    invoice_date: datetime.date
    is_archived: bool


class ProformaResponse(OrmModel):
    id: uuid.UUID
    supplier_id: uuid.UUID
    supplier_name: str
    invoice_number: str
    invoice_date: datetime.date
    currency: str
    is_archived: bool = False
    pdf_storage_key: str
    created_at: datetime.datetime
    updated_at: datetime.datetime
