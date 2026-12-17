"""Home page widgets: one response per widget, and each person's saved page."""

from __future__ import annotations

import datetime
import uuid
from decimal import Decimal
from typing import Literal, Optional

from pydantic import BaseModel, ConfigDict, Field, field_validator

from app.schemas.quantity import QuantityTotal

HomeWidgetKey = Literal[
    "to-order",
    "running-low",
    "arriving",
    "sales",
    "categories",
    "locations",
    "best-sellers",
    "orders",
    "stock-age",
    "owed",
    "bills",
    "cash",
]
HomeWidgetSize = Literal["s", "m", "l"]


class HomeLayoutWidget(BaseModel):
    model_config = ConfigDict(extra="forbid")

    key: HomeWidgetKey
    size: HomeWidgetSize


class HomeRunningLowRule(BaseModel):
    """Which products count as running low. Every business sets its own."""

    model_config = ConfigDict(extra="forbid")

    max_on_hand: int = Field(default=2, ge=0, le=99)
    days: Literal[30, 60, 90, 180] = 60
    include_do_not_reorder: bool = False


class HomeLayout(BaseModel):
    """One person's Home page. ``widgets`` is null until they change it (the default page)."""

    model_config = ConfigDict(extra="forbid")

    widgets: Optional[list[HomeLayoutWidget]] = Field(default=None, max_length=12)
    running_low: HomeRunningLowRule = Field(default_factory=HomeRunningLowRule)

    @field_validator("widgets")
    @classmethod
    def _each_widget_once(
        cls, widgets: Optional[list[HomeLayoutWidget]]
    ) -> Optional[list[HomeLayoutWidget]]:
        if widgets is not None and len({w.key for w in widgets}) != len(widgets):
            raise ValueError("Each widget can be on the page once")
        return widgets


class HomeNeedsOrderingDocument(BaseModel):
    id: uuid.UUID
    kind: Literal["sales_order", "layby"]
    number: str
    customer_name: str
    # Units of this product on the document that are not held for the customer.
    qty: QuantityTotal
    amount_paid: Decimal
    total_inc_vat: Decimal
    days_waiting: int


class HomeNeedsOrderingItem(BaseModel):
    sku_id: uuid.UUID
    our_ref: str
    name: str
    photo_version: Optional[str]
    supplier_name: Optional[str]
    on_hand: QuantityTotal
    on_order: QuantityTotal
    # Sold on open orders and laybys without stock held for them.
    sold_qty: QuantityTotal
    # How much of sold_qty on hand and on order already cover.
    covered_qty: QuantityTotal
    to_order_qty: QuantityTotal
    # This product's share, by line value, of what customers have paid on those documents.
    deposits_zar: Decimal
    shoppers_waiting: int
    oldest_wait_days: int
    documents: list[HomeNeedsOrderingDocument]


class HomeNeedsOrderingResponse(BaseModel):
    items: list[HomeNeedsOrderingItem]
    # When the shop last reported who is waiting; null when no shop is connected.
    shoppers_as_of: Optional[datetime.datetime]


class HomeRunningLowItem(BaseModel):
    sku_id: uuid.UUID
    our_ref: str
    name: str
    photo_version: Optional[str]
    supplier_name: Optional[str]
    on_hand: QuantityTotal
    on_order: QuantityTotal
    sold_qty: QuantityTotal
    # On hand at the rate of sale in the period, in whole days.
    days_left: int
    lead_time_days: int
    # True when the product has no lead time and the usual one stands in.
    lead_time_is_default: bool


class HomeRunningLowResponse(BaseModel):
    items: list[HomeRunningLowItem]


class HomeBestSeller(BaseModel):
    sku_id: uuid.UUID
    our_ref: str
    name: str
    photo_version: Optional[str]
    qty: QuantityTotal
    net_zar: Decimal
    previous_net_zar: Decimal


class HomeBestSellersResponse(BaseModel):
    items: list[HomeBestSeller]


HomeOrderStageKey = Literal["awaiting_stock", "ready", "packed", "on_the_way"]


class HomeOrderStage(BaseModel):
    stage: HomeOrderStageKey
    count: int
    value_zar: Decimal
    oldest_days: Optional[int]


class HomeOrderInProgress(BaseModel):
    id: uuid.UUID
    number: str
    customer_name: str
    stage: HomeOrderStageKey
    value_zar: Decimal
    days: int


class HomeOrdersInProgressResponse(BaseModel):
    stages: list[HomeOrderStage]
    items: list[HomeOrderInProgress]


class HomeArrivingWeek(BaseModel):
    week_start: datetime.date
    units: QuantityTotal


class HomeArrivingOrder(BaseModel):
    id: uuid.UUID
    po_number: str
    supplier_name: str
    status: str
    units: QuantityTotal
    # Order date plus the product's lead time, for the last product to arrive.
    expected_on: Optional[datetime.date]
    late_days: int


class HomeArrivingResponse(BaseModel):
    late_units: QuantityTotal
    # This week and the next seven.
    weeks: list[HomeArrivingWeek]
    later_units: QuantityTotal
    unknown_units: QuantityTotal
    items: list[HomeArrivingOrder]


class HomeStockAgeCategory(BaseModel):
    category: str
    # On hand 0 to 60, 61 to 120, 121 to 180 and over 180 days since it last arrived.
    units: list[QuantityTotal] = Field(min_length=4, max_length=4)
    # Null without stock.cost.view.
    cost_zar: Optional[list[Decimal]] = Field(min_length=4, max_length=4)


class HomeStockAgeResponse(BaseModel):
    items: list[HomeStockAgeCategory]


class HomeOwedBucket(BaseModel):
    key: Literal["not_due", "1_30", "31_60", "61_plus"]
    zar: Decimal
    count: int


class HomeOwedCustomer(BaseModel):
    id: uuid.UUID
    customer_name: str
    owed_zar: Decimal
    overdue_zar: Decimal
    oldest_days: int


class HomeOwedResponse(BaseModel):
    buckets: list[HomeOwedBucket]
    items: list[HomeOwedCustomer]


class HomeBillsWeek(BaseModel):
    week_start: datetime.date
    zar: Decimal
    count: int


class HomeBillToPay(BaseModel):
    id: uuid.UUID
    bill_number: str
    supplier_name: str
    due_date: datetime.date
    balance_zar: Decimal
    overdue_days: int


class HomeBillsResponse(BaseModel):
    overdue_zar: Decimal
    overdue_count: int
    # This week and the next seven.
    weeks: list[HomeBillsWeek]
    later_zar: Decimal
    items: list[HomeBillToPay]


class HomeCashWeek(BaseModel):
    week_start: datetime.date
    in_zar: Decimal
    out_zar: Decimal


class HomeCashResponse(BaseModel):
    # Twelve weeks, this one last and part-way.
    weeks: list[HomeCashWeek]
