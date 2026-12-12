"""Firstout-owned query and action capabilities, never client-provided field names."""

from __future__ import annotations

from dataclasses import dataclass

from app.models.account import Account
from app.models.bill import Bill, BillLine
from app.models.books_event import BooksEvent
from app.models.credit_note import CreditNote
from app.models.customer import Customer
from app.models.delivery import Delivery
from app.models.journal import JournalEntry
from app.models.layby import Layby
from app.models.location import Location
from app.models.location_bin import BinStock
from app.models.payment import Payment
from app.models.pick import Pick
from app.models.price_list import PriceList
from app.models.proforma import Proforma
from app.models.purchase_order import PurchaseOrder
from app.models.quote import Quote
from app.models.repeating_invoice import RepeatingInvoice
from app.models.role import Role
from app.models.sales_order import SalesOrder
from app.models.sku_supplier_price import SkuSupplierPrice
from app.models.stock_return import StockReturn
from app.models.supplier import Supplier
from app.models.tax_invoice import InvoiceLine, TaxInvoice
from app.models.transfer import Transfer
from app.models.user import User
from app.models.sku import Sku
from app.permissions import (
    BOOKS_JOURNALS,
    BOOKS_MUTATE,
    CATALOGUE_MUTATE,
    SALES_CUSTOMERS,
    SALES_DELIVERIES,
    SALES_LAYBYS,
    SALES_ORDERS,
    SALES_QUOTES,
    SALES_RETURNS,
    STOCK_RECEIVE,
    STOCK_TRANSFER,
    USERS_MANAGE,
)


@dataclass(frozen=True)
class WorkspaceDefinition:
    model: type
    fields: dict[str, str]
    editable: frozenset[str]
    actions: frozenset[str]
    permission: str
    archive_field: str = "is_archived"
    read_permission: str = ""
    # Id fields the free-text search still reads (see searched_fields).
    searched_ids: frozenset[str] = frozenset()


