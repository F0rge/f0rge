from __future__ import annotations

import uuid
from dataclasses import dataclass
from decimal import ROUND_HALF_UP, Decimal
from typing import Optional

from sqlalchemy.ext.asyncio import AsyncSession

from app.crud.location_bin import BinStockCRUD
from app.crud.purchase_order import LocationStockCRUD
from app.models.inventory import LocationStock
from app.models.location_bin import BinStock
from app.models.unit_cost_audit import UnitCostAuditSource
from app.services.cost_audit import CostAuditService
from app.services.location_bins import LocationBinService
from app.services.quantities import exact_quantity
from app.services.vat import CENT
from f0rge_core.exceptions import ConflictError, ValidationError


@dataclass(frozen=True)
class StockCost:
    """Quantity of stock at one unit cost: what a movement took off the shelf, or a held line.

    Cost of goods is ``total_zar``, rounded once half-up to the cent, so a hold, its release,
    its completion and a later return all book the same number for the same stock.
    """

    qty: Decimal
    unit_cost_zar: Optional[Decimal]

    @property
    def total_zar(self) -> Decimal:
        if self.unit_cost_zar is None:
            raise ValidationError("unit cost required")
        return (self.unit_cost_zar * self.qty).quantize(CENT, rounding=ROUND_HALF_UP)


