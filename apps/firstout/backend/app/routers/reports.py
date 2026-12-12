from __future__ import annotations

import datetime
import uuid
from typing import Optional

from fastapi import APIRouter, Depends, Query
from fastapi.responses import Response
from sqlalchemy.ext.asyncio import AsyncSession

from app.database import get_db
from app.services.books_reports import BooksReports
from app.schemas.books import BooksLedger, PreLockSummary, VatSources
from app.shop_dates import shop_today
from app.dependencies.auth import (
    get_current_user_id,
    get_reports_service,
    get_sales_staff_service,
    require_commission_view,
)
from app.schemas.bank_import import (
    AgedReport,
    BalanceSheetReport,
    ProfitLossReport,
    Vat201Draft,
)
from app.schemas.sales_staff import CommissionReport
from app.services.reports import ReportsService
from app.services.sales_staff import SalesStaffService
from app.services.reports_export import (
    build_aged_stock_csv,
    build_cash_summary_csv,
    build_journals_csv,
    build_sales_by_sku_csv,
    build_sales_vat_csv,
    build_sku_criticality_csv,
    build_sku_lead_times_csv,
    build_stock_valuation_csv,
    build_supplier_lead_times_csv,
    build_trial_balance_csv,
)
from app.services.vat201_control import visible_worksheet
from app.services.vat201_export import build_vat201_csv, build_vat201_pdf
from app.schemas.reports_books import (
    CashSummaryReport,
    JournalReport,
    TrialBalanceReport,
)
from app.schemas.reports_criticality import SkuCriticalityReport
from app.schemas.reports_lead import SkuLeadTimesReport, SupplierLeadTimesReport
from app.schemas.reports_stock import (
    AgedStockReport,
    SalesBySkuReport,
    SalesVatReport,
    StockValuationReport,
)

reports_router = APIRouter(prefix="/api/v1/reports", tags=["reports"])


@reports_router.get("/commission", response_model=CommissionReport)
async def commission_report(
    month: str = Query(..., pattern=r"^\d{4}-\d{2}$"),
    _: uuid.UUID = Depends(require_commission_view),
    service: SalesStaffService = Depends(get_sales_staff_service),
):
    return await service.commission_report(month)


@reports_router.get("/aged-ar", response_model=AgedReport)
async def aged_ar(
    as_of: datetime.date = Query(...),
    _: uuid.UUID = Depends(get_current_user_id),
    service: ReportsService = Depends(get_reports_service),
):
    return await service.aged_ar(as_of)


@reports_router.get("/aged-ap", response_model=AgedReport)
async def aged_ap(
    as_of: datetime.date = Query(...),
    _: uuid.UUID = Depends(get_current_user_id),
    service: ReportsService = Depends(get_reports_service),
):
    return await service.aged_ap(as_of)


@reports_router.get("/profit-loss", response_model=ProfitLossReport)
async def profit_loss(
    from_date: datetime.date = Query(..., alias="from"),
    to_date: datetime.date = Query(..., alias="to"),
    _: uuid.UUID = Depends(get_current_user_id),
    service: ReportsService = Depends(get_reports_service),
):
    return await service.profit_loss(from_date, to_date)


@reports_router.get("/balance-sheet", response_model=BalanceSheetReport)
async def balance_sheet(
    as_of: datetime.date = Query(...),
    _: uuid.UUID = Depends(get_current_user_id),
    service: ReportsService = Depends(get_reports_service),
):
    return await service.balance_sheet(as_of)


@reports_router.get("/vat201", response_model=Vat201Draft)
async def vat201_draft(
    from_date: datetime.date = Query(..., alias="from"),
    to_date: datetime.date = Query(..., alias="to"),
    viewer: uuid.UUID = Depends(get_current_user_id),
    service: ReportsService = Depends(get_reports_service),
):
    draft = await service.vat201_draft(from_date, to_date)
    return await visible_worksheet(service.db, draft, viewer)


