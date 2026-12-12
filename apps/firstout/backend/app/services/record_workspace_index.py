"""Light rows: one column select per workspace resource, with only what a query reads.

``RecordWorkspaceService.query`` filters, sorts and counts light rows, then loads full responses
for the page or token selection. A light row answers ``getattr`` with the value the resource's response has,
for every field the query asked for, so ``filter_rows``, ``archived`` and ``label`` run on it
unchanged. ``tests/test_record_workspace_index.py`` holds both equal, field by field.
"""

from __future__ import annotations

import uuid
from collections import defaultdict
from collections.abc import Awaitable, Callable, Collection
from dataclasses import dataclass
from decimal import Decimal
from types import SimpleNamespace
from typing import Optional

from f0rge_db.organisation import tenant_id_ctx
from pydantic import EmailStr, TypeAdapter
from sqlalchemy import Select, String, and_, case, exists, func, select, type_coerce
from sqlalchemy.ext.asyncio import AsyncSession
from sqlalchemy.orm import aliased
from sqlalchemy.sql import ColumnElement

from app.crud.account import AccountCRUD
from app.crud.customer import CustomerCRUD, CustomerInvoiceAgg, CustomerLaybyAgg
from app.crud.user import require_directory_tenant
from app.models.account import Account
from app.models.bill import Bill, BillAttachment
from app.models.catalogue_list import Material, SkuCategory, SkuMaterial
from app.models.credit_note import CreditNote
from app.models.customer import Customer
from app.models.delivery import Delivery, DeliveryStatus
from app.models.journal import JournalEntry, JournalLine
from app.models.layby import Layby
from app.models.location import Location
from app.models.membership import Membership
from app.models.payment import Payment, PaymentAllocation
from app.models.pick import Pick, PickLine, PickStatus
from app.models.price_list import PriceList
from app.models.proforma import Proforma
from app.models.purchase_order import PoLine, PurchaseOrder, PurchaseOrderStatus
from app.models.quote import Quote, QuoteLine, QuoteStatus
from app.models.repeating_invoice import RepeatingInvoice
from app.models.role import Role, RolePermission
from app.models.sales_order import SalesOrder
from app.models.sales_staff import SalesStaff
from app.models.sku import Sku
from app.models.sku_bom_line import SkuBomLine
from app.models.stock_return import StockReturn
from app.models.supplier import Supplier
from app.models.tax_invoice import TaxInvoice
from app.models.transfer import Transfer, TransferLine, TransferStatus
from app.models.user import User
from app.schemas.record_workspace import pick_item_label
from app.services.bills import bill_status
from app.services.invoices import lifecycle_fields, response_money
from app.services.picks import PickService
from app.services.purchase_orders import INBOUND_STATUSES
from app.services.quotes import quote_state
from app.services.record_workspace_registry import DEFINITIONS
from app.services.vat import CENT, current_vat_rate, inc_vat_or_none
from app.shop_dates import shop_date, shop_today


@dataclass(frozen=True)
class DerivedFields:
    fields: frozenset[str]
    fill: Callable[[AsyncSession, list[SimpleNamespace]], Awaitable[None]]
    reads: tuple[str, ...] = ()


@dataclass(frozen=True)
class LightIndex:
    # Field -> SQL for the value the response shows. Only the fields a query reads are selected.
    columns: dict[str, ColumnElement]
    # Which records the screen lists, and the left joins behind ``columns``. PostgreSQL drops a
    # left join none of the selected columns use.
    scope: Callable[[Select], Select] = lambda statement: statement
    derived: tuple[DerivedFields, ...] = ()


