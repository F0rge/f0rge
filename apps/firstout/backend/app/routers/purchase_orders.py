from __future__ import annotations

import uuid
from decimal import Decimal
from typing import Optional

from fastapi import APIRouter, Depends, File, Form, UploadFile, status
from fastapi.responses import Response

from app.dependencies.auth import (
    get_current_user_id,
    get_inventory_service,
    get_purchase_order_service,
    require_catalogue_mutate,
    require_owner,
    require_po_line_edit,
    require_receive,
)
from app.models.purchase_order import PurchaseOrderStatus
from app.schemas.inventory import InventoryLevel, InventorySkuResponse
from app.schemas.page import Page, PageParams, get_page_params
from app.schemas.purchase_order import (
    PoLineSkuCreate,
    PurchaseOrderCreate,
    PurchaseOrderLinesUpdate,
    PurchaseOrderListItem,
    PurchaseOrderResponse,
    ReceiveRequest,
)
from app.services.inventory import InventoryService
from app.services.purchase_orders import PurchaseOrderService

purchase_orders_router = APIRouter(prefix="/api/v1/purchase-orders", tags=["purchase-orders"])


@purchase_orders_router.get("", response_model=Page[PurchaseOrderListItem])
async def list_purchase_orders(
    params: PageParams = Depends(get_page_params),
    status: Optional[PurchaseOrderStatus] = None,
    needs_skus: bool = False,
    _: uuid.UUID = Depends(get_current_user_id),
    service: PurchaseOrderService = Depends(get_purchase_order_service),
):
    return await service.list(params, status=status, needs_skus=needs_skus)


@purchase_orders_router.post(
    "", response_model=PurchaseOrderResponse, status_code=status.HTTP_201_CREATED
)
async def create_purchase_order(
    data: PurchaseOrderCreate,
    user_id: uuid.UUID = Depends(require_catalogue_mutate),
    service: PurchaseOrderService = Depends(get_purchase_order_service),
):
    return await service.create(data, user_id)


@purchase_orders_router.patch("/{po_id}", response_model=PurchaseOrderResponse)
async def update_pending_purchase_order(
    po_id: uuid.UUID,
    data: PurchaseOrderLinesUpdate,
    _: uuid.UUID = Depends(require_po_line_edit),
    service: PurchaseOrderService = Depends(get_purchase_order_service),
):
    return await service.update_pending(po_id, data)


@purchase_orders_router.post(
    "/{po_id}/lines/{line_id}/sku",
    response_model=PurchaseOrderResponse,
)
async def create_sku_for_purchase_order_line(
    po_id: uuid.UUID,
    line_id: uuid.UUID,
    data: PoLineSkuCreate,
    user_id: uuid.UUID = Depends(require_po_line_edit),
    service: PurchaseOrderService = Depends(get_purchase_order_service),
):
    return await service.create_line_sku(po_id, line_id, data, user_id)


@purchase_orders_router.get("/{po_id}", response_model=PurchaseOrderResponse)
async def get_purchase_order(
    po_id: uuid.UUID,
    _: uuid.UUID = Depends(get_current_user_id),
    service: PurchaseOrderService = Depends(get_purchase_order_service),
):
    return await service.get(po_id)


@purchase_orders_router.get("/{po_id}/pdf", response_model=None)
async def get_purchase_order_pdf(
    po_id: uuid.UUID,
    _: uuid.UUID = Depends(get_current_user_id),
    service: PurchaseOrderService = Depends(get_purchase_order_service),
) -> Response:
    return await service.purchase_order_pdf(po_id)


@purchase_orders_router.get("/{po_id}/packing-sheet", response_model=None)
async def get_packing_sheet(
    po_id: uuid.UUID,
    _: uuid.UUID = Depends(get_current_user_id),
    service: PurchaseOrderService = Depends(get_purchase_order_service),
) -> Response:
    return await service.packing_sheet(po_id)


@purchase_orders_router.post("/{po_id}/approve", response_model=PurchaseOrderResponse)
async def approve_purchase_order(
    po_id: uuid.UUID,
    _: uuid.UUID = Depends(require_owner),
    service: PurchaseOrderService = Depends(get_purchase_order_service),
):
    return await service.approve(po_id)


@purchase_orders_router.post("/{po_id}/reject", response_model=PurchaseOrderResponse)
async def reject_purchase_order(
    po_id: uuid.UUID,
    _: uuid.UUID = Depends(require_owner),
    service: PurchaseOrderService = Depends(get_purchase_order_service),
):
    return await service.reject(po_id)


@purchase_orders_router.post("/{po_id}/on-water", response_model=PurchaseOrderResponse)
async def mark_on_water(
    po_id: uuid.UUID,
    _: uuid.UUID = Depends(require_catalogue_mutate),
    service: PurchaseOrderService = Depends(get_purchase_order_service),
):
    return await service.mark_on_water(po_id)


@purchase_orders_router.post("/{po_id}/land", response_model=PurchaseOrderResponse)
async def land_purchase_order(
    po_id: uuid.UUID,
    fx_to_zar: Decimal = Form(...),
    factory_invoice_number: str = Form(...),
    factory_amount: Decimal = Form(...),
    factory_currency: Optional[str] = Form(None),
    factory_file: UploadFile = File(...),
    freight_invoice_number: str = Form(...),
    freight_amount: Decimal = Form(...),
    freight_currency: str = Form(...),
    freight_file: UploadFile = File(...),
    clearance_invoice_number: str = Form(...),
    clearance_amount: Decimal = Form(...),
    clearance_currency: str = Form(...),
    clearance_file: UploadFile = File(...),
    user_id: uuid.UUID = Depends(require_catalogue_mutate),
    service: PurchaseOrderService = Depends(get_purchase_order_service),
):
    return await service.land(
        po_id,
        user_id,
        fx_to_zar,
        factory_invoice_number,
        factory_amount,
        factory_currency,
        factory_file,
        freight_invoice_number,
        freight_amount,
        freight_currency,
        freight_file,
        clearance_invoice_number,
        clearance_amount,
        clearance_currency,
        clearance_file,
    )


receive_router = APIRouter(prefix="/api/v1", tags=["receive"])


@receive_router.post("/receive", response_model=PurchaseOrderResponse)
async def receive_purchase_order(
    data: ReceiveRequest,
    user_id: uuid.UUID = Depends(require_receive),
    service: PurchaseOrderService = Depends(get_purchase_order_service),
):
    return await service.receive(data, user_id)


inventory_router = APIRouter(prefix="/api/v1/inventory", tags=["inventory"])


@inventory_router.get("", response_model=list[InventorySkuResponse])
async def list_inventory(
    user_id: uuid.UUID = Depends(get_current_user_id),
    service: InventoryService = Depends(get_inventory_service),
):
    return await service.list(user_id)


@inventory_router.get("/levels", response_model=list[InventoryLevel])
async def list_inventory_levels(
    sku_id: Optional[uuid.UUID] = None,
    user_id: uuid.UUID = Depends(get_current_user_id),
    service: InventoryService = Depends(get_inventory_service),
):
    return await service.list_levels(user_id, sku_id)
