from __future__ import annotations

import uuid
from typing import Awaitable, Callable

from fastapi import Depends, HTTPException, status
from sqlalchemy.ext.asyncio import AsyncSession

from app.database import get_db
from app.dependencies.provide import provide
from app.middleware.auth import get_current_user_id
from app.permissions import (
    BOOKS_MUTATE,
    CATALOGUE_MUTATE,
    PO_RAISE,
    SALES_CUSTOMERS,
    SALES_DELIVERIES,
    SALES_LAYBYS,
    SALES_ORDERS,
    SALES_QUOTES,
    SALES_RETURNS,
    SALES_REFUNDS,
    SETTINGS_MUTATE,
    STOCK_COST_VIEW,
    STOCK_RECEIVE,
    STOCK_TRANSFER,
    TILL_SELL,
    USERS_MANAGE,
)
from app.services.auth import AuthService
from app.services.password_reset import PasswordResetService
from app.services.permissions import PermissionService
from app.services.bills import BillService
from app.services.books_events import BooksEventService
from app.services.books_reports import BooksReports
from app.services.credit_notes import CreditNoteService
from app.services.customers_crm import CustomersCrmService
from app.services.accounts import AccountService
from app.services.cost_audit import CostAuditService
from app.services.home import HomeService
from app.services.home_layout import HomeLayoutService
from app.services.home_performance import HomePerformanceService
from app.services.home_widgets import HomeWidgetsService
from app.services.inventory import InventoryService
from app.services.invoices import InvoiceService
from app.services.repeating_invoices import RepeatingInvoiceService
from app.services.journal_imports import JournalImportService
from app.services.journals import JournalService
from app.services.location_bins import LocationBinService
from app.services.locations import LocationService
from app.services.payments import PaymentService
from app.services.bank_imports import BankImportService
from app.services.bank_rules import BankRuleService
from app.services.catalogue_imports import CatalogueImportService
from app.services.category_maps import CategoryMapService
from app.services.reports import ReportsService
from app.services.search import SearchService
from app.services.settings import SettingsService
from app.services.document_intake.service import DocumentIntakeService
from app.services.proformas import ProformaService
from app.services.price_lists import PriceListService
from app.services.purchase_orders import PurchaseOrderService
from app.services.reorder import ReorderService
from app.services.sku_bom import SkuBomService
from app.services.skus import SkuService
from app.services.stock_adjustments import StockAdjustmentService
from app.services.laybys import LaybysService
from app.services.quotes import QuotesService
from app.services.sales_orders import SalesOrdersService
from app.services.storefront_refund_workflow import StorefrontRefundWorkflowService
from app.services.deliveries import DeliveriesService
from app.services.stock_returns import StockReturnsService
from app.services.stocktakes import StocktakeService
from app.services.suppliers import SupplierService
from app.services.transfers import TransferService
from app.services.picks import PickService
from app.services.till_orchestrator import TillOrchestrator
from app.services.roles import RoleService
from app.services.sales_staff import SalesStaffService
from app.services.users import BootstrapService, ProfileService, UserService
from app.services.vat201_periods import Vat201PeriodService
from app.services.books_periods import BooksPeriodService
from app.services.audit_hub import AuditHubService