@reports_router.get("/vat201/csv")
async def vat201_csv(
    from_date: datetime.date = Query(..., alias="from"),
    to_date: datetime.date = Query(..., alias="to"),
    viewer: uuid.UUID = Depends(get_current_user_id),
    service: ReportsService = Depends(get_reports_service),
):
    draft = await service.vat201_draft(from_date, to_date)
    draft = await visible_worksheet(service.db, draft, viewer)
    content = build_vat201_csv(draft)
    filename = f"vat201-draft-{from_date.isoformat()}-to-{to_date.isoformat()}.csv"
    return Response(
        content=content,
        media_type="text/csv",
        headers={"Content-Disposition": f'attachment; filename="{filename}"'},
    )


@reports_router.get("/vat201/pdf")
async def vat201_pdf(
    from_date: datetime.date = Query(..., alias="from"),
    to_date: datetime.date = Query(..., alias="to"),
    viewer: uuid.UUID = Depends(get_current_user_id),
    service: ReportsService = Depends(get_reports_service),
):
    draft = await service.vat201_draft(from_date, to_date)
    draft = await visible_worksheet(service.db, draft, viewer)
    content = build_vat201_pdf(draft)
    filename = f"vat201-draft-{from_date.isoformat()}-to-{to_date.isoformat()}.pdf"
    return Response(
        content=content,
        media_type="application/pdf",
        headers={"Content-Disposition": f'attachment; filename="{filename}"'},
    )


@reports_router.get("/stock-valuation", response_model=StockValuationReport)
async def stock_valuation(
    _: uuid.UUID = Depends(get_current_user_id),
    service: ReportsService = Depends(get_reports_service),
):
    return await service.stock_valuation()


@reports_router.get("/stock-valuation/csv")
async def stock_valuation_csv(
    _: uuid.UUID = Depends(get_current_user_id),
    service: ReportsService = Depends(get_reports_service),
):
    report = await service.stock_valuation()
    content = build_stock_valuation_csv(report)
    filename = f"stock-valuation-{shop_today().isoformat()}.csv"
    return Response(
        content=content,
        media_type="text/csv",
        headers={"Content-Disposition": f'attachment; filename="{filename}"'},
    )


@reports_router.get("/aged-stock", response_model=AgedStockReport)
async def aged_stock(
    _: uuid.UUID = Depends(get_current_user_id),
    service: ReportsService = Depends(get_reports_service),
):
    return await service.aged_stock()


@reports_router.get("/aged-stock/csv")
async def aged_stock_csv(
    _: uuid.UUID = Depends(get_current_user_id),
    service: ReportsService = Depends(get_reports_service),
):
    report = await service.aged_stock()
    content = build_aged_stock_csv(report)
    filename = f"aged-stock-{shop_today().isoformat()}.csv"
    return Response(
        content=content,
        media_type="text/csv",
        headers={"Content-Disposition": f'attachment; filename="{filename}"'},
    )


@reports_router.get("/sales-by-sku", response_model=SalesBySkuReport)
async def sales_by_sku(
    from_date: datetime.date = Query(..., alias="from"),
    to_date: datetime.date = Query(..., alias="to"),
    _: uuid.UUID = Depends(get_current_user_id),
    service: ReportsService = Depends(get_reports_service),
):
    return await service.sales_by_sku(from_date, to_date)


@reports_router.get("/sales-by-sku/csv")
async def sales_by_sku_csv(
    from_date: datetime.date = Query(..., alias="from"),
    to_date: datetime.date = Query(..., alias="to"),
    _: uuid.UUID = Depends(get_current_user_id),
    service: ReportsService = Depends(get_reports_service),
):
    report = await service.sales_by_sku(from_date, to_date)
    content = build_sales_by_sku_csv(report)
    filename = f"sales-by-sku-{from_date.isoformat()}-to-{to_date.isoformat()}.csv"
    return Response(
        content=content,
        media_type="text/csv",
        headers={"Content-Disposition": f'attachment; filename="{filename}"'},
    )


