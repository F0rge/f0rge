from __future__ import annotations

import uuid
from dataclasses import dataclass
from decimal import Decimal
from typing import Optional

from sqlalchemy.ext.asyncio import AsyncSession

from app.crud.location import LocationCRUD
from app.crud.pick import PickCRUD
from app.crud.purchase_order import LocationStockCRUD
from app.crud.sku_bom_line import SkuBomLineCRUD
from app.crud.transfer import TransferCRUD
from app.models.pick import Pick, PickSourceType, PickStatus
from app.models.sku_bom_line import SkuBomLine
from app.models.tax_invoice import InvoiceLine, KitComponentWithdrawal, KitFulfillment
from app.models.transfer import TransferStatus
from app.models.unit_cost_audit import UnitCostAuditSource
from app.services.pick_staging import staging_coverage
from app.services.sku_bom import whole_component_qty
from app.services.stock_movements import StockCost, StockMovementService
from app.services.stocktakes import StocktakeService
from f0rge_core.exceptions import ConflictError


@dataclass(frozen=True)
class StockWithdrawal:
    sku_id: uuid.UUID
    location_id: uuid.UUID
    qty: int
    sku_ref: str


@dataclass(frozen=True)
class DocumentKitPick:
    pick: Pick
    location_id: uuid.UUID
    withdrawals: list[StockWithdrawal]
    kit_qty: int

    def requirements_for(self, qty: int) -> list[tuple[uuid.UUID, int]]:
        requirements = []
        for item in self.withdrawals:
            need, remainder = divmod(item.qty * qty, self.kit_qty)
            if remainder:
                raise ConflictError(
                    f"Pick {self.pick.number} cannot be divided into whole components"
                )
            requirements.append((item.sku_id, need))
        return requirements


async def plan_pick_withdrawals(db: AsyncSession, pick: Pick) -> list[StockWithdrawal]:
    transfers = await TransferCRUD(db).list_by_pick_id(pick.id)
    staging_id = pick.staging_location_id
    if pick.status == PickStatus.STAGED:
        if staging_id is None:
            raise ConflictError(f"Pick {pick.number} has no staging location")
        coverage = staging_coverage(pick, staging_id, transfers)
        if coverage is None or not coverage.ready:
            raise ConflictError(
                f"Receive the staging transfers for pick {pick.number} before selling it"
            )
    elif pick.status == PickStatus.PICKING or any(
        transfer.status != TransferStatus.CANCELLED for transfer in transfers
    ):
        raise ConflictError(
            f"Receive the staging transfers for pick {pick.number} before selling it"
        )

    withdrawals = []
    for line in pick.lines:
        if sum(item.qty for item in line.allocations) != line.qty_needed:
            raise ConflictError(f"Pick {pick.number} requires a full allocation")
        if pick.status == PickStatus.STAGED:
            assert staging_id is not None
            withdrawals.append(
                StockWithdrawal(line.sku_id, staging_id, line.qty_needed, line.sku.our_ref)
            )
        else:
            withdrawals.extend(
                StockWithdrawal(line.sku_id, item.location_id, item.qty, line.sku.our_ref)
                for item in line.allocations
            )
    if not withdrawals:
        raise ConflictError(f"Pick {pick.number} has no allocations")

    location_id = withdrawals[0].location_id
    if any(item.location_id != location_id for item in withdrawals):
        raise ConflictError(f"Stage split pick {pick.number} at one location before selling it")
    await StocktakeService(db).assert_location_unlocked(location_id)
    location = await LocationCRUD(db).get_by_id(location_id)
    if location is None or location.is_archived:
        raise ConflictError(f"Pick {pick.number} uses an archived location")
    return withdrawals


def kit_component_quantities(
    bom_lines: list[SkuBomLine], kit_qty: int
) -> list[tuple[uuid.UUID, int]]:
    return [(line.component_sku_id, whole_component_qty(line.qty, kit_qty)) for line in bom_lines]