get_auth_service = provide(AuthService)
get_password_reset_service = provide(PasswordResetService)
get_user_service = provide(UserService)
get_profile_service = provide(ProfileService)
get_bootstrap_service = provide(BootstrapService)
get_location_service = provide(LocationService)
get_location_bin_service = provide(LocationBinService)
get_supplier_service = provide(SupplierService)
get_price_list_service = provide(PriceListService)
get_proforma_service = provide(ProformaService)
get_document_intake_service = provide(DocumentIntakeService)
get_sku_service = provide(SkuService)
get_sku_bom_service = provide(SkuBomService)
get_purchase_order_service = provide(PurchaseOrderService)
get_reorder_service = provide(ReorderService)
get_inventory_service = provide(InventoryService)
get_home_service = provide(HomeService)
get_home_layout_service = provide(HomeLayoutService)
get_home_widgets_service = provide(HomeWidgetsService)
get_home_performance_service = provide(HomePerformanceService)
get_search_service = provide(SearchService)
get_settings_service = provide(SettingsService)
get_cost_audit_service = provide(CostAuditService)
get_account_service = provide(AccountService)
get_category_map_service = provide(CategoryMapService)
get_customers_crm_service = provide(CustomersCrmService)
get_invoice_service = provide(InvoiceService)
get_repeating_invoice_service = provide(RepeatingInvoiceService)
get_journal_service = provide(JournalService)
get_journal_import_service = provide(JournalImportService)
get_credit_note_service = provide(CreditNoteService)
get_bill_service = provide(BillService)
get_books_event_service = provide(BooksEventService)
get_payment_service = provide(PaymentService)
get_bank_import_service = provide(BankImportService)
get_bank_rule_service = provide(BankRuleService)
get_catalogue_import_service = provide(CatalogueImportService)
get_reports_service = provide(ReportsService)
get_books_reports = provide(BooksReports)
get_vat201_period_service = provide(Vat201PeriodService)
get_books_period_service = provide(BooksPeriodService)
get_audit_hub_service = provide(AuditHubService)
get_transfer_service = provide(TransferService)
get_stocktake_service = provide(StocktakeService)
get_adjustment_service = provide(StockAdjustmentService)
get_stock_returns_service = provide(StockReturnsService)
get_deliveries_service = provide(DeliveriesService)
get_layby_service = provide(LaybysService)
get_quote_service = provide(QuotesService)
get_sales_order_service = provide(SalesOrdersService)
get_storefront_refund_workflow_service = provide(StorefrontRefundWorkflowService)
get_till_orchestrator = provide(TillOrchestrator)
get_pick_service = provide(PickService)
get_sales_staff_service = provide(SalesStaffService)
get_role_service = provide(RoleService)


async def _require_keys(
    user_id: uuid.UUID,
    db: AsyncSession,
    keys: tuple[str, ...],
) -> uuid.UUID:
    if not await PermissionService(db).has_any(user_id, keys):
        raise HTTPException(
            status_code=status.HTTP_403_FORBIDDEN,
            detail="Forbidden",
        )
    return user_id


def _require(*keys: str) -> Callable[..., Awaitable[uuid.UUID]]:
    """A dependency granting access to holders of any of ``keys``.

    ``permissions`` is the same tuple the dependency enforces, so readers of the
    attribute (the MCP action catalogue) cannot drift from the HTTP check.
    """

    async def dependency(
        user_id: uuid.UUID = Depends(get_current_user_id),
        db: AsyncSession = Depends(get_db),
    ) -> uuid.UUID:
        return await _require_keys(user_id, db, keys)

    dependency.permissions = keys  # type: ignore[attr-defined]
    return dependency


require_till = _require(TILL_SELL)
require_laybys = _require(SALES_LAYBYS)
require_quotes = _require(SALES_QUOTES)
require_orders = _require(SALES_ORDERS)
require_storefront_refunds = _require(SALES_REFUNDS)
require_storefront_handoff_read = _require(SALES_ORDERS, SALES_REFUNDS, SALES_DELIVERIES)
require_owner = _require(USERS_MANAGE)
require_settings = _require(SETTINGS_MUTATE)
require_location_mutate = _require(STOCK_RECEIVE)
require_catalogue_mutate = _require(CATALOGUE_MUTATE)
require_po_line_edit = _require(CATALOGUE_MUTATE, USERS_MANAGE)
require_returns_mutate = _require(SALES_RETURNS)
require_deliveries_mutate = _require(SALES_DELIVERIES)
require_receive = _require(STOCK_RECEIVE)
require_transfer = _require(STOCK_TRANSFER)
require_transfer_receive = _require(STOCK_TRANSFER, TILL_SELL)
require_books_mutate = _require(BOOKS_MUTATE)
require_customers_mutate = _require(SALES_CUSTOMERS)
require_customers_patch = _require(SALES_CUSTOMERS, USERS_MANAGE, PO_RAISE)
require_home_performance = _require(BOOKS_MUTATE, CATALOGUE_MUTATE, PO_RAISE)
require_cost_audit_view = _require(STOCK_COST_VIEW)
require_picks_mutate = _require(STOCK_TRANSFER, TILL_SELL, SALES_DELIVERIES)
# Commission amounts are pay information: books or staff managers only.
require_commission_view = _require(BOOKS_MUTATE, USERS_MANAGE)
# Names of active sales colleagues for the till and invoice screens.
require_sales_staff_options = _require(TILL_SELL, SALES_QUOTES, BOOKS_MUTATE, USERS_MANAGE)
