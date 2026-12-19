from __future__ import annotations

import datetime
import uuid
from typing import Optional

from pydantic import BaseModel, ConfigDict, Field, computed_field, model_validator

from app.models.pick import PICK_COMMITMENT_STATUSES, PickSourceType, PickStatus


from app.schemas.quantity import Quantity


class PickPreviewRequest(BaseModel):
    sku_id: uuid.UUID
    qty: int = Field(gt=0)


class PickCreate(BaseModel):
    sku_id: Optional[uuid.UUID] = None
    qty: Optional[int] = Field(default=None, gt=0)
    customer_id: Optional[uuid.UUID] = None
    invoice_id: Optional[uuid.UUID] = None
    layby_id: Optional[uuid.UUID] = None
    sales_order_line_id: Optional[uuid.UUID] = None

    @model_validator(mode="after")
    def validate_origin(self) -> "PickCreate":
        has_till = self.sku_id is not None
        has_invoice = self.invoice_id is not None
        has_layby = self.layby_id is not None
        has_so = self.sales_order_line_id is not None
        if has_till + has_invoice + has_layby + has_so != 1:
            raise ValueError("Provide sku_id, invoice_id, layby_id, or sales_order_line_id")
        if has_till and self.qty is None:
            raise ValueError("qty is required for a till-origin pick")
        if not has_till and self.qty is not None:
            raise ValueError("qty is only valid with sku_id")
        return self


class PickAllocationUpdate(BaseModel):
    location_id: uuid.UUID
    qty: int = Field(gt=0)


class PickLineUpdate(BaseModel):
    sku_id: uuid.UUID
    allocations: list[PickAllocationUpdate] = Field(default_factory=list)


class PickUpdate(BaseModel):
    lines: list[PickLineUpdate] = Field(min_length=1)


class PickConfirm(BaseModel):
    confirm_split: bool = False


class PickComplete(BaseModel):
    staging_location_id: Optional[uuid.UUID] = None
    collect_from_showroom: bool = False


class PickAllocationResponse(BaseModel):
    location_id: uuid.UUID
    location_name: str
    qty: int
    on_hand: Quantity = 0

    model_config = ConfigDict(from_attributes=True)


class PickLineResponse(BaseModel):
    sku_id: uuid.UUID
    sku_our_ref: str
    sku_name: str
    qty_needed: int
    qty_allocated: int
    qty_short: int
    allocations: list[PickAllocationResponse] = Field(default_factory=list)

    model_config = ConfigDict(from_attributes=True)


class DefaultAllocation(BaseModel):
    location_id: uuid.UUID
    location_name: str
    qty: int


class DefaultLineAllocations(BaseModel):
    sku_id: uuid.UUID
    allocations: list[DefaultAllocation] = Field(default_factory=list)


class PickDefaultAllocationsResponse(BaseModel):
    lines: list[DefaultLineAllocations] = Field(default_factory=list)


class PickPreviewResponse(BaseModel):
    kit_sku_id: uuid.UUID
    kit_qty: int
    needs_confirm: bool
    lines: list[PickLineResponse] = Field(default_factory=list)

    @computed_field
    @property
    def has_short_line(self) -> bool:
        """Any line's qty_short is above zero: there is not enough stock for this quantity."""
        return any(line.qty_short > 0 for line in self.lines)


class PickResponse(BaseModel):
    id: uuid.UUID
    number: str
    source_type: PickSourceType
    source_id: Optional[uuid.UUID]
    kit_sku_id: Optional[uuid.UUID]
    kit_sku_our_ref: Optional[str]
    kit_sku_name: Optional[str]
    kit_qty: Optional[int]
    sales_order_line_id: Optional[uuid.UUID] = None
    status: PickStatus
    staging_location_id: Optional[uuid.UUID]
    customer_id: Optional[uuid.UUID]
    customer_name: Optional[str]
    invoice_id: Optional[uuid.UUID]
    needs_confirm: bool
    lines: list[PickLineResponse] = Field(default_factory=list)
    created_at: datetime.datetime
    updated_at: datetime.datetime

    model_config = ConfigDict(from_attributes=True)

    # What the pick is for, as staff read it: the kit, or the first line of a pick that has
    # no kit. Blank (0 for qty) when it has neither.
    @property
    def _first_line(self) -> Optional[PickLineResponse]:
        return self.lines[0] if self.lines else None

    @computed_field
    @property
    def pick_number(self) -> str:
        return self.number

    @computed_field
    @property
    def sku_id(self) -> str:
        sku_id = self.kit_sku_id or (self._first_line and self._first_line.sku_id)
        return str(sku_id) if sku_id else ""

    @computed_field
    @property
    def sku_our_ref(self) -> str:
        return self.kit_sku_our_ref or (self._first_line.sku_our_ref if self._first_line else "")

    @computed_field
    @property
    def sku_name(self) -> str:
        return self.kit_sku_name or (self._first_line.sku_name if self._first_line else "")

    @computed_field
    @property
    def qty(self) -> int:
        return self.kit_qty or (self._first_line.qty_needed if self._first_line else 0)

    @computed_field
    @property
    def listed_allocations_short(self) -> bool:
        """The allocations listed on some line add up to less than it needs.

        Archived locations are not listed, so stock allocated from one counts as short here,
        while that line's qty_short still counts it as allocated and confirming is not refused.
        """
        return any(
            sum(cell.qty for cell in line.allocations) < line.qty_needed for line in self.lines
        )

    @computed_field
    @property
    def is_till_commitment(self) -> bool:
        """A confirmed till kit pick that no sale has used yet: the till can resume it."""
        return (
            self.source_type == PickSourceType.TILL
            and self.kit_sku_id is not None
            and (self.kit_qty or 0) > 0
            and self.status in PICK_COMMITMENT_STATUSES
            and self.invoice_id is None
        )
