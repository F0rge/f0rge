from __future__ import annotations

import uuid
from decimal import Decimal
from typing import Annotated, Literal, Optional, Union

from pydantic import (
    BaseModel,
    ConfigDict,
    Field,
    JsonValue,
    PlainSerializer,
    computed_field,
    model_validator,
)

from app.schemas.account import AccountResponse
from app.schemas.audit import AuditEventItem
from app.schemas.bill import BillListItem
from app.schemas.credit_note import CreditNoteResponse
from app.schemas.customer_crm import CustomerCrmResponse
from app.schemas.delivery import DeliveryListItem
from app.schemas.invoice import InvoiceListItem
from app.schemas.journal import JournalListItem
from app.schemas.layby import LaybyListItem
from app.schemas.location import LocationResponse
from app.schemas.payment import PaymentResponse
from app.schemas.pick import PickResponse
from app.schemas.price_list import PriceListResponse
from app.schemas.proforma import ProformaResponse
from app.schemas.purchase_order import PurchaseOrderListItem
from app.schemas.quantity import quantity_text
from app.schemas.quote import QuoteListItem
from app.schemas.records import (
    PurchaseHistoryRow,
    SalesHistoryRow,
    StockByBinRow,
    SupplierPriceRow,
)
from app.schemas.repeating_invoice import RepeatingInvoiceResponse
from app.schemas.role import RoleResponse
from app.schemas.sales_order import SalesOrderListItem
from app.schemas.stock_return import StockReturnListItem
from app.schemas.supplier import SupplierResponse
from app.schemas.transfer import TransferResponse
from app.schemas.user import UserResponse
from app.schemas.sku import SkuResponse

WorkspaceResource = Literal[
    "skus",
    "customers",
    "suppliers",
    "price-lists",
    "locations",
    "users",
    "roles",
    "accounts",
    "repeating-invoices",
    "proformas",
    "quotes",
    "payments",
    "bills",
    "invoices",
    "transfers",
    "picks",
    "deliveries",
    "inbound-orders",
    "purchase-orders",
    "sales-orders",
    "laybys",
    "returns",
    "credit-notes",
    "journals",
    "audit-events",
    "stock-by-bin",
    "sales-history",
    "purchase-history",
    "supplier-prices",
]
WorkspaceAction = Literal[
    "edit",
    "archive",
    "restore",
    "delete",
    "disable",
    "enable",
    "pause",
    "resume",
]


WorkspaceStockQuantity = Annotated[
    Decimal,
    PlainSerializer(quantity_text, return_type=str, when_used="json"),
]


class WorkspaceStockLocation(BaseModel):
    location_id: uuid.UUID
    location_name: str
    on_hand: WorkspaceStockQuantity


class WorkspaceCatalogueRow(BaseModel):
    id: uuid.UUID
    name: str
    our_ref: str
    category: Optional[str]
    subcategory: Optional[str]
    preferred_supplier_name: Optional[str]
    is_kit: bool
    retail_inc_vat: Optional[Decimal]
    on_hand: WorkspaceStockQuantity
    photo_version: Optional[str]


class WorkspaceSkuRow(SkuResponse):
    on_hand: WorkspaceStockQuantity
    # Same definition as the SKU overview's stock.held (crud/sku_stock_figures.py).
    held: WorkspaceStockQuantity
    # Same definition as reorder and the SKU overview (crud/sku_stock_figures.py).
    on_order: WorkspaceStockQuantity
    # Company availability (StockAvailability), never below zero.
    available: WorkspaceStockQuantity
    # The reorder list's stock condition (crud/reorder.py), whatever do_not_reorder says.
    below_reorder_min: bool
    stock_locations: list[WorkspaceStockLocation]


class WorkspacePriceListRow(PriceListResponse):
    """Price lists include their items by default. Summary queries return the count alone."""

    item_count: int


# Warehouse rows: the list endpoints' own response models plus values derived from them, so a
# workspace row never carries more than GET /transfers, /picks, /deliveries or /purchase-orders.
class WorkspaceTransferRow(TransferResponse):
    @computed_field
    @property
    def line_count(self) -> int:
        return len(self.lines)

    @computed_field
    @property
    def total_qty(self) -> WorkspaceStockQuantity:
        return sum((line.qty_dispatched for line in self.lines), Decimal(0))

    @computed_field
    @property
    def is_closed(self) -> bool:
        return self.status.value in {"received", "cancelled"}


def pick_item_label(
    number: str, kit_ref: Optional[str], kit_name: Optional[str], lines: list[tuple[str, str]]
) -> str:
    """What a pick is for: its kit, or its first line (ref, name) and how many more."""
    if kit_ref:
        return f"{kit_ref} — {kit_name}"
    if not lines:
        return number
    # A non-kit sales-order pick has one line; a till-invoice pick may have several.
    ref, name = min(lines, key=lambda line: line[0])
    more = f" +{len(lines) - 1} more" if len(lines) > 1 else ""
    return f"{ref} — {name}{more}"


class WorkspacePickRow(PickResponse):
    @computed_field
    @property
    def is_closed(self) -> bool:
        # Staged is a pick's last step (picks.py _mark_staged); cancelled ends it too.
        return self.status.value in {"staged", "cancelled"}

    @computed_field
    @property
    def item_label(self) -> str:
        return pick_item_label(
            self.number,
            self.kit_sku_our_ref,
            self.kit_sku_name,
            [(line.sku_our_ref, line.sku_name) for line in self.lines],
        )


