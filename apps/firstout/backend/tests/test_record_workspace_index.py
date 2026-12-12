"""The record workspace's light index gives what filtering every full response gave.

``RecordWorkspaceService.query`` filters light rows and loads full responses for the page only.
The reference here does what it did before: build every response through the resource's list
service, then filter, sort and slice those. Both must agree on ids, order, totals, counts,
revisions, selections and items, for every filterable field, operator and sort.
"""

from __future__ import annotations

import datetime
import itertools
import uuid
from collections.abc import Iterator
from decimal import Decimal

import pytest
from sqlalchemy import select
from sqlalchemy.ext.asyncio import AsyncSession

from app.models.account import Account
from app.models.bill import Bill, BillApprovalStatus, BillAttachment
from app.models.catalogue_list import Material, SkuCategory, SkuMaterial
from app.models.credit_note import CreditNote
from app.models.customer import Customer
from app.models.delivery import Delivery, DeliverySourceType, DeliveryStatus
from app.models.inventory import LocationStock, SkuStock
from app.models.journal import JournalDocumentType, JournalEntry, JournalLine, JournalStatus
from app.models.layby import Layby, LaybyLine, LaybyStatus
from app.models.location import Location, LocationType
from app.models.payment import Payment, PaymentAllocation, PaymentDirection
from app.models.pick import Pick, PickAllocation, PickLine, PickSourceType, PickStatus
from app.models.price_list import PriceList, PriceListItem
from app.models.proforma import Proforma
from app.models.purchase_order import PoLine, PurchaseOrder, PurchaseOrderStatus
from app.models.quote import Quote, QuoteLine, QuoteStatus
from app.models.repeating_invoice import RepeatingInvoice, RepeatingInvoiceLine
from app.models.sales_order import SalesOrder, SalesOrderLine, SalesOrderStatus
from app.models.sales_staff import SalesStaff
from app.models.sku import Sku
from app.models.sku_bom_line import SkuBomLine
from app.models.stock_return import (
    StockReturn,
    StockReturnDisposition,
    StockReturnReason,
    StockReturnStatus,
)
from app.models.supplier import Supplier
from app.models.tax_invoice import TaxInvoice
from app.models.team import Team
from app.models.transfer import Transfer, TransferLine, TransferStatus
from app.models.user import User
from app.schemas.page import PageParams
from app.schemas.record_workspace import (
    WorkspaceDeliveryRow,
    WorkspaceInboundOrderRow,
    WorkspacePickRow,
    WorkspaceQuery,
    WorkspaceTransferRow,
)
from app.services.bills import BillService
from app.services.credit_notes import CreditNoteService
from app.services.customers_crm import CustomersCrmService
from app.services.deliveries import DeliveriesService
from app.services.invoices import InvoiceService
from app.services.journals import JournalService
from app.services.laybys import LaybysService
from app.services.payments import PaymentService
from app.services.picks import PickService
from app.services.price_lists import PriceListService
from app.services.proformas import ProformaService
from app.services.purchase_orders import PurchaseOrderService
from app.services.quotes import QuotesService
from app.services.record_workspace import REPORTS, RecordWorkspaceService
from app.services.record_workspace_filters import archived, filter_rows, revision
from app.services.record_workspace_index import light_rows
from app.services.record_workspace_registry import DEFINITIONS
from app.services.record_workspace_tokens import read_token
from app.services.repeating_invoices import RepeatingInvoiceService
from app.services.sales_orders import SalesOrdersService
from app.services.skus import SkuService
from app.services.stock_returns import StockReturnsService
from app.services.suppliers import SupplierService
from app.services.transfers import TransferService
from tests.conftest import OWNER_EMAIL, create_test_staff
from tests.test_record_workspace import query

# SKU fields RecordWorkspaceService fetches in bulk instead of the index.
STOCK_FIGURES = {"on_hand", "held", "available", "on_order", "stocked_at", "below_reorder_min"}
N = 24
TODAY = datetime.date.today()


def cycle(values: list, index: int):
    return values[index % len(values)]


def stamps(index: int) -> dict[str, datetime.datetime]:
    """Days and times that tie, straddle midnight and differ only by microseconds."""
    day = datetime.datetime(2026, 11, 1 + index % 5, cycle([0, 9, 23], index), 59 * (index % 2))
    return {
        "created_at": day,
        "updated_at": day + datetime.timedelta(days=index % 3, microseconds=index % 4),
    }


def aware(index: int, *, missing: int = 0):
    """A timezone-aware time, or None for every ``missing``-th record."""
    if missing and index % missing == 0:
        return None
    return datetime.datetime(2026, 10, 1 + index % 6, 22 + index % 2, tzinfo=datetime.timezone.utc)


