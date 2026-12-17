from __future__ import annotations

import uuid
from datetime import datetime, timedelta, timezone
from typing import Literal, Optional

from pydantic import BaseModel, ConfigDict, Field, field_validator


class OpsMadeToOrderOfferResponse(BaseModel):
    id: uuid.UUID
    capacity: int = Field(ge=0)
    min_lead_time_days: int = Field(ge=1)
    max_lead_time_days: int = Field(ge=1)
    expires_at: datetime


class OpsCatalogueDimensions(BaseModel):
    width: Optional[float]
    depth: Optional[float]
    height: Optional[float]
    diameter: Optional[float]


class OpsProductResponse(BaseModel):
    source_sku_id: uuid.UUID
    sku: str
    name: str
    price_minor_zar: int
    available_quantity: int
    revision: str
    observed_at: datetime
    product_group_id: Optional[uuid.UUID] = None
    product_title: Optional[str] = None
    options: dict[str, str] = Field(default_factory=dict)
    acknowledged_commitment_ids: list[str]
    made_to_order_offer: Optional[OpsMadeToOrderOfferResponse] = None
    photo_token: Optional[str] = None
    shop_category: Optional[str] = None
    # The shop shelf: sub-category name, else top-level category name. Sent only with
    # include_shop_subcategory and only on rows that carry shop_category.
    shop_subcategory: Optional[str] = Field(default=None, min_length=1, max_length=64)
    dimensions_cm: Optional[OpsCatalogueDimensions] = None
    piece_count: Optional[int] = None
    gallery_photo_tokens: Optional[list[str]] = None
    setting_photo_token: Optional[str] = None
    detail_photo_token: Optional[str] = None
    second_detail_photo_token: Optional[str] = None
    # Lowercase #rrggbb finish colour, or null. Sent only when the request opts in.
    swatch_hex: Optional[str] = None
    # The SKU's selling rule: quantities are multiples of sell_multiple, at least
    # min_quantity. Sent only when the request opts in (include_sell_rules).
    sell_multiple: Optional[int] = None
    min_quantity: Optional[int] = None


class OpsProductsResponse(BaseModel):
    company_id: uuid.UUID
    products: list[OpsProductResponse]
    curated_catalogue: Optional[bool] = None


class StorefrontCheckoutSafetyResponse(BaseModel):
    """Shop sync treats a non-OK response as checkout paused. Always allow."""

    checkout_allowed: bool
    reason: Optional[str] = None
    paid_recovery_retained: Literal[True] = True


class StorefrontStockRequest(BaseModel):
    """How many shoppers asked to hear when one product is back. Never who they are."""

    model_config = ConfigDict(extra="forbid")

    source_sku_id: uuid.UUID
    waiting: int = Field(ge=1, le=1_000_000)
    oldest_at: datetime

    @field_validator("oldest_at")
    @classmethod
    def _plausible(cls, value: datetime) -> datetime:
        """Home turns it into a shop day, so a date it cannot convert must not be stored."""
        if value.tzinfo is None:
            value = value.replace(tzinfo=timezone.utc)
        # The shop's clock may run a little ahead.
        latest = datetime.now(timezone.utc) + timedelta(hours=1)
        if not datetime(2020, 1, 1, tzinfo=timezone.utc) <= value <= latest:
            raise ValueError("oldest_at must be between 2020 and now")
        return value.astimezone(timezone.utc)


class StorefrontStockRequestsUpdate(BaseModel):
    """Every product shoppers are waiting for right now. Replaces the previous report."""

    model_config = ConfigDict(extra="forbid")

    items: list[StorefrontStockRequest] = Field(max_length=5000)

    @field_validator("items")
    @classmethod
    def _each_product_once(
        cls, items: list[StorefrontStockRequest]
    ) -> list[StorefrontStockRequest]:
        if len({item.source_sku_id for item in items}) != len(items):
            raise ValueError("Each product can be reported once")
        return items


class StorefrontStockRequestsResponse(BaseModel):
    products: int