class WorkspaceDeliveryRow(DeliveryListItem):
    @computed_field
    @property
    def is_closed(self) -> bool:
        return self.status.value in {"delivered", "cancelled"}

    @computed_field
    @property
    def source_number(self) -> Optional[str]:
        return {
            "invoice": self.invoice_number,
            "layby": self.layby_number,
            "sales_order": self.so_number,
        }.get(self.source_type.value)


class WorkspaceInboundOrderRow(PurchaseOrderListItem):
    @computed_field
    @property
    def is_received(self) -> bool:
        return self.status == "received"


WorkspaceRow = Union[
    WorkspaceSkuRow,
    WorkspaceCatalogueRow,
    CustomerCrmResponse,
    SupplierResponse,
    WorkspacePriceListRow,
    LocationResponse,
    UserResponse,
    RoleResponse,
    AccountResponse,
    RepeatingInvoiceResponse,
    ProformaResponse,
    QuoteListItem,
    PaymentResponse,
    BillListItem,
    InvoiceListItem,
    WorkspaceTransferRow,
    WorkspacePickRow,
    WorkspaceDeliveryRow,
    WorkspaceInboundOrderRow,
    SalesOrderListItem,
    LaybyListItem,
    StockReturnListItem,
    CreditNoteResponse,
    JournalListItem,
    AuditEventItem,
    StockByBinRow,
    SalesHistoryRow,
    PurchaseHistoryRow,
    SupplierPriceRow,
]


class WorkspaceFilter(BaseModel):
    model_config = ConfigDict(extra="forbid")
    field: str = Field(min_length=1, max_length=64)
    operator: Literal["eq", "ne", "contains", "gt", "gte", "lt", "lte", "empty", "not_empty"]
    value: Union[str, int, float, bool, None] = None


class WorkspaceSort(BaseModel):
    model_config = ConfigDict(extra="forbid")
    field: str = Field(min_length=1, max_length=64)
    direction: Literal["asc", "desc"] = "asc"


class WorkspaceQuery(BaseModel):
    model_config = ConfigDict(extra="forbid")
    q: str = Field(default="", max_length=256)
    lifecycle: Literal["active", "archived", "all"] = "active"
    match: Literal["all", "any"] = "all"
    filters: list[WorkspaceFilter] = Field(default_factory=list, max_length=20)
    sort: Optional[WorkspaceSort] = None
    limit: int = Field(default=25, ge=1, le=100)
    offset: int = Field(default=0, ge=0)
    projection: Optional[Literal["catalogue"]] = Field(
        default=None, description="For SKUs, opt into the staff catalogue's compact row."
    )
    # ponytail: True keeps a frontend that reads ``items`` from this row correct, at the old cost;
    # drop the flag and the items once none is left.
    include_items: bool = Field(
        default=True,
        description="For price lists, set to false to return an empty items array and the item count. "
        "GET /price-lists/{id} returns the prices.",
    )


class WorkspaceCounts(BaseModel):
    active: int
    archived: int


class WorkspaceQueryResponse(BaseModel):
    items: list[WorkspaceRow]
    total: int
    counts: WorkspaceCounts
    revisions: dict[str, str]
    selection_token: Optional[str]
    selection_ids: list[uuid.UUID]
    selection_count: int
    bulk_available: bool


class WorkspacePreflight(BaseModel):
    model_config = ConfigDict(extra="forbid")
    action: WorkspaceAction
    ids: list[uuid.UUID] = Field(default_factory=list, max_length=500)
    selection_token: Optional[str] = Field(default=None, max_length=131072)
    excluded_ids: list[uuid.UUID] = Field(default_factory=list, max_length=500)
    revisions: dict[str, str] = Field(default_factory=dict)
    patch: dict[str, JsonValue] = Field(default_factory=dict)

    @model_validator(mode="after")
    def selection_is_unambiguous(self):
        if bool(self.ids) == bool(self.selection_token):
            raise ValueError("Choose explicit record IDs or an all-matching selection")
        if self.excluded_ids and not self.selection_token:
            raise ValueError("Exclusions require an all-matching selection")
        if self.action != "edit" and self.patch:
            raise ValueError("Only editing accepts field changes")
        if self.action == "edit" and not self.patch:
            raise ValueError("Choose at least one field to change")
        return self


class WorkspaceDependency(BaseModel):
    id: uuid.UUID
    label: str


class WorkspaceEligible(BaseModel):
    id: uuid.UUID
    label: str
    warnings: list[str] = Field(default_factory=list)
    dependencies: list[WorkspaceDependency] = Field(default_factory=list)


class WorkspaceBlocked(WorkspaceEligible):
    reason: str


class WorkspacePreflightResponse(BaseModel):
    preflight_token: str
    eligible: list[WorkspaceEligible]
    blocked: list[WorkspaceBlocked]
    eligible_count: int
    blocked_count: int


class WorkspaceExecute(BaseModel):
    model_config = ConfigDict(extra="forbid")
    preflight_token: str = Field(min_length=1, max_length=262144)
    request_id: uuid.UUID


class WorkspaceExecuteResponse(BaseModel):
    request_id: uuid.UUID
    succeeded: list[uuid.UUID]
    failed: list[WorkspaceBlocked]
    replayed: bool