async def light_rows(
    db: AsyncSession,
    resource: str,
    fields: Collection[str] = (),
    ids: Optional[Collection[uuid.UUID]] = None,
    where: Collection[ColumnElement[bool]] = (),
) -> list[SimpleNamespace]:
    """Every record of the resource in this tenant (or those of ``ids``) that passes ``where``,
    carrying ``fields`` plus its id and lifecycle."""
    index, definition = INDEXES[resource], DEFINITIONS[resource]
    wanted = {"id", definition.archive_field, *fields}
    derived = [group for group in index.derived if wanted & group.fields]
    for group in derived:
        wanted.update(group.reads)
    statement = index.scope(
        select(
            *(column.label(name) for name, column in index.columns.items() if name in wanted)
        ).select_from(definition.model)
    )
    if definition.model is not User:
        statement = statement.where(definition.model.team_id == tenant_id_ctx.get())
    if ids is not None:
        statement = statement.where(definition.model.id.in_(ids))
    if where:
        statement = statement.where(*where)
    result = await db.execute(statement)
    names = tuple(result.keys())
    # Not SQLAlchemy rows: label() probes names a row lacks, which those answer slowly.
    rows = [SimpleNamespace(**dict(zip(names, row))) for row in result]
    if rows:
        for group in derived:
            await group.fill(db, rows)
    return rows


def _columns(model, *names: str, **expressions: ColumnElement) -> dict[str, ColumnElement]:
    return {
        name: getattr(model, name) for name in ("id", "created_at", "updated_at", *names)
    } | expressions


def _total(aggregate: ColumnElement, owner: ColumnElement) -> ColumnElement:
    """A sum or count over a record's lines, zero without any."""
    return func.coalesce(select(aggregate).where(owner).scalar_subquery(), 0)


async def _fill_sku_materials(db: AsyncSession, rows: list[SimpleNamespace]) -> None:
    others: dict[uuid.UUID, list[str]] = defaultdict(list)
    for sku_id, name in await db.execute(
        select(SkuMaterial.sku_id, Material.name)
        .join(Material, Material.id == SkuMaterial.material_id)
        .where(SkuMaterial.team_id == tenant_id_ctx.get(), Material.team_id == SkuMaterial.team_id)
        .order_by(SkuMaterial.sku_id, SkuMaterial.position)
    ):
        others[sku_id].append(name)
    for row in rows:
        main = [] if row.main_material is None else [row.main_material]
        row.material = main + others.get(row.id, [])


async def _fill_retail_prices(db: AsyncSession, rows: list[SimpleNamespace]) -> None:
    vat_rate = await current_vat_rate(db)
    for row in rows:
        row.retail_inc_vat = inc_vat_or_none(row.retail_ex_vat, vat_rate)


async def _fill_customer_invoices(db: AsyncSession, rows: list[SimpleNamespace]) -> None:
    ids, crud = [row.id for row in rows], CustomerCRUD(db)
    invoices = await crud.invoice_aggregates_for_customers(ids, shop_today())
    for row in rows:
        owing = invoices.get(row.id, CustomerInvoiceAgg())
        row.open_invoices_zar = owing.open_zar.quantize(CENT)
        row.overdue_invoices_zar = owing.overdue_zar.quantize(CENT)
        row.last_purchase_date = owing.last_purchase_date


async def _fill_customer_laybys(db: AsyncSession, rows: list[SimpleNamespace]) -> None:
    laybys = await CustomerCRUD(db).layby_aggregates_for_customers([row.id for row in rows])
    for row in rows:
        row.active_laybys_zar = laybys.get(row.id, CustomerLaybyAgg()).active_zar.quantize(CENT)


async def _fill_quotes(_db: AsyncSession, rows: list[SimpleNamespace]) -> None:
    today = shop_today()
    for row in rows:
        row.state = quote_state(row, today)


async def _fill_quote_issue_dates(_db: AsyncSession, rows: list[SimpleNamespace]) -> None:
    for row in rows:
        row.issue_date = shop_date(row.created_at)


async def _fill_bills(_db: AsyncSession, rows: list[SimpleNamespace]) -> None:
    today = shop_today()
    for row in rows:
        row.status = bill_status(row, today)