def kit_stock_component(
    sku_id: uuid.UUID, location_id: uuid.UUID, qty: int, taken: StockCost
) -> KitComponentWithdrawal:
    if taken.unit_cost_zar is None:
        raise ConflictError("Kit component has no unit cost at the issue location")
    return {
        "sku_id": str(sku_id),
        "location_id": str(location_id),
        "qty": qty,
        "unit_cost_zar": str(taken.unit_cost_zar),
        "total_zar": str(taken.total_zar),
    }


class SaleKitStock:
    """Stock taken for a virtual kit at the sale's selected location."""

    def __init__(self, db: AsyncSession) -> None:
        self.db = db
        self.bom = SkuBomLineCRUD(db)
        self.movements = StockMovementService(db)
        self.stock = LocationStockCRUD(db)

    async def requirements(self, sku_id: uuid.UUID, qty: int) -> list[tuple[uuid.UUID, int]]:
        return kit_component_quantities(await self.bom.list_by_parent(sku_id), qty)

    async def document_picks(
        self,
        source_type: PickSourceType,
        source_id: uuid.UUID,
        kit_lines: dict[uuid.UUID, tuple[uuid.UUID, int]],
    ) -> dict[uuid.UUID, DocumentKitPick]:
        # A layby pick covers all lines for its kit SKU. An order pick belongs to one line.
        if not kit_lines:
            return {}
        picks = await PickCRUD(self.db).lock_document_kit_picks(
            source_type, source_id, list(kit_lines)
        )
        plans: dict[uuid.UUID, DocumentKitPick] = {}
        for pick in picks:
            key = (
                pick.kit_sku_id if source_type == PickSourceType.LAYBY else pick.sales_order_line_id
            )
            assert key is not None
            sku_id, qty = kit_lines[key]
            if key in plans:
                raise ConflictError("More than one active pick covers the same kit")
            if pick.invoice_id is not None or (pick.kit_sku_id, pick.kit_qty) != (sku_id, qty):
                raise ConflictError(
                    f"Pick {pick.number} does not match the outstanding kit quantity"
                )
            withdrawals = await plan_pick_withdrawals(self.db, pick)
            plans[key] = DocumentKitPick(pick, withdrawals[0].location_id, withdrawals, qty)
        return plans

    async def can_hold(
        self, requirements: list[tuple[uuid.UUID, int]], location_id: uuid.UUID
    ) -> bool:
        # Keep the availability and cost check locked until the whole hold is taken.
        for sku_id, qty in sorted(requirements):
            stock = await self.stock.lock_for_movement(sku_id, location_id)
            if stock is None or stock.unit_cost_zar is None or stock.on_hand < qty:
                return False
        return True

    async def take(
        self,
        requirements: list[tuple[uuid.UUID, int]],
        location_id: uuid.UUID,
        user_id: uuid.UUID,
        source: UnitCostAuditSource,
        note: str,
    ) -> list[KitComponentWithdrawal]:
        components = []
        for sku_id, qty in sorted(requirements):
            taken = await self.movements.apply_outgoing_qty(
                sku_id=sku_id,
                location_id=location_id,
                qty=qty,
                user_id=user_id,
                source=source,
                note=note,
            )
            components.append(kit_stock_component(sku_id, location_id, qty, taken))
        return components

    async def release(
        self,
        components: list[KitComponentWithdrawal],
        user_id: uuid.UUID,
        source: UnitCostAuditSource,
        note: str,
    ) -> None:
        for component in components:
            await self.movements.apply_incoming_qty(
                sku_id=uuid.UUID(component["sku_id"]),
                location_id=uuid.UUID(component["location_id"]),
                qty=component["qty"],
                unit_cost_zar=Decimal(component["unit_cost_zar"]),
                user_id=user_id,
                source=source,
                note=note,
            )


def set_invoice_kit_fulfillment(
    invoice_line: InvoiceLine,
    components: list[KitComponentWithdrawal],
    cogs_account_code: str,
    *,
    pick_id: Optional[uuid.UUID] = None,
) -> Decimal:
    fulfillment: KitFulfillment = {
        "pick_id": str(pick_id) if pick_id is not None else None,
        "cogs_account_code": cogs_account_code,
        "components": components,
    }
    invoice_line.kit_fulfillment = fulfillment
    return sum((Decimal(part["total_zar"]) for part in components), Decimal(0))
