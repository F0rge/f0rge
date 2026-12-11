from __future__ import annotations

import uuid
from collections import defaultdict
from decimal import Decimal

from sqlalchemy.ext.asyncio import AsyncSession

from app.crud.reorder import ReorderCRUD, ReorderRow
from app.crud.supplier import SupplierCRUD
from app.crud.unit_cost_audit import UnitCostAuditCRUD
from app.permissions import STOCK_COST_VIEW
from app.schemas.purchase_order import PoLineCreate, PurchaseOrderCreate
from app.schemas.reorder import ReorderDraftPoCreate, ReorderDraftPoResponse, ReorderItemResponse
from app.services.permissions import PermissionService
from app.services.purchase_orders import PurchaseOrderService
from f0rge_core.exceptions import ValidationError


class ReorderService:
    def __init__(self, db: AsyncSession) -> None:
        self.db = db
        self.crud = ReorderCRUD(db)
        self.supplier_crud = SupplierCRUD(db)
        self.unit_cost_audit_crud = UnitCostAuditCRUD(db)
        self.purchase_order_service = PurchaseOrderService(db)

    async def list(self, user_id: uuid.UUID) -> list[ReorderItemResponse]:
        rows = await self.crud.list_below_min()
        return await self._to_responses(rows, user_id)

    async def create_draft_pos(
        self, data: ReorderDraftPoCreate, user_id: uuid.UUID
    ) -> ReorderDraftPoResponse:
        rows = await self.crud.list_below_min(sku_ids=data.sku_ids)
        by_sku_id = {row.sku_id: row for row in rows}

        for sku_id in data.sku_ids:
            row = by_sku_id.get(sku_id)
            if row is None:
                raise ValidationError("SKU is not on the reorder list")
            if row.preferred_supplier_id is None:
                raise ValidationError("Preferred supplier is required")
            if row.suggested_qty != row.suggested_qty.to_integral_value():
                raise ValidationError(
                    "Recommended reorder quantity is fractional. Create a purchase order with an explicit whole quantity."
                )

        history = await self._latest_factory_amounts(rows)

        if data.factory_unit_amounts.keys() - set(data.sku_ids):
            raise ValidationError("Factory unit amounts must belong to selected SKUs")

        by_supplier: dict[uuid.UUID, list[PoLineCreate]] = defaultdict(list)
        missing_amount_refs = []
        for sku_id in data.sku_ids:
            row = by_sku_id[sku_id]
            supplier_id = row.preferred_supplier_id
            assert supplier_id is not None
            entered = data.factory_unit_amounts.get(sku_id)
            if entered is not None and entered.supplier_id != supplier_id:
                raise ValidationError(
                    f"The preferred supplier for {row.our_ref} changed. Refresh the reorder "
                    "list and enter the factory unit amount for the current supplier."
                )
            amount = entered.amount if entered else history.get((sku_id, supplier_id))
            if amount is None:
                missing_amount_refs.append(row.our_ref)
                continue
            by_supplier[supplier_id].append(
                PoLineCreate(sku_id=sku_id, qty=row.suggested_qty, factory_unit_amount=amount)
            )

        if missing_amount_refs:
            raise ValidationError(
                f"Enter a factory unit amount for: {', '.join(missing_amount_refs)}"
            )

        purchase_orders = []
        for supplier_id, lines in by_supplier.items():
            po = await self.purchase_order_service.create(
                PurchaseOrderCreate(
                    supplier_id=supplier_id,
                    proforma_id=None,
                    lines=lines,
                ),
                user_id,
            )
            purchase_orders.append(po)

        return ReorderDraftPoResponse(purchase_orders=purchase_orders)

    async def _latest_factory_amounts(
        self, rows: list[ReorderRow]
    ) -> dict[tuple[uuid.UUID, uuid.UUID], Decimal]:
        return (
            await self.purchase_order_service.crud.latest_factory_unit_amounts_by_sku_and_supplier(
                [
                    (row.sku_id, row.preferred_supplier_id)
                    for row in rows
                    if row.preferred_supplier_id is not None
                ]
            )
        )

    async def _to_responses(
        self, rows: list[ReorderRow], user_id: uuid.UUID
    ) -> list[ReorderItemResponse]:
        if not rows:
            return []

        supplier_ids = [
            row.preferred_supplier_id for row in rows if row.preferred_supplier_id is not None
        ]
        landed_costs = {}
        if await PermissionService(self.db).has_permission(user_id, STOCK_COST_VIEW):
            landed_costs = await self.unit_cost_audit_crud.latest_landed_costs_by_sku_ids(
                [row.sku_id for row in rows]
            )
        supplier_names = await self.supplier_crud.names_by_ids(supplier_ids)
        factory_amounts = await self._latest_factory_amounts(rows)

        return [
            ReorderItemResponse(
                sku_id=row.sku_id,
                our_ref=row.our_ref,
                name=row.name,
                reorder_min=row.reorder_min,
                order_up_to=row.order_up_to,
                on_hand=row.on_hand,
                on_order=row.on_order,
                need_qty=row.need_qty,
                suggested_qty=row.suggested_qty,
                min_order_qty=row.min_order_qty,
                pack_multiple=row.pack_multiple,
                preferred_supplier_id=row.preferred_supplier_id,
                preferred_supplier_name=(
                    supplier_names.get(row.preferred_supplier_id)
                    if row.preferred_supplier_id is not None
                    else None
                ),
                requires_factory_unit_amount=(
                    row.preferred_supplier_id is not None
                    and (row.sku_id, row.preferred_supplier_id) not in factory_amounts
                ),
                last_landed_cost_zar=landed_costs.get(row.sku_id),
            )
            for row in rows
        ]