async def _fill_invoices(_db: AsyncSession, rows: list[SimpleNamespace]) -> None:
    for row in rows:
        lifecycle = lifecycle_fields(row)  # Reads the stored total, so before rounding it.
        row.status, row.source = lifecycle["status"], lifecycle["source"]
        row.vat_amount = response_money(row, row.vat_amount)
        row.total_inc_vat = response_money(row, row.total_inc_vat)


async def _fill_picks(db: AsyncSession, rows: list[SimpleNamespace]) -> None:
    lines: dict[uuid.UUID, list[tuple[str, str]]] = defaultdict(list)
    for pick_id, our_ref, name in await db.execute(
        select(PickLine.pick_id, Sku.our_ref, Sku.name)
        .join(Sku, _ours(Sku, PickLine.sku_id, PickLine))
        .where(PickLine.team_id == tenant_id_ctx.get())
    ):
        lines[pick_id].append((our_ref, name))
    for row in rows:
        row.item_label = pick_item_label(
            row.number, row.kit_sku_our_ref, row.kit_sku_name, lines.get(row.id, [])
        )


async def _fill_pick_statuses(db: AsyncSession, rows: list[SimpleNamespace]) -> None:
    statuses = await PickService(db).reported_staged_statuses(
        [row.id for row in rows if row.status == PickStatus.STAGED]
    )
    for row in rows:
        row.status = statuses.get(row.id, row.status)
        row.is_closed = row.status in (PickStatus.STAGED, PickStatus.CANCELLED)


_from_location, _to_location = aliased(Location), aliased(Location)
_purchase_orders = _columns(
    PurchaseOrder,
    *("po_number", "supplier_id", "supplier_ref", "ordered_at", "on_water_at"),
    *("landed_at", "received_at", "received_location_id", "is_archive"),
    status=type_coerce(PurchaseOrder.status, String),
    supplier_name=Supplier.name,
    line_count=_total(func.count(), PoLine.po_id == PurchaseOrder.id),
    needs_sku_count=_total(
        func.count(), and_(PoLine.po_id == PurchaseOrder.id, PoLine.sku_id.is_(None))
    ),
    is_received=PurchaseOrder.status == PurchaseOrderStatus.RECEIVED,
)


def _ours(target, key: ColumnElement, owner) -> ColumnElement:
    """Join ``target`` by ``key`` only within the listed record's business: a plain foreign key
    can point at another business's row, and the test database has no row-level security."""
    return and_(target.id == key, target.team_id == owner.team_id)


def _customer_and_location(model) -> Callable[[Select], Select]:
    return lambda statement: statement.outerjoin(
        Customer, _ours(Customer, model.customer_id, model)
    ).outerjoin(Location, _ours(Location, model.location_id, model))


_invoice_customer, _layby_customer, _order_customer = (aliased(Customer) for _ in range(3))
# BillService._legacy_attachment: a file only the previous release's column points to.
# Match Python str.strip(), including tabs/newlines in previous-release keys.
_legacy_key = func.btrim(
    Bill.pdf_storage_key,
    "\t\n\x0b\x0c\r\x1c\x1d\x1e\x1f \x85\xa0\u1680\u2000\u2001\u2002\u2003\u2004\u2005\u2006\u2007\u2008\u2009\u200a\u2028\u2029\u202f\u205f\u3000",
)
_legacy_bill_file = and_(
    _legacy_key != "",
    ~exists().where(
        BillAttachment.bill_id == Bill.id,
        BillAttachment.storage_key == _legacy_key,
    ),
)


async def _fill_permissions(db: AsyncSession, rows: list[SimpleNamespace]) -> None:
    grants: dict[uuid.UUID, list[str]] = defaultdict(list)
    for role_id, key in await db.execute(
        select(RolePermission.role_id, RolePermission.key).where(
            RolePermission.team_id == tenant_id_ctx.get(),
            RolePermission.role_id.in_([row.id for row in rows]),
        )
    ):
        grants[role_id].append(key)
    for row in rows:
        row.permissions = sorted(grants[row.id])