async def seed(db: AsyncSession) -> None:
    """N records of every resource: missing values, ties, mixed case, every status, imported
    history, half-cent amounts, stock at several locations, kits and multi-line documents."""

    async def add(records: list) -> list:
        db.add_all(records)
        await db.flush()
        return records

    owner = await db.scalar(select(User.id).where(User.email == OWNER_EMAIL))
    n = range(N)
    suppliers = await add(
        [
            Supplier(
                name=f"{cycle(['Ikusasa', 'élan', 'acme'], i)} Supplier {i:02}",
                default_currency=cycle(["USD", "ZAR", "EUR"], i),
                vat_number=cycle([None, f"4{i:09}"], i),
                address=cycle([None, "", "12 Straße, Bedfordview"], i),
                is_archived=i % 5 == 0,
                **stamps(i),
            )
            for i in n
        ]
    )
    customers = await add(
        [
            Customer(
                name=f"{cycle(['Zola', 'adams', 'Émile'], i)} Customer {i:02}",
                email=cycle([None, f"person{i}@example.com", ""], i),
                phone=cycle([None, f"011 555 {i:04}"], i),
                customer_type=cycle(["retail", "trade"], i),
                price_classification=cycle(["Retail", "Stockist", "Wholesale", "Decorator"], i),
                price_tier=cycle(["standard", "Gold"], i),
                on_hold=i % 4 == 0,
                payment_terms_days=cycle([None, 0, 30, 60], i),
                billing_address=cycle([None, f"{i} Example Street"], i),
                is_archived=i % 6 == 0,
                **stamps(i),
            )
            for i in n
        ]
    )
    staff = await add([SalesStaff(name=name) for name in ("Index Thandi", "index Anna")])
    locations = await add(
        [
            Location(name=f"Index {kind.value} {i}", type=kind, is_archived=i == 3)
            for i, kind in enumerate([*LocationType, *LocationType][:4])
        ]
    )
    categories = await add([SkuCategory(name=f"Index {name}") for name in ("Sofas", "tables")])
    subcategories = await add(
        [SkuCategory(name=f"Index sub {i}", parent_id=categories[i % 2].id) for i in range(4)]
    )
    materials = await add(
        [
            Material(name=f"Index {name}", family=family)
            for name, family in (("Velvet", "fabric"), ("oak", "wood"), ("Brass", "metal"))
        ]
    )
    skus = await add(
        [
            Sku(
                our_ref=cycle([f"IDX-{i:02}", f"idx-{i:02}"], i),
                our_barcode=f"600{i:05}",
                name=f"{cycle(['Sofa', 'sofa', 'Chair'], i)} {i % 7}",
                design=f"Index design {i}",
                fabric=f"Index fabric {i}",
                category=cycle([None, categories[0].name, categories[1].name], i),
                category_id=cycle([None, categories[0].id, categories[1].id], i),
                subcategory_id=cycle([None, None, None, None, None, subcategories[1].id], i)
                or cycle([None, subcategories[0].id, None], i),
                colour_name=cycle([None, "Oat", "charcoal"], i),
                main_material_id=cycle([None, *(m.id for m in materials)], i),
                preferred_supplier_id=cycle([None, suppliers[1].id, suppliers[2].id], i),
                is_sellable=i % 5 != 0,
                do_not_reorder=i % 7 == 0,
                reorder_min=cycle([None, 3, 100], i),
                retail_ex_vat=cycle([None, Decimal("100.0050"), Decimal("8.7000")], i),
                stockist_ex_vat=cycle([None, Decimal("1.00")], i),
                photo_storage_key=cycle([None, f"sku-{i}.jpg"], i),
                is_archived=i % 6 == 0,
                **stamps(i),
            )
            for i in n
        ]
    )
    await add(
        [
            SkuMaterial(sku_id=skus[i].id, material_id=materials[(i + j) % 3].id, position=1 - j)
            for i in range(0, N, 2)
            for j in range(1 + i % 4 // 2)
        ]
        + [
            SkuBomLine(parent_sku_id=skus[i].id, component_sku_id=skus[i + 1].id, qty=2)
            for i in (8, 9)
        ]
        + [
            LocationStock(
                sku_id=skus[i].id,
                location_id=locations[(i + j) % 4].id,
                on_hand=cycle([Decimal("2.5"), 0, 7, Decimal("0.25")], i + j),
                unit_cost_zar=cycle([None, Decimal("55.5")], i + j),
            )
            for i in range(0, N, 3)
            for j in range(3)
        ]
        + [SkuStock(sku_id=skus[i].id, on_order=i % 4) for i in n]
    )
    price_lists = await add(
        [
            PriceList(
                name=f"{cycle(['Trade', 'retail'], i)} list {i:02}",
                is_archived=i % 4 == 0,
                **stamps(i),
            )
            for i in n
        ]
    )
    await add(
        [
            PriceListItem(price_list_id=price_lists[i].id, sku_id=sku.id, unit_ex_vat=10 + i)
            for i in n
            for sku in skus[: i % 4]
        ]
        + [
            Proforma(
                supplier_id=suppliers[i % 5].id,
                invoice_number=f"{cycle(['PF', 'pf'], i)}-{i:02}",
                invoice_date=datetime.date(2026, 10, 1 + i % 4),
                currency=cycle(["USD", "EUR"], i),
                pdf_storage_key=f"proforma-{i}.pdf",
                is_archived=i % 5 == 0,
                **stamps(i),
            )
            for i in n
        ]
        + [
            RepeatingInvoice(
                customer_id=customers[i % 7].id,
                name=cycle([None, f"Monthly {i % 9}", "", "weekly"], i),
                day_of_month=1 + i % 6,
                next_date=TODAY + datetime.timedelta(days=i % 5),
                end_date=cycle([None, TODAY, TODAY + datetime.timedelta(days=30)], i),
                is_active=i % 4 != 0,
                lines=[
                    RepeatingInvoiceLine(description="Line", qty=1, unit_ex_vat=9, sort_order=j)
                    for j in range(1 + i % 2)
                ],
                **stamps(i),
            )
            for i in n
        ]
    )

    def money(i: int) -> dict[str, Decimal]:
        return {
            "subtotal_ex_vat": cycle([Decimal("100.00"), Decimal("8.70")], i),
            "vat_amount": cycle([Decimal("15.00"), Decimal("1.31")], i),
            "total_inc_vat": cycle([Decimal("115.00"), Decimal("10.01")], i),
            "vat_rate": Decimal("0.15"),
        }

    invoices = await add(
        [
            TaxInvoice(
                invoice_number=f"{cycle(['INV', 'inv'], i)}-IDX-{i:02}",
                customer_id=customers[i % 9].id,
                issue_date=TODAY - datetime.timedelta(days=i % 8),
                due_date=cycle(
                    [None, *(TODAY + datetime.timedelta(days=d) for d in (-1, 0, 1))], i
                ),
                # Half-cent ties: live invoices show cents, imported ones keep four decimals.
                **money(i)
                | {
                    "vat_amount": cycle([Decimal("15.0050"), Decimal("15.0150"), Decimal(0)], i),
                    "total_inc_vat": cycle([Decimal("115.0050"), Decimal("115.0150")], i),
                },
                amount_paid=cycle([0, 0, Decimal("115.02"), 50, 0], i),
                amount_credited=cycle([0, 0, 0, 0, 0, 0, Decimal("115.02"), 10], i),
                is_archive=i % 11 == 10,
                on_account=i % 3 == 0,
                source=cycle(["manual", "till"], i),
                sales_staff_id=cycle([None, staff[0].id, staff[1].id], i),
                archived_at=aware(i) if i % 6 == 5 else None,
                **stamps(i),
            )
            for i in n
        ]
    )
    quotes = await add(
        [
            Quote(
                quote_number=f"QTE-IDX-{i:02}",
                customer_id=customers[i % 9].id,
                status=cycle(list(QuoteStatus), i),
                **money(i),
                valid_until=cycle(
                    [None, *(TODAY + datetime.timedelta(days=d) for d in (-1, 0, 1))], i // 2
                ),
                sales_staff_id=cycle([None, staff[0].id, staff[1].id], i),
                created_by_user_id=owner,
                lines=[
                    QuoteLine(sku_id=skus[j].id, qty=1 + i % 3, unit_ex_vat=10, description="x")
                    for j in range(i % 4)
                ],
                **stamps(i),
            )
            for i in n
        ]
    )
    orders = await add(
        [
            SalesOrder(
                so_number=f"SO-IDX-{i:02}",
                customer_id=customers[i % 9].id,
                quote_id=quotes[i].id if quotes[i].status == QuoteStatus.ACCEPTED else None,
                status=cycle(list(SalesOrderStatus), i),
                location_id=cycle([None, locations[0].id, locations[1].id], i),
                hold_stock=i % 2 == 0,
                awaiting_stock=i % 3 == 0,
                is_archive=i % 5 == 4,
                amount_paid=cycle([0, 1, Decimal("10.01")], i),
                **money(i),
                lines=[
                    SalesOrderLine(
                        sku_id=skus[i].id, qty=2, held_qty=i % 3, unit_ex_vat=1, description="x"
                    )
                ],
            )
            for i in n
        ]
    )
    laybys = await add(
        [
            Layby(
                layby_number=f"LAY-IDX-{i:02}",
                customer_id=customers[i % 9].id,
                location_id=locations[i % 2].id,
                due_date=TODAY + datetime.timedelta(days=i % 3 - 1),
                hold_stock=i % 2 == 0,
                status=cycle(list(LaybyStatus), i),
                **money(i),
                amount_paid=i % 3,
                created_by_user_id=owner,
                lines=[LaybyLine(sku_id=skus[i].id, qty=1, unit_ex_vat=1)],
                **stamps(i),
            )
            for i in n
        ]
    )
    accounts = list(await db.scalars(select(Account.id).order_by(Account.code).limit(2)))
    await add(
        [
            StockReturn(
                return_number=f"{cycle(['RET', 'ret'], i)}-IDX-{i:02}",
                invoice_id=invoices[i].id,
                location_id=locations[i % 3].id,
                reason=cycle(list(StockReturnReason), i),
                disposition=cycle(list(StockReturnDisposition), i),
                status=cycle(list(StockReturnStatus), i),
                created_by_user_id=owner,
                **stamps(i),
            )
            for i in n
        ]
        + [
            CreditNote(
                credit_note_number=f"{cycle(['CN', 'cn'], i)}-IDX-{i:02}",
                invoice_id=invoices[i].id,
                reason=cycle([None, "Damaged", "", "wrong colour"], i),
                issue_date=TODAY - datetime.timedelta(days=i % 4),
                **money(i),
                **stamps(i),
            )
            for i in n
        ]
        + [
            JournalEntry(
                document_type=cycle(list(JournalDocumentType), i),
                document_id=uuid.uuid4(),
                memo=cycle([None, f"Accrual {i}", "", "rent"], i),
                status=cycle(list(JournalStatus), i),
                entry_date=TODAY - datetime.timedelta(days=i % 5),
                source=cycle([None, "manual", "import:simplepay"], i),
                journal_number=cycle([None, f"JNL-IDX-{i:02}"], i),
                created_at=stamps(i)["created_at"],
                lines=[
                    JournalLine(
                        account_id=accounts[j],
                        debit_zar=Decimal(10 + i) if j == 0 else 0,
                        credit_zar=Decimal(10 + i) if j else 0,
                    )
                    for j in range(i % 3)
                ],
            )
            for i in n
        ]
    )
    bills = await add(
        [
            Bill(
                bill_number=f"BILL-IDX-{i:02}",
                supplier_id=suppliers[i % 5].id,
                supplier_ref=f"{cycle(['REF', 'ref'], i)}-{i}",
                issue_date=TODAY - datetime.timedelta(days=i % 6),
                due_date=cycle(
                    [None, *(TODAY + datetime.timedelta(days=d) for d in (-1, 0, 1))], i
                ),
                currency=cycle(["ZAR", "USD"], i),
                fx_to_zar=cycle([1, 18], i),
                amount_foreign=100 + i % 3,
                amount_zar=(100 + i % 3) * cycle([1, 18], i),
                amount_paid_foreign=cycle([0, 40, 0, 100 + i % 3], i),
                amount_paid_zar=cycle([0, 720, 0, (100 + i % 3) * 18], i),
                approval_status=cycle([*BillApprovalStatus, BillApprovalStatus.APPROVED], i // 2),
                # The last release's single file: alone, beside its copied row, or blank.
                pdf_storage_key=cycle([None, f" bill-{i}-0.pdf\t", f"old-{i}.pdf", "\r\n"], i),
                attachments=[
                    BillAttachment(
                        storage_key=f"bill-{i}-{j}.pdf",
                        filename="f.pdf",
                        content_type="application/pdf",
                    )
                    for j in range(i % 3)
                ],
                is_archive=i % 8 == 7,
                archived_at=aware(i) if i % 6 == 5 else None,
                **stamps(i),
            )
            for i in n
        ]
    )
    await add(
        [
            Payment(
                payment_number=f"PAY-IDX-{i:02}",
                bank_account_code=cycle([None, "1100", "1110", "1120"], i),
                direction=cycle(list(PaymentDirection), i),
                invoice_id=invoices[i].id if i % 2 == 0 and i % 6 != 2 else None,
                customer_id=invoices[i].customer_id if i % 6 == 2 else None,
                allocations=[
                    PaymentAllocation(
                        invoice_id=invoices[i].id, amount=2, amount_zar=2, cleared_zar=2
                    )
                ]
                if i % 6 == 2
                else [],
                # Odd bills include an imported one, shown by its supplier's number.
                bill_id=bills[i].id if i % 2 else None,
                amount=10 + i % 4,
                currency=cycle(["ZAR", "USD"], i),
                amount_zar=(10 + i % 4) * cycle([1, 18], i),
                fx_gain_loss_zar=cycle([0, Decimal("-3.5"), 2], i),
                paid_on=TODAY - datetime.timedelta(days=i % 5),
                tender=cycle([None, "cash", "eft"], i),
                reference=cycle([None, f"ref {i % 4}", ""], i),
                is_reconciled=i % 3 == 0,
                voided_at=aware(i) if i % 7 == 0 else None,
                **stamps(i),
            )
            for i in n
        ]
        + [
            Transfer(
                transfer_number=f"TRF-IDX-{i:02}",
                status=cycle(list(TransferStatus), i),
                from_location_id=locations[i % 4].id,
                to_location_id=locations[(i + 1 + i % 2) % 4].id,
                created_by_user_id=owner,
                dispatched_at=cycle([None, stamps(i)["created_at"]], i),
                received_at=cycle([None, None, stamps(i)["updated_at"]], i),
                received_display_name=cycle([None, "Sam", "anna"], i),
                lines=[
                    TransferLine(
                        sku_id=skus[j].id, qty_dispatched=Decimal("1.5") + j, unit_cost_zar=9
                    )
                    for j in range(i % 4)
                ],
                **stamps(i),
            )
            for i in n
        ]
        + [
            Pick(
                number=f"PCK-IDX-{i:02}",
                source_type=cycle(list(PickSourceType), i),
                kit_sku_id=skus[8 + i % 2].id if i % 3 == 0 else None,
                kit_qty=1 + i % 2 if i % 3 == 0 else None,
                status=cycle(list(PickStatus), i),
                customer_id=cycle([None, customers[i % 9].id], i),
                staging_location_id=cycle([None, locations[0].id, locations[1].id], i),
                lines=[
                    PickLine(
                        sku_id=skus[(i + 5 * j) % N].id,
                        qty_needed=2,
                        allocations=[PickAllocation(location_id=locations[j].id, qty=1)],
                    )
                    for j in range(i % 4)
                ],
                **stamps(i),
            )
            for i in n
        ]
        + [
            Delivery(
                delivery_number=f"DEL-IDX-{i:02}",
                source_type=source,
                **{
                    "invoice_id": invoices[i].id if source == DeliverySourceType.INVOICE else None,
                    "layby_id": laybys[i].id if source == DeliverySourceType.LAYBY else None,
                    "sales_order_id": orders[i].id
                    if source == DeliverySourceType.SALES_ORDER
                    else None,
                },
                location_id=locations[i % 4].id,
                status=cycle(list(DeliveryStatus), i),
                delivery_date=cycle([None, TODAY, TODAY - datetime.timedelta(days=2)], i),
                carrier=cycle([None, "Courier", "courier two"], i),
                tracking_number=cycle([None, f"TRK{i}"], i),
                carton_count=cycle([None, 0, 3], i),
                created_by_user_id=owner,
                **stamps(i),
            )
            for i, source in zip(n, itertools.cycle(DeliverySourceType))
        ]
        + [
            PurchaseOrder(
                po_number=f"PO-IDX-{i:02}",
                supplier_id=suppliers[i % 5].id,
                status=cycle([*PurchaseOrderStatus][::-1][: 5 if i % 2 else 3], i),
                supplier_ref=cycle([None, f"PI {i}"], i),
                ordered_at=aware(i, missing=4),
                on_water_at=aware(i + 1, missing=5),
                landed_at=aware(i + 2, missing=3),
                received_at=aware(i + 3, missing=2),
                received_location_id=cycle([None, locations[0].id, locations[1].id], i),
                is_archive=i % 12 == 11,
                # A third line still needs its SKU.
                lines=[PoLine(sku_id=None if j == 2 else skus[j].id, qty=2) for j in range(i % 4)],
                **stamps(i),
            )
            for i in n
        ]
    )


# Read-only document lists whose GET endpoint pages through every record.
DOCUMENTS = {
    "sales-orders": SalesOrdersService,
    "laybys": LaybysService,
    "returns": StockReturnsService,
    "credit-notes": CreditNoteService,
    "journals": JournalService,
}


async def _every(service, *viewer: uuid.UUID) -> list:
    """Every page of a list endpoint's service, not just the first hundred."""
    rows: list = []
    while True:
        page = await service.list(PageParams(limit=100, offset=len(rows)), *viewer)
        rows += page.items
        if len(rows) >= page.total:
            return rows


class Reference:
    """Every record's full response, filtered in Python as the workspace used to."""

    def __init__(self, resource: str, rows: list, stocked: list) -> None:
        self.resource, self.definition = resource, DEFINITIONS[resource]
        self.items = {row.id: row for row in stocked or rows}
        self.dumps = {row.id: row.model_dump() for row in self.items.values()}
        self.revisions = {str(row.id): revision(row) for row in rows}
        self.derived = None
        if resource == "skus":
            mains = {row.id: row.main_material for row in rows}
            self.derived = {
                "main_material": {key: main and main.name for key, main in mains.items()},
                "material_family": {key: main and main.family for key, main in mains.items()},
                "material": {
                    row.id: [
                        m.name for m in filter(None, [row.main_material, *row.other_materials])
                    ]
                    for row in rows
                },
                "stocked_at": {
                    row.id: [place.location_name for place in row.stock_locations]
                    for row in stocked
                },
            }

    @classmethod
    async def load(cls, db: AsyncSession, resource: str, actor: uuid.UUID) -> Reference:
        everything, stocked = PageParams(limit=100), []
        if resource == "skus":
            rows = await SkuService(db).list(user_id=actor, lifecycle="all")
            stocked = await RecordWorkspaceService(db)._add_catalogue_stock(rows, None, {})
        elif resource in {"customers", "suppliers"}:
            service = (CustomersCrmService if resource == "customers" else SupplierService)(db)
            rows = await service.list() + await service.list(archived=True)
        elif resource in {"price-lists", "proformas"}:
            service = (PriceListService if resource == "price-lists" else ProformaService)(db)
            rows = await service.list(archived=None)
        elif resource == "repeating-invoices":
            rows = await RepeatingInvoiceService(db).list()
        elif resource == "invoices":
            # GET /invoices leaves Cin7 imports out; the workspace lists them.
            service, names = InvoiceService(db), await InvoiceService(db)._staff_names()
            invoices = [
                await service.crud.get_by_id(id_) for id_ in await db.scalars(select(TaxInvoice.id))
            ]
            rows = [service._to_list_item(invoice, names) for invoice in invoices]
        elif resource in {"quotes", "payments", "bills", *DOCUMENTS}:
            service = {
                "quotes": QuotesService,
                "payments": PaymentService,
                "bills": BillService,
                **DOCUMENTS,
            }
            rows = await _every(service[resource](db), *([actor] if resource == "journals" else []))
        elif resource == "transfers":
            listed = await TransferService(db).list(actor)
            rows = [WorkspaceTransferRow(**row.model_dump()) for row in listed]
        elif resource == "picks":
            rows = [WorkspacePickRow(**row.model_dump()) for row in await PickService(db).list()]
        elif resource == "deliveries":
            listed = (await DeliveriesService(db).list(everything)).items
            rows = [WorkspaceDeliveryRow(**row.model_dump()) for row in listed]
        else:
            listed = await _every(PurchaseOrderService(db))
            rows = [
                WorkspaceInboundOrderRow(**row.model_dump())
                for row in listed
                if resource == "purchase-orders"
                or (row.status in {"on_water", "landed", "received"} and not row.is_archive)
            ]
        return cls(resource, rows, stocked)

    def value(self, row, field: str):
        if self.derived and field in self.derived:
            return self.derived[field][row.id]
        return getattr(row, field)

    def answer(self, body: WorkspaceQuery) -> tuple[list, dict[str, int]]:
        rows, field = list(self.items.values()), self.definition.archive_field
        past = [row for row in rows if archived(row, field)]
        active = [row for row in rows if not archived(row, field)]
        chosen = {"all": rows, "archived": past, "active": active}[body.lifecycle]
        matching = filter_rows(chosen, body, self.definition.fields, self.derived)
        return matching, {"active": len(active), "archived": len(past)}


OPERATORS = {
    "text": ("eq", "ne", "contains"),
    "text_any": ("eq", "ne", "contains"),
    "number": ("eq", "ne", "gt", "gte", "lt", "lte"),
    "date": ("eq", "ne", "gt", "gte", "lt", "lte"),
    "boolean": ("eq", "ne"),
}


def cases(reference: Reference) -> Iterator[dict]:
    """Every field sorted both ways, searched for, and under every operator it allows."""
    yield {}
    yield {"lifecycle": "archived"}
    yield {"lifecycle": "all", "limit": 7, "offset": 7}
    yield {"lifecycle": "all", "offset": 500}
    fields, samples = reference.definition.fields, {}
    for field, kind in fields.items():
        values = [reference.value(row, field) for row in reference.items.values()]
        if kind == "text_any":
            values = [name for names in values for name in names]
        present = sorted({value for value in values if value is not None}, key=str)
        assert len(present) > 1, f"the {reference.resource} dataset does not vary {field}"
        sample = present[len(present) // 2]
        if kind == "text":
            # An enum is searched as Python writes it, so search for that.
            yield {"lifecycle": "all", "q": f" {str(sample)[:-1].upper()} "}
            yield {"q": str(sample)}
        samples[field] = str(getattr(sample, "value", sample))
        if kind == "date":
            samples[field] = samples[field][:10]
        elif kind == "boolean":
            samples[field] = sample
        for direction in ("asc", "desc"):
            sort = {"field": field, "direction": direction}
            yield {"lifecycle": "all", "limit": 15, "offset": 5, "sort": sort}
        for operator in (*OPERATORS[kind], "empty", "not_empty"):
            value = None if "empty" in operator else samples[field]
            condition = {"field": field, "operator": operator, "value": value}
            yield {"lifecycle": "all", "filters": [condition]}
    # Each field with its neighbour, sorted by a third, under both kinds of match.
    names = list(fields)
    for index, field in enumerate(names):
        pair = [
            {"field": name, "operator": "eq", "value": samples[name]}
            for name in (field, names[index - 1])
        ]
        sort = {"field": names[index - 2], "direction": "desc"}
        for match in ("all", "any"):
            yield {"lifecycle": "all", "match": match, "filters": pair, "sort": sort}


@pytest.mark.parametrize(
    "resource",
    [r for r in DEFINITIONS if r not in {"accounts", "locations", "roles", "users", *REPORTS}],
)
async def test_light_index_matches_filtering_every_full_response(
    async_db: AsyncSession, resource: str
) -> None:
    await seed(async_db)
    actor = await async_db.scalar(select(User.id).where(User.email == OWNER_EMAIL))
    reference = await Reference.load(async_db, resource, actor)
    fields = reference.definition.fields
    for row in await light_rows(async_db, resource, fields):
        for field, kind in fields.items():
            if field in STOCK_FIGURES:
                continue
            light, full = getattr(row, field), reference.value(reference.items[row.id], field)
            assert light == full, field
            # The search box reads text as Python writes it, so an enum must stay an enum.
            assert kind != "text" or str(light) == str(full), field
    service = RecordWorkspaceService(async_db)
    for case in cases(reference):
        body = WorkspaceQuery(**case)
        result = await service.query(resource, body, actor)
        matching, counts = reference.answer(body)
        page = matching[body.offset : body.offset + body.limit]
        ids = [row.id for row in matching]
        assert [item.id for item in result.items] == [row.id for row in page], case
        assert (result.total, result.counts.model_dump()) == (len(ids), counts), case
        assert result.revisions == {
            str(row.id): reference.revisions[str(row.id)] for row in page
        }, case
        assert result.selection_count == len(ids), case
        if not reference.definition.actions:
            # Nothing to act on: no selection is built, signed or loaded.
            assert (result.selection_token, result.selection_ids) == (None, []), case
            assert not result.bulk_available, case
        else:
            assert result.selection_ids == ids, case
            claims = read_token(result.selection_token, "selection", resource, actor)
            assert claims["ids"] == [str(id_) for id_ in ids], case
            revisions = {key: reference.revisions[key] for key in claims["ids"]}
            assert claims["revisions"] == revisions, case
        for item in result.items:
            dump = item.model_dump()
            if resource == "price-lists":
                assert dump.pop("item_count") == len(dump["items"]), case
            assert dump == reference.dumps[item.id], case


async def test_costs_stay_hidden_from_a_role_without_cost_access(owner_client, async_db) -> None:
    await seed(async_db)
    member = await create_test_staff(owner_client, email="index-wh@example.com", role="warehouse")
    actor = uuid.UUID(member["id"])
    for resource in ("skus", "transfers"):
        reference = await Reference.load(async_db, resource, actor)
        body = WorkspaceQuery(lifecycle="all", limit=100)
        result = await RecordWorkspaceService(async_db).query(resource, body, actor)
        assert {item.id: item.model_dump() for item in result.items} == reference.dumps
        assert result.revisions == reference.revisions
    assert all(line.unit_cost_zar is None for item in result.items for line in item.lines)


async def test_only_the_page_and_the_reviewed_records_are_loaded_in_full(
    owner_client, async_db, monkeypatch
) -> None:
    async_db.add_all([Customer(name=f"Index page {i:03}") for i in range(501)])
    await async_db.flush()
    loaded: list[int] = []
    original = CustomersCrmService.list_by_ids

    async def counted(self, ids):
        loaded.append(len(ids))
        return await original(self, ids)

    monkeypatch.setattr(CustomersCrmService, "list_by_ids", counted)
    found = await query(owner_client, q="Index page", limit=10)
    assert (found["total"], loaded) == (501, [10])
    ids = [row["id"] for row in found["items"][:3]]
    response = await owner_client.post(
        "/api/v1/record-workspaces/customers/preflight",
        json={"ids": ids, "action": "archive", "revisions": found["revisions"]},
    )
    assert response.json()["eligible_count"] == 3 and loaded == [10, 3]


async def test_a_read_only_workspace_loads_only_the_page(owner_client, async_db, monkeypatch):
    """Sales orders take no workspace actions, so a query under the 500-row selection limit
    still loads just its page in full and signs no selection."""
    await seed(async_db)
    loaded: list[int] = []
    original = SalesOrdersService.list_by_ids

    async def counted(self, ids):
        loaded.append(len(ids))
        return await original(self, ids)

    monkeypatch.setattr(SalesOrdersService, "list_by_ids", counted)
    found = await query(owner_client, "sales-orders", lifecycle="all", limit=2)
    assert 2 < found["total"] <= 500 and loaded == [2]
    assert (found["selection_token"], found["selection_ids"]) == (None, [])
    assert (found["selection_count"], found["bulk_available"]) == (found["total"], False)


async def test_price_list_rows_count_prices_and_notice_price_changes(
    owner_client, async_db, monkeypatch
) -> None:
    from app.crud.price_list import PriceListCRUD

    original_digests = PriceListCRUD.workspace_price_digests

    async def fixed_size_digests(self, headers):
        rows = await original_digests(self, headers)
        for row in rows:
            assert set(row._mapping) == {"id", "item_count", "revision"}
            assert len(row.revision) == 64
        return rows

    monkeypatch.setattr(PriceListCRUD, "workspace_price_digests", fixed_size_digests)
    skus = [
        Sku(our_ref=ref, our_barcode=ref, name=ref, design=ref, fabric=ref)
        for ref in ("INDEX-PRICE-A", "INDEX-PRICE-B")
    ]
    async_db.add_all(skus)
    await async_db.flush()
    created = await owner_client.post("/api/v1/price-lists", json={"name": "Index prices"})
    path = f"/api/v1/price-lists/{created.json()['id']}/items"

    async def put(sku: Sku, price: str) -> None:
        body = {"sku_id": str(sku.id), "unit_ex_vat": price}
        response = await owner_client.put(path, json=body)
        assert response.status_code == 200, response.text

    seen = []

    async def look() -> dict:
        page = await query(owner_client, "price-lists", q="Index prices", include_items=False)
        row = page["items"][0]
        assert row["items"] == []
        seen.append(page["revisions"][row["id"]])
        return row

    assert (await look())["item_count"] == 0
    await put(skus[0], "10.00")
    assert (await look())["item_count"] == 1
    await put(skus[0], "11.00")
    assert (await look())["item_count"] == 1
    await put(skus[1], "5.00")
    assert (await look())["item_count"] == 2
    response = await owner_client.delete(f"{path}/{skus[0].id}")
    assert response.status_code == 200, response.text
    assert (await look())["item_count"] == 1
    assert len(set(seen)) == len(seen)
    # References participate in the legacy revision even when no price timestamp changes.
    skus[1].our_ref = 'A "quoted" 🛋\\é\x7f'
    await async_db.flush()
    summary = await look()
    assert seen[-1] != seen[-2]
    async_db.expire_all()
    restored = await PriceListService(async_db).get(uuid.UUID(summary["id"]))
    assert seen[-1] == revision(restored)
    # A weighted cost crossing the half-cent boundary changes the revision as well.
    location = await async_db.scalar(select(Location.id).limit(1))
    stock = LocationStock(
        sku_id=restored.items[0].sku_id,
        location_id=location,
        on_hand=Decimal("2.5"),
        unit_cost_zar=Decimal("5.005"),
    )
    async_db.add(stock)
    await async_db.flush()
    await look()
    assert seen[-1] != seen[-2]
    restored = await PriceListService(async_db).get(restored.id)
    assert restored.items[0].below_average_cost
    assert seen[-1] == revision(restored)
    response = await owner_client.post(
        "/api/v1/record-workspaces/price-lists/preflight",
        json={"action": "archive", "ids": [summary["id"]], "revisions": {summary["id"]: seen[-2]}},
    )
    assert response.json()["blocked_count"] == 1
    # A frontend that reads the prices from the row still gets them by default. (Requests share
    # one session here, which would answer with the list as it was before the removal.)
    async_db.expire_all()
    full = (await query(owner_client, "price-lists", q="Index prices"))["items"][0]
    assert [(item["our_ref"], item["unit_ex_vat"]) for item in full["items"]] == [
        ('A "quoted" 🛋\\é\x7f', "5.00")
    ]


async def test_another_business_is_not_indexed_or_loaded(async_db) -> None:
    """The index names its tenant itself; this database has no row-level security to lean on."""
    other = Team(name="Index other organisation", slug="index-other-org")
    async_db.add(other)
    await async_db.flush()
    foreign = [
        PriceList(team_id=other.id, name="Index foreign list"),
        Supplier(team_id=other.id, name="Index foreign supplier"),
    ]
    async_db.add_all(foreign)
    await async_db.flush()
    actor = await async_db.scalar(select(User.id).where(User.email == OWNER_EMAIL))
    service = RecordWorkspaceService(async_db)
    for resource, record in zip(("price-lists", "suppliers"), foreign):
        found = await service.query(resource, WorkspaceQuery(q="Index foreign"), actor)
        assert found.total == 0
        assert await service.load(resource, [record.id], actor) == {}


@pytest.mark.parametrize("resource", ["accounts", "locations", "roles", "users"])
async def test_administrative_workspace_matches_directory_response(
    async_db, owner_client, resource
):
    from app.schemas.location import LocationResponse
    from app.services.accounts import AccountService
    from app.services.locations import LocationService
    from app.services.roles import RoleService
    from app.services.users import UserService

    actor = await async_db.scalar(select(User.id).where(User.email == OWNER_EMAIL))
    services = {
        "accounts": AccountService,
        "locations": LocationService,
        "roles": RoleService,
        "users": UserService,
    }
    if resource == "users":
        from app.models.membership import Membership
        from f0rge_db.organisation import tenant_id_ctx

        await create_test_staff(owner_client, email="member@index.example.com", role="buyer")
        other = Team(name="Remote home", slug="index-home")
        async_db.add(other)
        await async_db.flush()
        visitor = User(
            team_id=other.id,
            email="guest@INDEX.EXAMPLE.COM",
            display_name="Guest",
            password_hash="fixture",
            role="owner",
        )
        async_db.add(visitor)
        await async_db.flush()
        async_db.add(
            Membership(
                user_id=visitor.id,
                team_id=tenant_id_ctx.get(),
                role="buyer",
                is_legacy_home=False,
                is_disabled=True,
            )
        )
        await async_db.flush()
    expected = await services[resource](async_db).list()
    if resource == "locations":
        expected = [LocationResponse.model_validate(row) for row in expected]
    reference = Reference(resource, expected, [])
    service = RecordWorkspaceService(async_db)
    for field in reference.definition.fields:
        query = WorkspaceQuery(lifecycle="all", limit=2, sort={"field": field, "direction": "desc"})
        result = await service.query(resource, query, actor)
        matching, counts = reference.answer(query)
        assert result.items == matching[:2]
        assert result.counts.model_dump() == counts
        assert result.selection_ids == [row.id for row in matching]
        assert (
            read_token(result.selection_token, "selection", resource, actor)["revisions"]
            == reference.revisions
        )
        for row in await light_rows(async_db, resource, [field]):
            assert getattr(row, field) == getattr(reference.items[row.id], field)


async def test_display_projections_keep_existing_revision_hashes(async_db):
    from app.schemas.sku import SkuResponse
    from app.services.record_workspace_filters import _canonical, payload_hash

    # These siblings ship together, and older clients can already hold a signed selection.
    class SkuWithPhotoVersion(SkuResponse):
        photo_version: str

    class DeliveryWithLineCount(WorkspaceDeliveryRow):
        line_count: int

    await seed(async_db)
    actor = await async_db.scalar(select(User.id).where(User.email == OWNER_EMAIL))
    sku = (await SkuService(async_db).list(user_id=actor))[0]
    delivery = (await DeliveriesService(async_db).list(PageParams())).items[0]
    for model, record, field, value in (
        (SkuWithPhotoVersion, sku, "photo_version", "derived-version"),
        (DeliveryWithLineCount, delivery, "line_count", 3),
    ):
        projected = model.model_validate({**record.model_dump(), field: value})
        original = projected.model_dump(exclude={field})
        assert revision(projected) == payload_hash(_canonical(original))
        edited = projected.model_copy(
            update={"updated_at": projected.updated_at + datetime.timedelta(seconds=1)}
        )
        assert revision(edited) != revision(projected)