class StockMovementService:
    def __init__(self, db: AsyncSession) -> None:
        self.db = db
        self.location_stock_crud = LocationStockCRUD(db)
        self.bin_stock_crud = BinStockCRUD(db)
        self.bins = LocationBinService(db)
        self.cost_audit = CostAuditService(db)

    async def _apply_bin_qty_delta(
        self,
        sku_id: uuid.UUID,
        location_id: uuid.UUID,
        qty_delta: Decimal,
        bin_id: Optional[uuid.UUID],
        loc_stock: Optional[LocationStock],
    ) -> LocationStock:
        incoming = qty_delta > 0
        if not incoming and bin_id is None:
            await self._take_from_location_bins(sku_id, location_id, -qty_delta)
        else:
            loc_bin = await self.bins.resolve_for_movement(
                location_id,
                bin_id,
                incoming=incoming,
            )
            bin_stock = await self.bin_stock_crud.get_by_sku_and_bin(sku_id, loc_bin.id)
            if bin_stock is None:
                if not incoming:
                    raise ConflictError("Insufficient on-hand quantity")
                bin_stock = BinStock(sku_id=sku_id, bin_id=loc_bin.id, on_hand=0)
                self.bin_stock_crud.add(bin_stock)

            new_bin_qty = exact_quantity(bin_stock.on_hand + qty_delta)
            if new_bin_qty < 0:
                raise ConflictError("Insufficient on-hand quantity")
            bin_stock.on_hand = new_bin_qty

        if loc_stock is None:
            loc_stock = LocationStock(sku_id=sku_id, location_id=location_id, on_hand=0)
            self.location_stock_crud.add(loc_stock)
        await self.bin_stock_crud.flush()
        loc_stock.on_hand = exact_quantity(
            await self.bin_stock_crud.sum_on_hand_for_sku_location(sku_id, location_id)
        )
        return loc_stock

    async def _take_from_location_bins(
        self, sku_id: uuid.UUID, location_id: uuid.UUID, qty: Decimal
    ) -> None:
        # The caller locks this SKU and location before reading its bins. Stock
        # in archived bins still belongs to the location's on-hand balance.
        bins = await self.bin_stock_crud.list_for_outgoing(sku_id, location_id)
        if sum(row.on_hand for row in bins) < qty:
            raise ConflictError("Insufficient on-hand quantity")

        remaining = qty
        for row in bins:
            taken = min(row.on_hand, remaining)
            row.on_hand -= taken
            remaining -= taken
            if remaining == 0:
                break

    async def apply_incoming_qty(
        self,
        sku_id: uuid.UUID,
        location_id: uuid.UUID,
        qty: Decimal,
        unit_cost_zar: Optional[Decimal],
        user_id: uuid.UUID,
        source: UnitCostAuditSource,
        note: str,
        bin_id: Optional[uuid.UUID] = None,
        po_id: Optional[uuid.UUID] = None,
        po_line_id: Optional[uuid.UUID] = None,
        record_audit: bool = True,
    ) -> LocationStock:
        qty = exact_quantity(qty)
        if qty <= 0:
            raise ValidationError("Incoming quantity must be positive")
        loc_stock = await self.location_stock_crud.lock_for_movement(sku_id, location_id)
        old_on_hand = loc_stock.on_hand if loc_stock is not None else 0
        old_cost = loc_stock.unit_cost_zar if loc_stock is not None else None

        updated = await self._apply_bin_qty_delta(
            sku_id,
            location_id,
            qty,
            bin_id,
            loc_stock,
        )

        new_on_hand = updated.on_hand
        if old_on_hand == 0:
            blended = unit_cost_zar
        elif old_cost is None or unit_cost_zar is None:
            # A known receipt cannot establish the cost of existing unknown
            # stock. Only an explicit cost correction can resolve that balance.
            blended = None
        else:
            blended = (old_on_hand * old_cost + qty * unit_cost_zar) / new_on_hand
        updated.unit_cost_zar = blended
        if record_audit and blended is not None:
            await self.cost_audit.record(
                sku_id=sku_id,
                location_id=location_id,
                old_cost_zar=old_cost,
                new_cost_zar=blended,
                changed_by_user_id=user_id,
                source=source,
                note=note,
                po_id=po_id,
                po_line_id=po_line_id,
            )
        return updated

    async def apply_outgoing_qty(
        self,
        sku_id: uuid.UUID,
        location_id: uuid.UUID,
        qty: Decimal,
        user_id: Optional[uuid.UUID],
        source: UnitCostAuditSource,
        note: str,
        bin_id: Optional[uuid.UUID] = None,
        record_audit: bool = True,
    ) -> StockCost:
        """Take ``qty`` off the shelf and return what it consumed, costed from the locked row.

        Callers book cost of goods from the result, never from a separate read of the
        location's average. ``unit_cost_zar`` is None when the location's cost is unknown.
        Without an actor (system seeding) no cost-audit row is written.
        """
        qty = exact_quantity(qty)
        if qty <= 0:
            raise ValidationError("Outgoing quantity must be positive")
        loc_stock = await self.location_stock_crud.lock_for_movement(sku_id, location_id)
        if loc_stock is None or loc_stock.on_hand < qty:
            raise ConflictError("Insufficient on-hand quantity")
        old_cost = loc_stock.unit_cost_zar
        await self._apply_bin_qty_delta(
            sku_id,
            location_id,
            -qty,
            bin_id,
            loc_stock,
        )
        if record_audit and user_id is not None and old_cost is not None:
            await self.cost_audit.record(
                sku_id=sku_id,
                location_id=location_id,
                old_cost_zar=old_cost,
                new_cost_zar=old_cost,
                changed_by_user_id=user_id,
                source=source,
                note=note,
            )
        return StockCost(qty, old_cost)

    async def apply_qty_delta(
        self,
        sku_id: uuid.UUID,
        location_id: uuid.UUID,
        delta: Decimal,
        user_id: uuid.UUID,
        source: UnitCostAuditSource,
        note: str,
        bin_id: Optional[uuid.UUID] = None,
    ) -> None:
        delta = exact_quantity(delta)
        if delta == 0:
            return
        if delta > 0:
            loc_stock = await self.location_stock_crud.lock_for_movement(
                sku_id,
                location_id,
            )
            unit_cost = loc_stock.unit_cost_zar if loc_stock is not None else None
            if unit_cost is None:
                raise ValidationError("unit cost required to increase stock")
            await self.apply_incoming_qty(
                sku_id,
                location_id,
                delta,
                unit_cost,
                user_id,
                source,
                note,
                bin_id=bin_id,
            )
            return
        await self.apply_outgoing_qty(
            sku_id,
            location_id,
            -delta,
            user_id,
            source,
            note,
            bin_id=bin_id,
        )

    async def set_on_hand(
        self,
        sku_id: uuid.UUID,
        location_id: uuid.UUID,
        qty: Decimal,
        user_id: uuid.UUID,
        source: UnitCostAuditSource,
        note: str,
        unit_cost_zar: Optional[Decimal] = None,
        bin_id: Optional[uuid.UUID] = None,
    ) -> None:
        qty = exact_quantity(qty)
        if qty < 0:
            raise ValidationError("On-hand quantity must be nonnegative")
        loc_stock = await self.location_stock_crud.lock_for_movement(sku_id, location_id)
        current = loc_stock.on_hand if loc_stock is not None else 0
        delta = qty - current
        if delta == 0:
            return
        if delta > 0:
            cost = unit_cost_zar
            if cost is None and loc_stock is not None:
                cost = loc_stock.unit_cost_zar
            if cost is None:
                raise ValidationError("unit cost required to increase stock")
            await self.apply_incoming_qty(
                sku_id,
                location_id,
                delta,
                cost,
                user_id,
                source,
                note,
                bin_id=bin_id,
            )
            return
        await self.apply_outgoing_qty(
            sku_id,
            location_id,
            -delta,
            user_id,
            source,
            note,
            bin_id=bin_id,
        )
