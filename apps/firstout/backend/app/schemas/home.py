from __future__ import annotations

import datetime
import uuid
from decimal import Decimal
from typing import Optional

from pydantic import BaseModel


from app.schemas.quantity import QuantityTotal


class HomeAttentionItem(BaseModel):
    kind: str
    title: str
    detail: str
    status: str
    href: str


class HomeRecentMovement(BaseModel):
    source: str
    title: str
    detail: str
    created_at: datetime.datetime


class HomeSummaryResponse(BaseModel):
    on_order_qty: QuantityTotal
    on_order_value_zar: Decimal
    on_hand_qty: QuantityTotal
    on_hand_value_zar: Decimal
    home_currency: str
    aged_stock_value_zar: Decimal
    open_laybys_count: int
    open_laybys_balance_zar: Decimal
    low_stock_count: int
    open_returns_count: int
    needs_attention: list[HomeAttentionItem]
    recent_movements: list[HomeRecentMovement]


class HomePerformanceMetrics(BaseModel):
    net_sales_zar: Decimal
    orders: int
    average_order_zar: Optional[Decimal]
    gross_margin_percent: Optional[Decimal]


class HomePerformanceDay(HomePerformanceMetrics):
    date: datetime.date


class HomePerformancePeriod(BaseModel):
    totals: HomePerformanceMetrics
    daily: list[HomePerformanceDay]


class HomePerformanceLocation(BaseModel):
    location_id: Optional[uuid.UUID]
    name: str
    net_sales_zar: Decimal
    previous_net_sales_zar: Decimal
    orders: int


class HomePerformanceCategoryLocation(BaseModel):
    location_id: Optional[uuid.UUID]
    sales_zar: Decimal


class HomePerformanceCategory(BaseModel):
    name: str
    sales_zar: Decimal
    locations: list[HomePerformanceCategoryLocation]


class HomeLowStockItem(BaseModel):
    sku_id: uuid.UUID
    our_ref: str
    name: str
    on_hand: QuantityTotal
    location_name: Optional[str]
    photo_version: Optional[str]


class HomeLowStockResponse(BaseModel):
    low_stock_count: int
    low_stock: list[HomeLowStockItem]


class HomePerformanceResponse(BaseModel):
    current: HomePerformancePeriod
    previous: HomePerformancePeriod
    locations: list[HomePerformanceLocation]
    categories: list[HomePerformanceCategory]
    low_stock_count: int
    low_stock: list[HomeLowStockItem]
    can_view_margin: bool
