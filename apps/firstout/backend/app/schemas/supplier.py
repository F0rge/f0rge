from __future__ import annotations

import datetime
import uuid

from typing import Optional

from pydantic import BaseModel, Field

from app.schemas.base import OrmModel, StrictModel


class SupplierOption(BaseModel):
    id: uuid.UUID
    name: str
    default_currency: str
    is_archived: bool


class SupplierCreate(BaseModel):
    name: str = Field(min_length=1)
    default_currency: Optional[str] = Field(default=None, max_length=3)
    vat_number: Optional[str] = Field(default=None, max_length=64)
    address: Optional[str] = None


class SupplierResponse(OrmModel):
    id: uuid.UUID
    name: str
    is_archived: bool
    default_currency: str
    vat_number: Optional[str] = None
    address: Optional[str] = None
    created_at: datetime.datetime
    updated_at: datetime.datetime


class SupplierUpdate(StrictModel):
    name: Optional[str] = Field(default=None, min_length=1)
    default_currency: Optional[str] = Field(default=None, pattern=r"^[A-Za-z]{3}$")
    vat_number: Optional[str] = Field(default=None, max_length=64)
    address: Optional[str] = None