COMMON = {"created_at": "date", "updated_at": "date"}
ARCHIVE = frozenset({"archive", "restore"})
DEFINITIONS = {
    "skus": WorkspaceDefinition(
        Sku,
        {
            **COMMON,
            "name": "text",
            "our_ref": "text",
            "our_barcode": "text",
            "category": "text",
            "subcategory": "text",
            "colour_name": "text",
            "main_material": "text",
            "material_family": "text",
            # Main or any other material.
            "material": "text_any",
            "preferred_supplier_id": "text",
            "preferred_supplier_name": "text",
            "is_kit": "boolean",
            "is_sellable": "boolean",
            "do_not_reorder": "boolean",
            "retail_inc_vat": "number",
            "on_hand": "number",
            "held": "number",
            "available": "number",
            "on_order": "number",
            # Names of the locations holding stock above zero; eq/ne match any one of them.
            "stocked_at": "text_any",
            "below_reorder_min": "boolean",
        },
        frozenset(),
        ARCHIVE,
        CATALOGUE_MUTATE,
    ),
    "customers": WorkspaceDefinition(
        Customer,
        {
            **COMMON,
            "name": "text",
            "email": "text",
            "phone": "text",
            "customer_type": "text",
            "price_classification": "text",
            "price_tier": "text",
            "open_invoices_zar": "number",
            "overdue_invoices_zar": "number",
            "active_laybys_zar": "number",
            "on_hold": "boolean",
            "payment_terms_days": "number",
            "last_purchase_date": "date",
            "billing_address": "text",
        },
        frozenset(
            {
                "name",
                "email",
                "phone",
                "vat_number",
                "billing_address",
                "price_classification",
                "price_tier",
                "payment_terms_days",
                "price_list_id",
                "credit_limit",
                "on_hold",
                "on_hold_reason",
            }
        ),
        ARCHIVE | {"edit"},
        SALES_CUSTOMERS,
    ),
    "suppliers": WorkspaceDefinition(
        Supplier,
        {
            **COMMON,
            "name": "text",
            "default_currency": "text",
            "vat_number": "text",
            "address": "text",
        },
        frozenset({"name", "default_currency", "vat_number", "address"}),
        ARCHIVE | {"edit"},
        CATALOGUE_MUTATE,
    ),
    "price-lists": WorkspaceDefinition(
        PriceList,
        {**COMMON, "name": "text"},
        frozenset({"name"}),
        ARCHIVE | {"edit", "delete"},
        CATALOGUE_MUTATE,
    ),
    "locations": WorkspaceDefinition(
        Location,
        {**COMMON, "name": "text", "type": "text"},
        frozenset({"name"}),
        ARCHIVE | {"edit"},
        STOCK_RECEIVE,
    ),
    "users": WorkspaceDefinition(
        User,
        {"display_name": "text", "email": "text", "role": "text", "is_disabled": "boolean"},
        frozenset(),
        frozenset({"disable", "enable"}),
        USERS_MANAGE,
        archive_field="is_disabled",
        read_permission=USERS_MANAGE,
    ),
    "roles": WorkspaceDefinition(
        Role,
        {
            "name": "text",
            "slug": "text",
            "permissions": "text",
            "is_system": "boolean",
            "is_owner_preset": "boolean",
        },
        frozenset(),
        frozenset({"delete"}),
        USERS_MANAGE,
        archive_field="",
        read_permission=USERS_MANAGE,
    ),
    "accounts": WorkspaceDefinition(
        Account,
        {
            **COMMON,
            "code": "text",
            "name": "text",
            "type": "text",
            "tax_treatment": "text",
            "balance_zar": "number",
            "is_bank": "boolean",
        },
        frozenset({"name", "tax_treatment", "is_bank"}),
        ARCHIVE | {"edit"},
        BOOKS_MUTATE,
    ),
    "repeating-invoices": WorkspaceDefinition(
        RepeatingInvoice,
        {
            **COMMON,
            "name": "text",
            "customer_name": "text",
            "day_of_month": "number",
            "next_date": "date",
            "end_date": "date",
            "is_active": "boolean",
        },
        frozenset({"name", "day_of_month", "next_date"}),
        frozenset({"edit", "pause", "resume"}),
        BOOKS_MUTATE,
        archive_field="is_active",
    ),
    "proformas": WorkspaceDefinition(
        Proforma,
        {
            **COMMON,
            "invoice_number": "text",
            "supplier_name": "text",
            "currency": "text",
            "invoice_date": "date",
        },
        frozenset(),
        ARCHIVE,
        CATALOGUE_MUTATE,
    ),
    "quotes": WorkspaceDefinition(
        Quote,
        {
            **COMMON,
            "quote_number": "text",
            "customer_name": "text",
            "sales_staff_id": "text",
            "sales_staff_name": "text",
            "state": "text",
            "issue_date": "date",
            "valid_until": "date",
            "item_count": "number",
            "total_inc_vat": "number",
        },
        frozenset(),
        frozenset({"delete"}),
        SALES_QUOTES,
        # Lifecycle Open / Converted: converted and accepted quotes are read-only.
        archive_field="is_converted",
    ),
    "payments": WorkspaceDefinition(
        Payment,
        {
            **COMMON,
            "payment_number": "text",
            "direction": "text",
            "party_name": "text",
            "document_number": "text",
            "tender": "text",
            "reference": "text",
            "currency": "text",
            "amount": "number",
            "amount_zar": "number",
            "fx_gain_loss_zar": "number",
            "bank_account_code": "text",
            "amount_on_account": "number",
            "paid_on": "date",
            "is_reconciled": "boolean",
        },
        frozenset(),
        # Voiding needs a reason and has its own endpoint, never a bulk action.
        frozenset(),
        BOOKS_MUTATE,
        archive_field="is_voided",
    ),
    "bills": WorkspaceDefinition(
        Bill,
        {
            **COMMON,
            "bill_number": "text",
            "supplier_id": "text",
            "supplier_name": "text",
            "supplier_ref": "text",
            "issue_date": "date",
            "due_date": "date",
            "currency": "text",
            "amount_foreign": "number",
            "amount_zar": "number",
            "balance_zar": "number",
            "status": "text",
            "attachment_count": "number",
        },
        frozenset(),
        ARCHIVE,
        BOOKS_MUTATE,
    ),
    "invoices": WorkspaceDefinition(
        TaxInvoice,
        {
            **COMMON,
            "invoice_number": "text",
            "customer_id": "text",
            "customer_name": "text",
            "issue_date": "date",
            "due_date": "date",
            "subtotal_ex_vat": "number",
            "vat_amount": "number",
            "total_inc_vat": "number",
            "amount_paid": "number",
            "amount_credited": "number",
            "balance": "number",
            "status": "text",
            "sales_staff_id": "text",
            "sales_staff_name": "text",
            "source": "text",
        },
        frozenset(),
        # No delete: invoices are archived, and reversed with a credit note.
        ARCHIVE,
        BOOKS_MUTATE,
    ),
    # Warehouse pages. Read-only: dispatch, receive and cancel move stock and keep their own
    # per-record endpoints. read_permission stays "" because GET /transfers, /picks,
    # /deliveries and /purchase-orders only require a signed-in member of the business.
    "transfers": WorkspaceDefinition(
        Transfer,
        {
            **COMMON,
            "transfer_number": "text",
            "status": "text",
            "from_location_id": "text",
            "from_location_name": "text",
            "to_location_id": "text",
            "to_location_name": "text",
            "line_count": "number",
            "total_qty": "number",
            "dispatched_at": "date",
            "received_at": "date",
            "received_display_name": "text",
        },
        frozenset(),
        frozenset(),
        STOCK_TRANSFER,
        archive_field="is_closed",
    ),
    "picks": WorkspaceDefinition(
        Pick,
        {
            **COMMON,
            "number": "text",
            "source_type": "text",
            "item_label": "text",
            "kit_sku_our_ref": "text",
            "kit_qty": "number",
            "customer_name": "text",
            "status": "text",
            "staging_location_id": "text",
        },
        frozenset(),
        frozenset(),
        # The picks router accepts any of stock.transfer, till.sell or sales.deliveries;
        # with no actions this key is never checked.
        STOCK_TRANSFER,
        archive_field="is_closed",
    ),
    "deliveries": WorkspaceDefinition(
        Delivery,
        {
            **COMMON,
            "delivery_number": "text",
            "source_type": "text",
            "source_number": "text",
            "customer_name": "text",
            "location_id": "text",
            "location_name": "text",
            "status": "text",
            "delivery_date": "date",
            "carrier": "text",
            "tracking_number": "text",
            "carton_count": "number",
        },
        frozenset(),
        frozenset(),
        SALES_DELIVERIES,
        archive_field="is_closed",
    ),
    # Purchase orders on the water, landed or received; open and imported ones stay on the
    # Purchase orders page.
    "inbound-orders": WorkspaceDefinition(
        PurchaseOrder,
        {
            **COMMON,
            "po_number": "text",
            "supplier_id": "text",
            "supplier_name": "text",
            "supplier_ref": "text",
            "status": "text",
            "line_count": "number",
            "ordered_at": "date",
            "on_water_at": "date",
            "landed_at": "date",
            "received_at": "date",
            "received_location_id": "text",
        },
        frozenset(),
        frozenset(),
        STOCK_RECEIVE,
        archive_field="is_received",
    ),
    # Read-only document lists, like the warehouse pages above: their GET endpoints only need a
    # signed-in member of the business, and every action keeps its own per-record endpoint.
    # None has an archive lifecycle (imported history is the ``is_archive`` filter, not a toggle).
    "sales-orders": WorkspaceDefinition(
        SalesOrder,
        {
            **COMMON,
            "so_number": "text",
            "customer_id": "text",
            "customer_name": "text",
            "location_id": "text",
            "location_name": "text",
            "status": "text",
            "total_inc_vat": "number",
            "amount_paid": "number",
            "balance": "number",
            "hold_stock": "boolean",
            "awaiting_stock": "boolean",
            "is_archive": "boolean",
        },
        frozenset(),
        frozenset(),
        SALES_ORDERS,
        archive_field="",
    ),
    "laybys": WorkspaceDefinition(
        Layby,
        {
            **COMMON,
            "layby_number": "text",
            "customer_id": "text",
            "customer_name": "text",
            "location_id": "text",
            "location_name": "text",
            "status": "text",
            "due_date": "date",
            "total_inc_vat": "number",
            "amount_paid": "number",
            "balance": "number",
            "hold_stock": "boolean",
        },
        frozenset(),
        frozenset(),
        SALES_LAYBYS,
        archive_field="",
    ),
    "returns": WorkspaceDefinition(
        StockReturn,
        {
            **COMMON,
            "return_number": "text",
            "invoice_id": "text",
            "invoice_number": "text",
            "location_id": "text",
            "location_name": "text",
            "reason": "text",
            "disposition": "text",
            "status": "text",
        },
        frozenset(),
        frozenset(),
        SALES_RETURNS,
        archive_field="",
    ),
    "credit-notes": WorkspaceDefinition(
        CreditNote,
        {
            **COMMON,
            "credit_note_number": "text",
            "invoice_id": "text",
            "invoice_number": "text",
            "reason": "text",
            "issue_date": "date",
            "subtotal_ex_vat": "number",
            "vat_amount": "number",
            "total_inc_vat": "number",
        },
        frozenset(),
        frozenset(),
        BOOKS_MUTATE,
        archive_field="",
    ),
    # Every purchase order, imported history included: the Purchase orders page.
    "purchase-orders": WorkspaceDefinition(
        PurchaseOrder,
        {
            **COMMON,
            "po_number": "text",
            "supplier_id": "text",
            "supplier_name": "text",
            "supplier_ref": "text",
            "status": "text",
            "line_count": "number",
            # "Needs SKUs" is needs_sku_count > 0.
            "needs_sku_count": "number",
            "is_archive": "boolean",
            "ordered_at": "date",
            "on_water_at": "date",
            "landed_at": "date",
            "received_at": "date",
            "received_location_id": "text",
        },
        frozenset(),
        frozenset(),
        CATALOGUE_MUTATE,
        archive_field="",
    ),
    "journals": WorkspaceDefinition(
        JournalEntry,
        {
            "created_at": "date",
            "entry_date": "date",
            "journal_number": "text",
            "memo": "text",
            "source": "text",
            "status": "text",
            "document_type": "text",
            "debit_total_zar": "number",
            "credit_total_zar": "number",
        },
        frozenset(),
        frozenset(),
        BOOKS_JOURNALS,
        archive_field="",
    ),
    # Reports: RecordWorkspaceService.query reads every row from the list endpoint's own service
    # (record_workspace.REPORTS), with that endpoint's per-viewer visibility and cost masking.
    # ``model`` is only the main table read.
    "audit-events": WorkspaceDefinition(
        BooksEvent,
        {
            "at": "date",
            "source": "text",
            "origin": "text",
            "actor": "text",
            "summary": "text",
            "href": "text",
            "record_id": "text",
            "operation_id": "text",
        },
        frozenset(),
        frozenset(),
        USERS_MANAGE,
        archive_field="",
        # The audit page searches by record ID, as GET /audit/events?q= always has.
        searched_ids=frozenset({"record_id", "operation_id"}),
    ),
    "stock-by-bin": WorkspaceDefinition(
        BinStock,
        {
            "location_id": "text",
            "location_name": "text",
            "bin_code": "text",
            "sku_id": "text",
            "our_ref": "text",
            "sku_name": "text",
            "on_hand": "number",
            # The SKU's own archive flag, shown as a tag; not a lifecycle.
            "is_archived": "boolean",
        },
        frozenset(),
        frozenset(),
        STOCK_RECEIVE,
        archive_field="",
    ),
    "sales-history": WorkspaceDefinition(
        InvoiceLine,
        {
            "kind": "text",
            "document_number": "text",
            "issue_date": "date",
            "customer_id": "text",
            "customer_name": "text",
            "sku_id": "text",
            "our_ref": "text",
            "description": "text",
            "qty": "number",
            "ex_vat": "number",
            "vat_amount": "number",
            "inc_vat": "number",
        },
        frozenset(),
        frozenset(),
        BOOKS_MUTATE,
        archive_field="",
    ),
    "purchase-history": WorkspaceDefinition(
        BillLine,
        {
            "bill_number": "text",
            "issue_date": "date",
            "supplier_id": "text",
            "supplier_name": "text",
            "description": "text",
            "qty": "number",
            "currency": "text",
            # Null without stock.cost.view, so filters and sorts see no more than the column.
            "unit_amount": "number",
            "amount_foreign": "number",
            "bill_amount_zar": "number",
            "fx_rate_known": "boolean",
        },
        frozenset(),
        frozenset(),
        BOOKS_MUTATE,
        archive_field="",
    ),
    "supplier-prices": WorkspaceDefinition(
        SkuSupplierPrice,
        {
            "supplier_id": "text",
            "supplier_name": "text",
            "sku_id": "text",
            "our_ref": "text",
            "sku_name": "text",
            "supplier_sku": "text",
            "currency": "text",
            # Null without stock.cost.view.
            "latest_price": "number",
            "fixed_price": "number",
        },
        frozenset(),
        frozenset(),
        CATALOGUE_MUTATE,
        archive_field="",
    ),
}
