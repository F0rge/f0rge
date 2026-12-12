from __future__ import annotations

import uuid
from typing import Literal, Optional

from fastapi import APIRouter, Depends, Query

from app.database import request_read_snapshot
from app.dependencies.auth import (
    get_current_user_id,
    get_home_performance_service,
    get_home_service,
    require_home_performance,
)
from app.schemas.home import HomeLowStockResponse, HomePerformanceResponse, HomeSummaryResponse
from app.services.home import HomeService
from app.services.home_performance import HomePerformanceService

home_router = APIRouter(prefix="/api/v1/home", tags=["home"])


@home_router.get("", response_model=HomeSummaryResponse)
async def home_summary(
    _: uuid.UUID = Depends(get_current_user_id),
    service: HomeService = Depends(get_home_service),
) -> HomeSummaryResponse:
    return await service.summary()


@home_router.get(
    "/performance",
    response_model=HomePerformanceResponse,
    dependencies=[Depends(request_read_snapshot)],
)
async def home_performance(
    days: Literal["7", "30"] = "7",
    location_id: Optional[uuid.UUID] = None,
    user_id: uuid.UUID = Depends(require_home_performance),
    service: HomePerformanceService = Depends(get_home_performance_service),
) -> HomePerformanceResponse:
    """Compare complete shop days, excluding VAT. Orders count invoices only.

    Branch comes from the linked sales order or layby. For online sales this
    can be the fulfilment location. Direct till and manual invoices without
    those links are unassigned, as are conflicting or inactive locations.
    """
    return await service.performance(user_id, int(days), location_id)


@home_router.get(
    "/low-stock",
    response_model=HomeLowStockResponse,
    dependencies=[Depends(request_read_snapshot), Depends(require_home_performance)],
)
async def home_low_stock(
    location_id: Optional[uuid.UUID] = None,
    offset: int = Query(default=0, ge=0, le=2_147_483_647),
    service: HomePerformanceService = Depends(get_home_performance_service),
) -> HomeLowStockResponse:
    """List ten low-stock products at a time, starting at the zero-based offset."""
    return await service.low_stock(location_id, offset)