@reports_router.get("/sku-criticality", response_model=SkuCriticalityReport)
async def sku_criticality(
    from_date: Optional[datetime.date] = Query(default=None, alias="from"),
    to_date: Optional[datetime.date] = Query(default=None, alias="to"),
    _: uuid.UUID = Depends(get_current_user_id),
    service: ReportsService = Depends(get_reports_service),
):
    return await service.sku_criticality(from_date, to_date)


@reports_router.get("/sku-criticality/csv")
async def sku_criticality_csv(
    from_date: Optional[datetime.date] = Query(default=None, alias="from"),
    to_date: Optional[datetime.date] = Query(default=None, alias="to"),
    _: uuid.UUID = Depends(get_current_user_id),
    service: ReportsService = Depends(get_reports_service),
):
    report = await service.sku_criticality(from_date, to_date)
    content = build_sku_criticality_csv(report)
    filename = f"sku-criticality-{report.from_date.isoformat()}-to-{report.to_date.isoformat()}.csv"
    return Response(
        content=content,
        media_type="text/csv",
        headers={"Content-Disposition": f'attachment; filename="{filename}"'},
    )


@reports_router.get("/supplier-lead-times", response_model=SupplierLeadTimesReport)
async def supplier_lead_times(
    _: uuid.UUID = Depends(get_current_user_id),
    service: ReportsService = Depends(get_reports_service),
):
    return await service.supplier_lead_times()


@reports_router.get("/supplier-lead-times/csv")
async def supplier_lead_times_csv(
    _: uuid.UUID = Depends(get_current_user_id),
    service: ReportsService = Depends(get_reports_service),
):
    report = await service.supplier_lead_times()
    content = build_supplier_lead_times_csv(report)
    filename = f"supplier-lead-times-{shop_today().isoformat()}.csv"
    return Response(
        content=content,
        media_type="text/csv",
        headers={"Content-Disposition": f'attachment; filename="{filename}"'},
    )


@reports_router.get("/sku-lead-times", response_model=SkuLeadTimesReport)
async def sku_lead_times(
    sku_id: Optional[uuid.UUID] = None,
    _: uuid.UUID = Depends(get_current_user_id),
    service: ReportsService = Depends(get_reports_service),
):
    return await service.sku_lead_times(sku_id)


@reports_router.get("/sku-lead-times/csv")
async def sku_lead_times_csv(
    _: uuid.UUID = Depends(get_current_user_id),
    service: ReportsService = Depends(get_reports_service),
):
    report = await service.sku_lead_times()
    content = build_sku_lead_times_csv(report)
    filename = f"sku-lead-times-{shop_today().isoformat()}.csv"
    return Response(
        content=content,
        media_type="text/csv",
        headers={"Content-Disposition": f'attachment; filename="{filename}"'},
    )


@reports_router.get("/sales-vat", response_model=SalesVatReport)
async def sales_vat(
    from_date: datetime.date = Query(..., alias="from"),
    to_date: datetime.date = Query(..., alias="to"),
    _: uuid.UUID = Depends(get_current_user_id),
    service: ReportsService = Depends(get_reports_service),
):
    return await service.sales_vat(from_date, to_date)


@reports_router.get("/sales-vat/csv")
async def sales_vat_csv(
    from_date: datetime.date = Query(..., alias="from"),
    to_date: datetime.date = Query(..., alias="to"),
    _: uuid.UUID = Depends(get_current_user_id),
    service: ReportsService = Depends(get_reports_service),
):
    report = await service.sales_vat(from_date, to_date)
    content = build_sales_vat_csv(report)
    filename = f"sales-vat-{from_date.isoformat()}-to-{to_date.isoformat()}.csv"
    return Response(
        content=content,
        media_type="text/csv",
        headers={"Content-Disposition": f'attachment; filename="{filename}"'},
    )


@reports_router.get("/trial-balance", response_model=TrialBalanceReport)
async def trial_balance(
    as_of: datetime.date = Query(...),
    _: uuid.UUID = Depends(get_current_user_id),
    service: ReportsService = Depends(get_reports_service),
):
    return await service.trial_balance(as_of)