async def _fill_balances(db: AsyncSession, rows: list[SimpleNamespace]) -> None:
    balances = await AccountCRUD(db).get_balances(account_ids=[row.id for row in rows])
    for row in rows:
        row.balance_zar = balances.get(row.id, Decimal(0))


_email = TypeAdapter(EmailStr)


async def _fill_user_emails(_db: AsyncSession, rows: list[SimpleNamespace]) -> None:
    for row in rows:
        row.email = _email.validate_python(row.email)


INDEXES: dict[str, LightIndex] = {
    "locations": LightIndex(_columns(Location, "name", "type", "is_archived", "archived_at")),
    "roles": LightIndex(
        _columns(Role, "name", "slug", "is_system", "is_owner_preset"),
        derived=(DerivedFields(frozenset({"permissions"}), _fill_permissions),),
    ),
    "accounts": LightIndex(
        _columns(
            Account, "code", "name", "type", "tax_treatment", "is_bank", "is_system", "is_archived"
        ),
        derived=(DerivedFields(frozenset({"balance_zar"}), _fill_balances),),
    ),
    "users": LightIndex(
        _columns(
            User,
            "email",
            "display_name",
            role=case((Membership.is_legacy_home, User.role), else_=Membership.role),
            is_disabled=User.is_disabled | Membership.is_disabled,
        ),
        lambda statement: statement.join(Membership, Membership.user_id == User.id).where(
            Membership.team_id == require_directory_tenant(), User.role != "system"
        ),
        derived=(DerivedFields(frozenset({"email"}), _fill_user_emails),),
    ),
    # Stock figures (on_hand, held, available, on_order, stocked_at, below_reorder_min) are not
    # here: RecordWorkspaceService._sku_figures fetches them in bulk when asked for.
    "skus": LightIndex(
        _columns(
            Sku,
            *("is_archived", "name", "our_ref", "our_barcode", "category", "colour_name"),
            *("preferred_supplier_id", "is_sellable", "do_not_reorder", "retail_ex_vat"),
            subcategory=SkuCategory.name,
            main_material=Material.name,
            material_family=Material.family,
            preferred_supplier_name=Supplier.name,
            is_kit=exists().where(
                SkuBomLine.parent_sku_id == Sku.id, SkuBomLine.team_id == Sku.team_id
            ),
        ),
        lambda statement: (
            statement.outerjoin(
                SkuCategory,
                and_(SkuCategory.id == Sku.subcategory_id, SkuCategory.team_id == Sku.team_id),
            )
            .outerjoin(
                Material, and_(Material.id == Sku.main_material_id, Material.team_id == Sku.team_id)
            )
            .outerjoin(
                Supplier,
                and_(Supplier.id == Sku.preferred_supplier_id, Supplier.team_id == Sku.team_id),
            )
        ),
        derived=(
            DerivedFields(frozenset({"material"}), _fill_sku_materials, ("main_material",)),
            DerivedFields(frozenset({"retail_inc_vat"}), _fill_retail_prices, ("retail_ex_vat",)),
        ),
    ),
    "customers": LightIndex(
        _columns(
            Customer,
            *("is_archived", "name", "email", "phone", "customer_type", "price_classification"),
            *("price_tier", "on_hold", "payment_terms_days", "billing_address"),
        ),
        derived=(
            DerivedFields(
                frozenset({"open_invoices_zar", "overdue_invoices_zar", "last_purchase_date"}),
                _fill_customer_invoices,
            ),
            DerivedFields(frozenset({"active_laybys_zar"}), _fill_customer_laybys),
        ),
    ),
    "suppliers": LightIndex(
        _columns(Supplier, "is_archived", "name", "default_currency", "vat_number", "address")
    ),
    "price-lists": LightIndex(
        _columns(PriceList, "is_archived", "name", "till_require_listed_price")
    ),
    "repeating-invoices": LightIndex(
        _columns(
            RepeatingInvoice,
            *("is_active", "name", "day_of_month", "next_date", "end_date"),
            customer_name=Customer.name,
        ),
        lambda statement: statement.outerjoin(
            Customer, _ours(Customer, RepeatingInvoice.customer_id, RepeatingInvoice)
        ),
    ),
    "proformas": LightIndex(
        _columns(
            Proforma,
            *("is_archived", "invoice_number", "currency", "invoice_date"),
            supplier_name=Supplier.name,
        ),
        lambda statement: statement.outerjoin(
            Supplier, _ours(Supplier, Proforma.supplier_id, Proforma)
        ),
    ),
    "quotes": LightIndex(
        _columns(
            Quote,
            *("quote_number", "sales_staff_id", "status", "valid_until", "total_inc_vat"),
            is_converted=Quote.status.in_((QuoteStatus.CONVERTED, QuoteStatus.ACCEPTED)),
            customer_name=Customer.name,
            sales_staff_name=SalesStaff.name,
            item_count=_total(func.sum(QuoteLine.qty), QuoteLine.quote_id == Quote.id),
        ),
        lambda statement: statement.outerjoin(
            Customer, _ours(Customer, Quote.customer_id, Quote)
        ).outerjoin(SalesStaff, _ours(SalesStaff, Quote.sales_staff_id, Quote)),
        derived=(
            DerivedFields(frozenset({"state"}), _fill_quotes, ("status", "valid_until")),
            DerivedFields(frozenset({"issue_date"}), _fill_quote_issue_dates, ("created_at",)),
        ),
    ),
    "payments": LightIndex(
        _columns(
            Payment,
            *("payment_number", "tender", "reference", "currency", "amount", "amount_zar"),
            *("fx_gain_loss_zar", "paid_on", "is_reconciled", "bank_account_code"),
            direction=type_coerce(Payment.direction, String),
            party_name=func.coalesce(Customer.name, Supplier.name),
            amount_on_account=case(
                (
                    and_(Payment.customer_id.is_not(None), Payment.voided_at.is_(None)),
                    Payment.amount
                    - _total(
                        func.sum(PaymentAllocation.amount),
                        and_(
                            PaymentAllocation.payment_id == Payment.id,
                            PaymentAllocation.team_id == Payment.team_id,
                            PaymentAllocation.reversed_at.is_(None),
                        ),
                    ),
                ),
                else_=0,
            ),
            # An imported bill shows its supplier's own number (bill_display_number).
            document_number=case(
                (Payment.invoice_id.is_not(None), TaxInvoice.invoice_number),
                (and_(Bill.is_archive, Bill.supplier_ref != ""), Bill.supplier_ref),
                else_=Bill.bill_number,
            ),
            is_voided=Payment.voided_at.is_not(None),
        ),
        lambda statement: (
            statement.outerjoin(TaxInvoice, _ours(TaxInvoice, Payment.invoice_id, Payment))
            .outerjoin(
                Customer,
                _ours(
                    Customer, func.coalesce(Payment.customer_id, TaxInvoice.customer_id), Payment
                ),
            )
            .outerjoin(Bill, _ours(Bill, Payment.bill_id, Payment))
            .outerjoin(
                Supplier,
                _ours(Supplier, func.coalesce(Payment.supplier_id, Bill.supplier_id), Payment),
            )
        ),
    ),
    "bills": LightIndex(
        _columns(
            Bill,
            *("bill_number", "supplier_id", "supplier_ref", "issue_date", "due_date", "currency"),
            *("amount_foreign", "amount_zar", "is_archive", "approval_status", "payment_status"),
            supplier_name=Supplier.name,
            balance_zar=case(
                (Bill.voided_at.is_not(None), 0), else_=Bill.amount_zar - Bill.amount_paid_zar
            ),
            attachment_count=_total(func.count(), BillAttachment.bill_id == Bill.id)
            + case((_legacy_bill_file, 1), else_=0),
            is_archived=Bill.archived_at.is_not(None),
            voided_at=Bill.voided_at,
        ),
        # Live bills only; Cin7 imports stay in Searchable history.
        lambda statement: statement.outerjoin(
            Supplier, _ours(Supplier, Bill.supplier_id, Bill)
        ).where(Bill.is_archive.is_(False)),
        derived=(
            DerivedFields(
                frozenset({"status"}),
                _fill_bills,
                ("is_archive", "approval_status", "payment_status", "due_date", "voided_at"),
            ),
        ),
    ),
    "invoices": LightIndex(
        _columns(
            TaxInvoice,
            *("invoice_number", "customer_id", "issue_date", "due_date", "subtotal_ex_vat"),
            *("vat_amount", "total_inc_vat", "amount_paid", "amount_credited", "balance"),
            *("is_archive", "payment_status", "on_account", "source", "archived_at"),
            "sales_staff_id",
            customer_name=Customer.name,
            sales_staff_name=SalesStaff.name,
            is_archived=TaxInvoice.archived_at.is_not(None),
        ),
        lambda statement: statement.outerjoin(
            Customer, _ours(Customer, TaxInvoice.customer_id, TaxInvoice)
        ).outerjoin(SalesStaff, _ours(SalesStaff, TaxInvoice.sales_staff_id, TaxInvoice)),
        derived=(
            DerivedFields(
                frozenset({"status", "source", "vat_amount", "total_inc_vat"}),
                _fill_invoices,
                (
                    "is_archive",
                    "amount_credited",
                    "total_inc_vat",
                    "payment_status",
                    "due_date",
                    "on_account",
                    "source",
                    "archived_at",
                    "vat_amount",
                ),
            ),
        ),
    ),
    "transfers": LightIndex(
        _columns(
            Transfer,
            *("transfer_number", "status", "from_location_id", "to_location_id"),
            *("dispatched_at", "received_at", "received_display_name"),
            from_location_name=_from_location.name,
            to_location_name=_to_location.name,
            line_count=_total(func.count(), TransferLine.transfer_id == Transfer.id),
            total_qty=_total(
                func.sum(TransferLine.qty_dispatched), TransferLine.transfer_id == Transfer.id
            ),
            is_closed=Transfer.status.in_((TransferStatus.RECEIVED, TransferStatus.CANCELLED)),
        ),
        lambda statement: statement.outerjoin(
            _from_location, _ours(_from_location, Transfer.from_location_id, Transfer)
        ).outerjoin(_to_location, _ours(_to_location, Transfer.to_location_id, Transfer)),
    ),
    "picks": LightIndex(
        _columns(
            Pick,
            *("number", "source_type", "kit_qty", "status", "staging_location_id"),
            kit_sku_our_ref=Sku.our_ref,
            kit_sku_name=Sku.name,
            customer_name=Customer.name,
        ),
        lambda statement: statement.outerjoin(Sku, _ours(Sku, Pick.kit_sku_id, Pick)).outerjoin(
            Customer, _ours(Customer, Pick.customer_id, Pick)
        ),
        derived=(
            DerivedFields(
                frozenset({"item_label"}),
                _fill_picks,
                ("number", "kit_sku_our_ref", "kit_sku_name"),
            ),
            DerivedFields(frozenset({"status", "is_closed"}), _fill_pick_statuses, ("status",)),
        ),
    ),
    "deliveries": LightIndex(
        _columns(
            Delivery,
            *("delivery_number", "source_type", "location_id", "status", "delivery_date"),
            *("carrier", "tracking_number", "carton_count"),
            # ck_deliveries_source: exactly the one source document of its type.
            invoice_number=TaxInvoice.invoice_number,
            source_number=func.coalesce(
                TaxInvoice.invoice_number, Layby.layby_number, SalesOrder.so_number
            ),
            customer_name=func.coalesce(
                _invoice_customer.name, _layby_customer.name, _order_customer.name
            ),
            location_name=Location.name,
            is_closed=Delivery.status.in_((DeliveryStatus.DELIVERED, DeliveryStatus.CANCELLED)),
        ),
        lambda statement: (
            statement.outerjoin(TaxInvoice, _ours(TaxInvoice, Delivery.invoice_id, Delivery))
            .outerjoin(
                _invoice_customer, _ours(_invoice_customer, TaxInvoice.customer_id, Delivery)
            )
            .outerjoin(Layby, _ours(Layby, Delivery.layby_id, Delivery))
            .outerjoin(_layby_customer, _ours(_layby_customer, Layby.customer_id, Delivery))
            .outerjoin(SalesOrder, _ours(SalesOrder, Delivery.sales_order_id, Delivery))
            .outerjoin(_order_customer, _ours(_order_customer, SalesOrder.customer_id, Delivery))
            .outerjoin(Location, _ours(Location, Delivery.location_id, Delivery))
        ),
    ),
    "inbound-orders": LightIndex(
        _purchase_orders,
        # On the water, landed or received, without imported history: the Receive page.
        lambda statement: statement.outerjoin(
            Supplier, _ours(Supplier, PurchaseOrder.supplier_id, PurchaseOrder)
        ).where(PurchaseOrder.status.in_(INBOUND_STATUSES), PurchaseOrder.is_archive.is_(False)),
    ),
    "purchase-orders": LightIndex(
        _purchase_orders,
        lambda statement: statement.outerjoin(
            Supplier, _ours(Supplier, PurchaseOrder.supplier_id, PurchaseOrder)
        ),
    ),
    "sales-orders": LightIndex(
        _columns(
            SalesOrder,
            *("so_number", "customer_id", "location_id", "status", "total_inc_vat"),
            *("amount_paid", "hold_stock", "awaiting_stock", "is_archive"),
            customer_name=Customer.name,
            location_name=Location.name,
            balance=SalesOrder.total_inc_vat - SalesOrder.amount_paid,
        ),
        _customer_and_location(SalesOrder),
    ),
    "laybys": LightIndex(
        _columns(
            Layby,
            *("layby_number", "customer_id", "location_id", "status", "due_date"),
            *("total_inc_vat", "amount_paid", "hold_stock"),
            customer_name=Customer.name,
            location_name=Location.name,
            balance=Layby.total_inc_vat - Layby.amount_paid,
        ),
        _customer_and_location(Layby),
    ),
    "returns": LightIndex(
        _columns(
            StockReturn,
            *("return_number", "invoice_id", "location_id", "reason", "disposition", "status"),
            invoice_number=TaxInvoice.invoice_number,
            location_name=Location.name,
        ),
        lambda statement: statement.outerjoin(
            TaxInvoice, _ours(TaxInvoice, StockReturn.invoice_id, StockReturn)
        ).outerjoin(Location, _ours(Location, StockReturn.location_id, StockReturn)),
    ),
    "credit-notes": LightIndex(
        _columns(
            CreditNote,
            *("credit_note_number", "invoice_id", "reason", "issue_date", "subtotal_ex_vat"),
            *("vat_amount", "total_inc_vat"),
            invoice_number=TaxInvoice.invoice_number,
        ),
        lambda statement: statement.outerjoin(
            TaxInvoice, _ours(TaxInvoice, CreditNote.invoice_id, CreditNote)
        ),
    ),
    # Journal entries have no updated_at.
    "journals": LightIndex(
        {
            **{
                name: getattr(JournalEntry, name)
                for name in ("id", "created_at", "entry_date", "journal_number", "memo")
                + ("source", "status", "document_type")
            },
            "debit_total_zar": _total(
                func.sum(JournalLine.debit_zar), JournalLine.entry_id == JournalEntry.id
            ),
            "credit_total_zar": _total(
                func.sum(JournalLine.credit_zar), JournalLine.entry_id == JournalEntry.id
            ),
        }
    ),
}
