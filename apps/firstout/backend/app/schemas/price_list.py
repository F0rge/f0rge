from __future__ import annotations

import datetime
import uuid
from decimal import Decimal

from pydantic import BaseModel, Field, computed_field

from app.services.pricing import is_cin7_generated_price_list


class PriceListItemResponse(BaseModel):
    sku_id: uuid.UUID
    our_ref: str
    unit_ex_vat: Decimal
    # True when this list price is strictly under the SKU's on-hand average cost.
    below_average_cost: bool = False


class _NamedPriceList(BaseModel):
    id: uuid.UUID
    name: str

    @computed_field
    @property
    def is_cin7_generated(self) -> bool:
        """An imported Cin7 list: pricing skips it and uses the customer's classification."""
        return is_cin7_generated_price_list(self.name)


class PriceListResponse(_NamedPriceList):
    is_archived: bool = False
    till_require_listed_price: bool = False
    items: list[PriceListItemResponse]
    created_at: datetime.datetime
    updated_at: datetime.datetime


class PriceListOption(_NamedPriceList):
    """An active list without its prices: enough to pick or name it."""

    till_require_listed_price: bool


class PriceListCreate(BaseModel):
    name: str = Field(min_length=1)
    till_require_listed_price: bool = False


class PriceListUpdate(BaseModel):
    name: str = Field(min_length=1)
    till_require_listed_price: bool | None = None


class PriceListItemUpsert(BaseModel):
    sku_id: uuid.UUID
    unit_ex_vat: Decimal = Field(gt=0)
