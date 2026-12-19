from __future__ import annotations

import uuid
from decimal import Decimal
from typing import Annotated, Optional

from pydantic import BaseModel, Field, computed_field

from app.schemas.purchase_order import PurchaseOrderResponse


from app.schemas.quantity import QuantityTotal, quantity_text


class ReorderItemResponse(BaseModel):
    sku_id: uuid.UUID
    our_ref: str
    name: str
    reorder_min: int
    # The level a reorder brings stock back to; None reorders up to reorder_min.
    order_up_to: Optional[int] = None
    on_hand: QuantityTotal
    on_order: QuantityTotal
    # (order_up_to or reorder_min) - on_hand - on_order.
    need_qty: QuantityTotal
    # need_qty rounded up to the preferred supplier's pack_multiple, then raised to its
    # min_order_qty; equal to need_qty without a price row. Draft purchase orders use it.
    suggested_qty: QuantityTotal
    # From the SKU's price row for its preferred supplier; None without one.
    min_order_qty: Optional[int] = None
    pack_multiple: Optional[int] = None
    preferred_supplier_id: Optional[uuid.UUID] = None
    preferred_supplier_name: Optional[str] = None
    requires_factory_unit_amount: bool
    last_landed_cost_zar: Optional[Decimal] = None

    @computed_field
    @property
    def suggestion_note(self) -> Optional[str]:
        """Why suggested_qty differs from need_qty; None when it does not."""
        if self.suggested_qty == self.need_qty:
            return None
        reasons = []
        if self.min_order_qty and self.min_order_qty > 1:
            reasons.append(f"minimum order {self.min_order_qty}")
        if self.pack_multiple and self.pack_multiple > 1:
            reasons.append(f"packs of {self.pack_multiple}")
        why = f" ({', '.join(reasons)})" if reasons else ""
        need, suggested = quantity_text(self.need_qty), quantity_text(self.suggested_qty)
        return f"Needs {need}, rounded to {suggested}{why}"


class ReorderFactoryUnitAmount(BaseModel):
    supplier_id: uuid.UUID
    amount: Annotated[Decimal, Field(gt=0, max_digits=18, decimal_places=4)]


class ReorderDraftPoCreate(BaseModel):
    sku_ids: list[uuid.UUID] = Field(min_length=1)
    factory_unit_amounts: dict[uuid.UUID, ReorderFactoryUnitAmount] = Field(default_factory=dict)


class ReorderDraftPoResponse(BaseModel):
    purchase_orders: list[PurchaseOrderResponse]
