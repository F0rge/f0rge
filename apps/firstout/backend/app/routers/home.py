from __future__ import annotations

import uuid
from typing import Literal, Optional

from fastapi import APIRouter, Depends, Query

from app.database import request_read_snapshot
from app.dependencies.auth import (
    get_current_user_id,
    get_home_layout_service,
    get_home_performance_service,
    get_home_service,
    get_home_widgets_service,
    require_books_mutate,
    require_home_performance,
)
from app.schemas.home import HomeLowStockResponse, HomePerformanceResponse, HomeSummaryResponse
from app.schemas.home_widgets import (
    HomeArrivingResponse,
    HomeBestSellersResponse,
    HomeBillsResponse,
    HomeCashResponse,
    HomeLayout,
    HomeNeedsOrderingResponse,
    HomeOrdersInProgressResponse,
    HomeOwedResponse,
    HomeRunningLowResponse,
    HomeRunningLowRule,
    HomeStockAgeResponse,
)
from app.services.home import HomeService
from app.services.home_layout import HomeLayoutService
from app.services.home_performance import HomePerformanceService
from app.services.home_widgets import HomeWidgetsService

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


@home_router.get("/layout", response_model=HomeLayout)
async def home_layout(
    user_id: uuid.UUID = Depends(get_current_user_id),
    service: HomeLayoutService = Depends(get_home_layout_service),
) -> HomeLayout:
    """The signed-in person's own Home page. ``widgets`` is null while it is the default one."""
    return await service.get(user_id)


@home_router.put("/layout", response_model=HomeLayout)
async def save_home_layout(
    body: HomeLayout,
    user_id: uuid.UUID = Depends(get_current_user_id),
    service: HomeLayoutService = Depends(get_home_layout_service),
) -> HomeLayout:
    """Replace the signed-in person's own Home page. Null ``widgets`` goes back to the default."""
    return await service.save(user_id, body)


@home_router.get("/needs-ordering", response_model=HomeNeedsOrderingResponse)
async def home_needs_ordering(
    _: uuid.UUID = Depends(get_current_user_id),
    service: HomeWidgetsService = Depends(get_home_widgets_service),
) -> HomeNeedsOrderingResponse:
    """Products sold, or asked for on the shop, that on hand and on order do not cover."""
    return await service.needs_ordering()


@home_router.get("/running-low", response_model=HomeRunningLowResponse)
async def home_running_low(
    max_on_hand: int = Query(default=2, ge=0, le=99),
    days: Literal["30", "60", "90", "180"] = "60",
    include_do_not_reorder: bool = False,
    _: uuid.UUID = Depends(get_current_user_id),
    service: HomeWidgetsService = Depends(get_home_widgets_service),
) -> HomeRunningLowResponse:
    """Products at or below ``max_on_hand`` that were invoiced in the last ``days`` days."""
    return await service.running_low(
        HomeRunningLowRule(
            max_on_hand=max_on_hand,
            days=int(days),
            include_do_not_reorder=include_do_not_reorder,
        )
    )


@home_router.get("/best-sellers", response_model=HomeBestSellersResponse)
async def home_best_sellers(
    days: Literal["7", "30"] = "30",
    location_id: Optional[uuid.UUID] = None,
    _: uuid.UUID = Depends(require_home_performance),
    service: HomeWidgetsService = Depends(get_home_widgets_service),
) -> HomeBestSellersResponse:
    """The ten products with the highest invoiced sales, against the period before."""
    return await service.best_sellers(int(days), location_id)


@home_router.get("/orders-in-progress", response_model=HomeOrdersInProgressResponse)
async def home_orders_in_progress(
    _: uuid.UUID = Depends(get_current_user_id),
    service: HomeWidgetsService = Depends(get_home_widgets_service),
) -> HomeOrdersInProgressResponse:
    """Open customer orders, each counted once at its furthest stage."""
    return await service.orders_in_progress()


@home_router.get("/arriving", response_model=HomeArrivingResponse)
async def home_arriving(
    _: uuid.UUID = Depends(get_current_user_id),
    service: HomeWidgetsService = Depends(get_home_widgets_service),
) -> HomeArrivingResponse:
    """Units on order by expected week. Expected is an estimate: order date plus lead time."""
    return await service.arriving()


@home_router.get("/stock-age", response_model=HomeStockAgeResponse)
async def home_stock_age(
    user_id: uuid.UUID = Depends(get_current_user_id),
    service: HomeWidgetsService = Depends(get_home_widgets_service),
) -> HomeStockAgeResponse:
    """Stock on hand per category by days since it last arrived."""
    return await service.stock_age(user_id)


@home_router.get("/owed", response_model=HomeOwedResponse)
async def home_owed(
    _: uuid.UUID = Depends(require_books_mutate),
    service: HomeWidgetsService = Depends(get_home_widgets_service),
) -> HomeOwedResponse:
    """Open invoice balances by how late they are."""
    return await service.owed()


@home_router.get("/bills-to-pay", response_model=HomeBillsResponse)
async def home_bills_to_pay(
    _: uuid.UUID = Depends(require_books_mutate),
    service: HomeWidgetsService = Depends(get_home_widgets_service),
) -> HomeBillsResponse:
    """Open supplier bill balances by the week they are due."""
    return await service.bills()


@home_router.get("/cash", response_model=HomeCashResponse)
async def home_cash(
    _: uuid.UUID = Depends(require_books_mutate),
    service: HomeWidgetsService = Depends(get_home_widgets_service),
) -> HomeCashResponse:
    """Payments in and out per week for twelve weeks."""
    return await service.cash()