@reports_router.get("/trial-balance/csv")
async def trial_balance_csv(
    as_of: datetime.date = Query(...),
    _: uuid.UUID = Depends(get_current_user_id),
    service: ReportsService = Depends(get_reports_service),
):
    report = await service.trial_balance(as_of)
    content = build_trial_balance_csv(report)
    filename = f"trial-balance-{as_of.isoformat()}.csv"
    return Response(
        content=content,
        media_type="text/csv",
        headers={"Content-Disposition": f'attachment; filename="{filename}"'},
    )


@reports_router.get("/journals", response_model=JournalReport)
async def journal_report(
    from_date: datetime.date = Query(..., alias="from"),
    to_date: datetime.date = Query(..., alias="to"),
    source: Optional[str] = Query(default=None),
    user_id: uuid.UUID = Depends(get_current_user_id),
    service: ReportsService = Depends(get_reports_service),
):
    return await service.journal_report(from_date, to_date, user_id, source)


@reports_router.get("/journals/csv")
async def journal_report_csv(
    from_date: datetime.date = Query(..., alias="from"),
    to_date: datetime.date = Query(..., alias="to"),
    source: Optional[str] = Query(default=None),
    user_id: uuid.UUID = Depends(get_current_user_id),
    service: ReportsService = Depends(get_reports_service),
):
    report = await service.journal_report(from_date, to_date, user_id, source)
    content = build_journals_csv(report)
    filename = f"journals-{from_date.isoformat()}-to-{to_date.isoformat()}.csv"
    return Response(
        content=content,
        media_type="text/csv",
        headers={"Content-Disposition": f'attachment; filename="{filename}"'},
    )


@reports_router.get("/cash-summary", response_model=CashSummaryReport)
async def cash_summary(
    from_date: datetime.date = Query(..., alias="from"),
    to_date: datetime.date = Query(..., alias="to"),
    _: uuid.UUID = Depends(get_current_user_id),
    service: ReportsService = Depends(get_reports_service),
):
    return await service.cash_summary(from_date, to_date)


@reports_router.get("/cash-summary/csv")
async def cash_summary_csv(
    from_date: datetime.date = Query(..., alias="from"),
    to_date: datetime.date = Query(..., alias="to"),
    _: uuid.UUID = Depends(get_current_user_id),
    service: ReportsService = Depends(get_reports_service),
):
    report = await service.cash_summary(from_date, to_date)
    content = build_cash_summary_csv(report)
    filename = f"cash-summary-{from_date.isoformat()}-to-{to_date.isoformat()}.csv"
    return Response(
        content=content,
        media_type="text/csv",
        headers={"Content-Disposition": f'attachment; filename="{filename}"'},
    )


def get_books_reports(db: AsyncSession = Depends(get_db)) -> BooksReports:
    return BooksReports(db)


@reports_router.get("/ledger")
async def books_ledger(
    start: datetime.date = Query(alias="from"),
    end: datetime.date = Query(alias="to"),
    viewer: uuid.UUID = Depends(get_current_user_id),
    reports: BooksReports = Depends(get_books_reports),
) -> BooksLedger:
    """Period balances, cash flows, profit and twelve month history. Use the same range query for comparisons."""
    return await reports.ledger(start, end, viewer)


@reports_router.get("/pre-lock")
async def books_pre_lock(
    start: datetime.date = Query(alias="from"),
    end: datetime.date = Query(alias="to"),
    viewer: uuid.UUID = Depends(get_current_user_id),
    reports: BooksReports = Depends(get_books_reports),
) -> PreLockSummary:
    return await reports.pre_lock(start, end, viewer)


@reports_router.get("/vat-sources/{period_id}")
async def vat_period_sources(
    period_id: uuid.UUID,
    _: uuid.UUID = Depends(get_current_user_id),
    reports: BooksReports = Depends(get_books_reports),
) -> VatSources:
    """Documents behind the VAT worksheet and recorded VAT period events."""
    return await reports.vat_sources(period_id)
