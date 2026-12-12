"""Read-only record workspaces for the document lists, history, audit and bin pages.

Each workspace must list exactly what its GET endpoint pages through for the same viewer: same
rows, same fields, the same cost masking and the same audit visibility.
"""

from __future__ import annotations

import datetime
import uuid
from decimal import Decimal

import pytest
from httpx import AsyncClient
from sqlalchemy import select
from sqlalchemy.ext.asyncio import AsyncSession

from app.models.account import Account, AccountType
from app.models.archive_credit_note import ArchiveCreditNote, ArchiveCreditNoteLine
from app.models.bill import Bill, BillLine
from app.models.books_event import BooksDocumentType, BooksEvent, BooksEventAction
from app.models.credit_note import CreditNote
from app.models.customer import Customer
from app.models.journal import JournalDocumentType, JournalEntry, JournalLine
from app.models.layby import Layby, LaybyStatus
from app.models.location import Location, LocationType
from app.models.location_bin import BinStock, LocationBin
from app.models.mcp_token import McpActionActivity, McpToken, McpTokenActivity
from app.models.purchase_order import PurchaseOrder
from app.models.sales_order import SalesOrder, SalesOrderStatus
from app.models.sku import Sku
from app.models.sku_supplier_price import SkuSupplierPrice
from app.models.stock_return import (
    StockReturn,
    StockReturnDisposition,
    StockReturnReason,
    StockReturnStatus,
)
from app.models.supplier import Supplier
from app.models.tax_invoice import InvoiceLine, TaxInvoice
from app.models.team import Team
from app.models.unit_cost_audit import UnitCostAudit, UnitCostAuditSource
from app.models.user import User
from app.services.chart_of_accounts import CODE_AP, CODE_BANK, CODE_COGS, CODE_INVENTORY
from app.services.journals import moves_stock_at_cost
from app.services.record_workspace import REPORTS
from app.services.record_workspace_filters import searched_fields
from app.services.record_workspace_index import light_rows
from app.services.record_workspace_registry import DEFINITIONS
from app.services.record_workspace_tokens import issue_token
from tests.conftest import OWNER_EMAIL, authenticate_as, create_test_staff
from tests.test_purchase_orders import _relogin_owner
from tests.test_record_workspace import PREFIX, query
from tests.test_record_workspace_index import seed

ENDPOINTS = {
    "sales-orders": "/api/v1/orders",
    "laybys": "/api/v1/laybys",
    "returns": "/api/v1/returns",
    "credit-notes": "/api/v1/credit-notes",
    "purchase-orders": "/api/v1/purchase-orders",
    "journals": "/api/v1/journals",
    "audit-events": "/api/v1/audit/events",
    "stock-by-bin": "/api/v1/stock/by-bin",
    "sales-history": "/api/v1/history/sales",
    "purchase-history": "/api/v1/history/purchases",
    "supplier-prices": "/api/v1/supplier-prices",
}
# Columns a workspace row adds to its endpoint's own response.
DERIVED = {"purchase-orders": {"is_received"}}
# Owner: every permission. Buyer: costs, not other people's MCP activity. Warehouse: neither.
ROLES = {"owner": None, "buyer": "reports-buyer@example.com", "warehouse": "reports-wh@example.com"}
# Each report page's default sort (the frontend's ``defaultSort``). Rows that tie on it keep the
# endpoint's own SQL order, so the two list in the same order. Sales history orders lines only by
# document, so only the documents' order is compared there.
DEFAULT_SORTS = {
    "audit-events": {"field": "at", "direction": "desc"},
    "stock-by-bin": {"field": "location_name", "direction": "asc"},
    "sales-history": {"field": "issue_date", "direction": "desc"},
    "purchase-history": {"field": "issue_date", "direction": "desc"},
    "supplier-prices": {"field": "supplier_name", "direction": "asc"},
}
ORDER_KEYS = {"sales-history": ("issue_date", "document_number")}
COST_FIELDS = {
    "purchase-history": ("unit_amount", "amount_foreign", "bill_amount_zar"),
    "supplier-prices": ("latest_price", "fixed_price"),
}


def cycle(values: list, index: int):
    return values[index % len(values)]


async def seed_reports(db: AsyncSession, n: int, members: list[uuid.UUID]) -> None:
    """``n`` rows for each report: imported sales and purchase lines, bin stock, supplier prices,
    books events, unit cost changes and MCP activity by the owner and each member."""
    owner = await db.scalar(select(User.id).where(User.email == OWNER_EMAIL))

    async def add(records: list) -> list:
        db.add_all(records)
        await db.flush()
        return records

    suppliers = await add(
        [Supplier(name=f"Report supplier {i}", default_currency=c) for i, c in enumerate("ZU")]
    )
    customers = await add([Customer(name=f"Report customer {i}") for i in range(3)])
    skus = await add(
        [
            Sku(
                our_ref=f"RPT-{i:05}",
                our_barcode=f"700{i:05}",
                name=f"Report sku {i}",
                design=f"Report design {i}",
                fabric="f",
                is_archived=i % 7 == 0,
            )
            for i in range(max(4, n // 10))
        ]
    )
    locations = await add(
        [Location(name=f"Report store {i}", type=LocationType.WAREHOUSE) for i in range(2)]
    )
    bins = await add(
        [
            LocationBin(
                location_id=locations[i % 2].id, code=f"R{i}", row_code="R", bay=i + 1, level=1
            )
            for i in range(4)
        ]
    )
    await add(
        [
            BinStock(
                sku_id=skus[i % len(skus)].id,
                bin_id=bins[i // len(skus) % 4].id,
                on_hand=cycle([Decimal("2.5"), 3, 0], i),
            )
            for i in range(min(n, 4 * len(skus)))
        ]
        + [
            SkuSupplierPrice(
                sku_id=skus[i % len(skus)].id,
                supplier_id=suppliers[i // len(skus) % 2].id,
                supplier_sku=cycle([None, f"S{i}"], i),
                latest_price=cycle([None, Decimal("12.5000")], i),
                fixed_price=cycle([Decimal("9.0000"), None, Decimal("1.2500")], i),
            )
            for i in range(min(n, 2 * len(skus)))
        ]
    )
    today = datetime.date.today()
    invoices = await add(
        [
            TaxInvoice(
                invoice_number=f"RPT-INV-{i:05}",
                customer_id=customers[i % 3].id,
                issue_date=today - datetime.timedelta(days=i % 30),
                subtotal_ex_vat=10,
                vat_amount=Decimal("1.5"),
                total_inc_vat=Decimal("11.5"),
                vat_rate=Decimal("0.15"),
                is_archive=True,
            )
            for i in range(max(1, n // 4))
        ]
    )
    credit_notes = await add(
        [
            ArchiveCreditNote(
                document_number=f"RPT-ACN-{i:05}",
                customer_id=cycle([None, *(c.id for c in customers)], i),
                issue_date=today - datetime.timedelta(days=i % 9),
                subtotal_ex_vat=5,
                vat_amount=Decimal("0.75"),
                total_inc_vat=Decimal("5.75"),
            )
            for i in range(max(1, n // 8))
        ]
    )
    bills = await add(
        [
            Bill(
                bill_number=f"RPT-BILL-{i:05}",
                supplier_id=suppliers[i % 2].id,
                supplier_ref=cycle(["", f"PI-{i}"], i),
                issue_date=today - datetime.timedelta(days=i % 20),
                currency=cycle(["ZAR", "USD"], i),
                fx_to_zar=1,
                fx_rate_known=i % 3 != 0,
                amount_foreign=100,
                amount_zar=100,
                is_archive=True,
                cin7_source_payload=cycle([None, {"format": "cin7-prepared-v1"}], i // 2),
            )
            for i in range(max(1, n // 4))
        ]
    )
    await add(
        [
            InvoiceLine(
                invoice_id=invoices[i % len(invoices)].id,
                sku_id=cycle([None, skus[i % len(skus)].id], i),
                description=f"Report sold {i}",
                qty=1 + i % 3,
                unit_ex_vat=10,
                ex_vat=10,
                vat_amount=Decimal("1.5"),
                inc_vat=Decimal("11.5"),
            )
            for i in range(n)
        ]
        + [
            ArchiveCreditNoteLine(
                credit_note_id=credit_notes[i % len(credit_notes)].id,
                sku_id=skus[i % len(skus)].id,
                description=f"Report credited {i}",
                qty=Decimal("0.5"),
                ex_vat=5,
                vat_amount=Decimal("0.75"),
                inc_vat=Decimal("5.75"),
            )
            for i in range(max(1, n // 4))
        ]
        + [
            BillLine(
                bill_id=bills[i % len(bills)].id,
                description=f"Report bought {i}",
                qty=Decimal("2.5"),
                unit_amount=Decimal("40.10"),
                amount_foreign=Decimal("100.25"),
                sort_order=i,
            )
            for i in range(n)
        ]
        + [
            BooksEvent(
                document_type=cycle(list(BooksDocumentType), i),
                document_id=uuid.uuid4(),
                action=cycle(list(BooksEventAction), i),
                actor_user_id=cycle([None, owner], i),
                created_at=datetime.datetime(2026, 11, 1) + datetime.timedelta(minutes=i),
            )
            for i in range(n)
        ]
        + [
            UnitCostAudit(
                sku_id=skus[i % len(skus)].id,
                new_cost_zar=Decimal("55.5"),
                changed_by_user_id=owner,
                source=cycle(list(UnitCostAuditSource), i),
            )
            for i in range(max(1, n // 4))
        ]
    )
    await add(stock_journals(*await db.scalars(select(Account).order_by(Account.code))))
    for user_id in [owner, *members]:
        token = (
            await add(
                [
                    McpToken(
                        user_id=user_id,
                        name=f"Report token {str(user_id)[:4]}",
                        suffix="abcd",
                        expires_at=datetime.datetime(2027, 1, 1, tzinfo=datetime.timezone.utc),
                    )
                ]
            )
        )[0]
        activity = {
            "user_id": user_id,
            "token_id": token.id,
            "token_name": token.name,
            "source": "mcp",
            "result": "success",
        }
        await add(
            [
                McpTokenActivity(
                    **activity,
                    action="used",
                    occurred_at=datetime.datetime(2026, 11, 2, tzinfo=datetime.timezone.utc)
                    + datetime.timedelta(minutes=i),
                )
                for i in range(max(1, n // 8))
            ]
            + [
                McpActionActivity(
                    **activity | {"source": cycle(["mcp", "firstout"], i)},
                    action="read",
                    action_name="transfers_list",
                    occurred_at=datetime.datetime(2026, 11, 3, tzinfo=datetime.timezone.utc)
                    + datetime.timedelta(minutes=i),
                )
                for i in range(max(1, n // 8))
            ]
        )


# Journals follow cost visibility: these memos mark the two journals that touch Inventory.
COST_JOURNAL, BILL_JOURNAL = "Report cost of sales", "Report supplier bill"


def stock_journals(*accounts: Account) -> list[JournalEntry]:
    """A cost-of-sales journal, which needs stock.cost.view, and a supplier bill's journal,
    which does not, both posted today."""
    ids = {account.code: account.id for account in accounts}

    def journal(kind: JournalDocumentType, memo: str, debit: str, credit: str) -> JournalEntry:
        return JournalEntry(
            document_type=kind,
            document_id=uuid.uuid4(),
            memo=memo,
            entry_date=datetime.date.today(),
            lines=[
                JournalLine(account_id=ids[debit], debit_zar=Decimal("41.30"), credit_zar=0),
                JournalLine(account_id=ids[credit], debit_zar=0, credit_zar=Decimal("41.30")),
            ],
        )

    return [
        journal(JournalDocumentType.INVOICE, COST_JOURNAL, CODE_COGS, CODE_INVENTORY),
        journal(JournalDocumentType.BILL, BILL_JOURNAL, CODE_INVENTORY, CODE_AP),
    ]


async def _endpoint_rows(client: AsyncClient, resource: str) -> dict[str, dict]:
    rows: dict[str, dict] = {}
    while True:
        response = await client.get(ENDPOINTS[resource], params={"limit": 100, "offset": len(rows)})
        assert response.status_code == 200, response.text
        page = response.json()
        rows |= {row["id"]: row for row in page["items"]}
        if not page["items"]:
            assert len(rows) == page["total"], resource
            return rows


async def _workspace_rows(
    client: AsyncClient, resource: str, sort: dict | None = None
) -> dict[str, dict]:
    rows: dict[str, dict] = {}
    while True:
        page = await query(
            client, resource, lifecycle="all", limit=100, offset=len(rows), sort=sort
        )
        # Read-only: nothing to select, so no selection is built or signed.
        assert (page["selection_token"], page["selection_ids"]) == (None, []), resource
        assert page["bulk_available"] is False, resource
        rows |= {row["id"]: row for row in page["items"]}
        if not page["items"]:
            assert len(rows) == page["total"] == page["counts"]["active"], resource
            return rows


async def _sign_in(client: AsyncClient, role: str) -> None:
    if ROLES[role] is None:
        await _relogin_owner(client)
    else:
        client.headers.pop("Authorization", None)
        assert (await authenticate_as(client, ROLES[role])).status_code == 200


@pytest.fixture
async def reports(owner_client: AsyncClient, async_db: AsyncSession) -> dict[str, uuid.UUID]:
    members = {
        role: uuid.UUID((await create_test_staff(owner_client, email=email, role=role))["id"])
        for role, email in ROLES.items()
        if email
    }
    await seed(async_db)
    await seed_reports(async_db, 48, list(members.values()))
    return members


async def test_each_read_only_workspace_lists_its_endpoint_rows_per_viewer(
    owner_client: AsyncClient, reports: dict[str, uuid.UUID]
) -> None:
    seen: dict[tuple[str, str], dict[str, dict]] = {}
    for role in ROLES:
        await _sign_in(owner_client, role)
        for resource in ENDPOINTS:
            listed = await _endpoint_rows(owner_client, resource)
            workspace = await _workspace_rows(owner_client, resource, DEFAULT_SORTS.get(resource))
            assert listed, (role, resource)
            if resource in DEFAULT_SORTS:
                keys = ORDER_KEYS.get(resource)

                def order(rows: dict[str, dict]) -> list:
                    if keys is None:
                        return list(rows)
                    return [tuple(row[key] for key in keys) for row in rows.values()]

                assert order(workspace) == order(listed), (role, resource)
            for row in workspace.values():
                assert DERIVED.get(resource, set()) <= set(row), (role, resource)
            assert {
                key: {k: v for k, v in row.items() if k not in DERIVED.get(resource, set())}
                for key, row in workspace.items()
            } == listed, (role, resource)
            seen[role, resource] = workspace
    # The dataset exercises the per-viewer differences the parity above held.
    for resource, fields in COST_FIELDS.items():
        for role, masked in (("owner", False), ("buyer", False), ("warehouse", True)):
            values = [row[f] for row in seen[role, resource].values() for f in fields]
            assert all(v is None for v in values) == masked, (role, resource)
    memos = {role: {row["memo"] for row in seen[role, "journals"].values()} for role in ROLES}
    assert {COST_JOURNAL, BILL_JOURNAL} <= memos["owner"] == memos["buyer"]
    assert memos["warehouse"] == memos["owner"] - {COST_JOURNAL}
    sources = {
        role: {row["source"] for row in seen[role, "audit-events"].values()} for role in ROLES
    }
    assert sources["owner"] == sources["buyer"] == {"books", "cost", "mcp"}
    assert sources["warehouse"] == {"books", "mcp"}
    mcp = {
        role: sum(row["source"] == "mcp" for row in seen[role, "audit-events"].values())
        for role in ROLES
    }
    # Each of the three users has the same activity; only users.manage sees everyone's.
    assert mcp["owner"] == 3 * mcp["buyer"] == 3 * mcp["warehouse"] > 0
    await _relogin_owner(owner_client)


async def test_masked_costs_and_hidden_events_cannot_be_filtered_for(
    owner_client: AsyncClient, reports: dict[str, uuid.UUID]
) -> None:
    async def total(resource: str, field: str, operator: str, value=None) -> int:
        condition = {"field": field, "operator": operator, "value": value}
        return (await query(owner_client, resource, lifecycle="all", filters=[condition]))["total"]

    probes = [
        ("supplier-prices", "latest_price", "not_empty"),
        ("supplier-prices", "fixed_price", "gt", 0),
        ("purchase-history", "unit_amount", "not_empty"),
        ("purchase-history", "bill_amount_zar", "gte", 0),
        ("audit-events", "source", "eq", "cost"),
    ]
    assert all([await total(*probe) for probe in probes])
    await _sign_in(owner_client, "warehouse")
    assert [await total(*probe) for probe in probes] == [0] * len(probes)
    sort = {"field": "latest_price", "direction": "desc"}
    page = await query(owner_client, "supplier-prices", sort=sort, limit=100)
    assert {row["latest_price"] for row in page["items"]} == {None}
    await _relogin_owner(owner_client)


async def test_journals_follow_cost_visibility_on_every_read(
    owner_client: AsyncClient, reports: dict[str, uuid.UUID]
) -> None:
    """Without stock.cost.view a journal that moves stock at cost is left out of the list, the
    report and its CSV, the workspace and its search, and is not found by id."""
    today = datetime.date.today().isoformat()
    window = {"from": today, "to": today}
    listed = await _endpoint_rows(owner_client, "journals")
    ids = {row["memo"]: row["id"] for row in listed.values()}
    cost, bill = ids[COST_JOURNAL], ids[BILL_JOURNAL]

    async def reads() -> dict[str, object]:
        report = await owner_client.get("/api/v1/reports/journals", params=window)
        csv = await owner_client.get("/api/v1/reports/journals/csv", params=window)
        assert report.status_code == csv.status_code == 200, (report.text, csv.text)
        return {
            "list": cost in await _endpoint_rows(owner_client, "journals"),
            "get": (await owner_client.get(f"/api/v1/journals/{cost}")).status_code,
            "bill": (await owner_client.get(f"/api/v1/journals/{bill}")).status_code,
            "report": COST_JOURNAL in {entry["memo"] for entry in report.json()["entries"]},
            "csv": COST_JOURNAL in csv.text,
            "workspace": cost in await _workspace_rows(owner_client, "journals"),
            "search": (await query(owner_client, "journals", q=COST_JOURNAL))["total"],
        }

    visible = {"list": True, "get": 200, "bill": 200, "report": True, "csv": True}
    visible |= {"workspace": True, "search": 1}
    hidden = {"list": False, "get": 404, "bill": 200, "report": False, "csv": False}
    hidden |= {"workspace": False, "search": 0}
    for role, expected in (("owner", visible), ("buyer", visible), ("warehouse", hidden)):
        await _sign_in(owner_client, role)
        assert await reads() == expected, role
    await _relogin_owner(owner_client)


async def test_another_business_journals_do_not_change_which_journals_are_hidden(
    owner_client: AsyncClient, async_db: AsyncSession, reports: dict[str, uuid.UUID]
) -> None:
    """The test database has no row-level security, so this holds the explicit tenant terms in
    ``moves_stock_at_cost``: only this business's Inventory lines make a journal need cost access."""
    other = Team(name="Journals other organisation", slug="journals-other-org")
    async_db.add(other)
    await async_db.flush()
    team = {"team_id": other.id}
    theirs = Account(**team, code=CODE_INVENTORY, name="Their inventory", type=AccountType.ASSET)
    async_db.add(theirs)
    ours = {
        account.code: account.id
        for account in await async_db.scalars(
            select(Account).where(
                Account.team_id != other.id, Account.code.in_([CODE_COGS, CODE_BANK])
            )
        )
    }
    await async_db.flush()
    today = datetime.date.today()

    def line(account_id: uuid.UUID, debit: bool, **extra) -> JournalLine:
        amount = Decimal("7.00")
        return JournalLine(
            account_id=account_id,
            debit_zar=amount if debit else 0,
            credit_zar=0 if debit else amount,
            **extra,
        )

    plain = JournalEntry(
        document_type=JournalDocumentType.MANUAL,
        document_id=uuid.uuid4(),
        memo="Report plain journal",
        entry_date=today,
        lines=[line(ours[CODE_COGS], True), line(ours[CODE_BANK], False)],
    )
    foreign = JournalEntry(
        **team,
        document_type=JournalDocumentType.MANUAL,
        document_id=uuid.uuid4(),
        memo="Their stock journal",
        entry_date=today,
        lines=[line(theirs.id, True, **team), line(theirs.id, False, **team)],
    )
    async_db.add_all([plain, foreign])
    await async_db.flush()
    # A stray line of theirs on our journal, on their Inventory account: a plain foreign key
    # allows it, and it must not make our journal need cost access.
    async_db.add(line(theirs.id, True, entry_id=plain.id, **team))
    await async_db.flush()

    memos = [plain.memo, foreign.memo]
    flagged = await async_db.scalars(
        select(JournalEntry.memo).where(JournalEntry.memo.in_(memos), moves_stock_at_cost())
    )
    assert list(flagged) == [foreign.memo]
    await _sign_in(owner_client, "warehouse")
    workspace = {row["memo"] for row in (await _workspace_rows(owner_client, "journals")).values()}
    assert plain.memo in workspace and foreign.memo not in workspace
    assert plain.memo in {
        row["memo"] for row in (await _endpoint_rows(owner_client, "journals")).values()
    }
    assert (await owner_client.get(f"/api/v1/journals/{plain.id}")).status_code == 200
    assert (await owner_client.get(f"/api/v1/journals/{foreign.id}")).status_code == 404
    await _relogin_owner(owner_client)


@pytest.mark.parametrize("resource", list(ENDPOINTS))
async def test_read_only_workspaces_take_no_actions_and_need_a_sign_in(
    owner_client: AsyncClient, async_db: AsyncSession, resource: str
) -> None:
    definition = DEFINITIONS[resource]
    assert (definition.actions, definition.read_permission, definition.archive_field) == (
        frozenset(),
        "",
        "",
    )
    unsupported = "This action is not supported for these records"
    record = str(uuid.uuid4())
    response = await owner_client.post(
        f"{PREFIX}/{resource}/preflight", json={"action": "archive", "ids": [record]}
    )
    assert (response.status_code, response.json()["detail"]) == (400, unsupported)
    # Even a validly signed preflight cannot run an action the resource does not have.
    owner = await async_db.scalar(select(User.id).where(User.email == OWNER_EMAIL))
    claims = {"action": "archive", "patch": None, "ids": [record], "revisions": {record: "x"}}
    response = await owner_client.post(
        f"{PREFIX}/{resource}/execute",
        json={
            "preflight_token": issue_token("preflight", resource, owner, claims),
            "request_id": str(uuid.uuid4()),
        },
    )
    assert (response.status_code, response.json()["detail"]) == (400, unsupported)
    owner_client.headers.pop("Authorization", None)
    owner_client.cookies.clear()
    response = await owner_client.post(f"{PREFIX}/{resource}/query", json={})
    assert response.status_code == 401, response.text
    await _relogin_owner(owner_client)


async def test_another_business_rows_stay_out_of_the_reports(
    owner_client: AsyncClient, async_db: AsyncSession
) -> None:
    """The test database has no row-level security, so this holds the explicit tenant filters.

    (GET /journals itself leans on row-level security alone, so only the workspace is checked.)
    """
    owner = await async_db.scalar(select(User.id).where(User.email == OWNER_EMAIL))
    other = Team(name="Reports other organisation", slug="reports-other-org")
    async_db.add(other)
    await async_db.flush()
    team = {"team_id": other.id}
    supplier = Supplier(**team, name="Foreign report supplier")
    sku = Sku(**team, our_ref="FRN-1", our_barcode="FRN-1", name="Foreign", design="d", fabric="f")
    location = Location(**team, name="Foreign store", type=LocationType.WAREHOUSE)
    customer = Customer(**team, name="Foreign customer")
    async_db.add_all([supplier, sku, location, customer])
    await async_db.flush()
    bin_ = LocationBin(**team, location_id=location.id, code="F1", row_code="F", bay=1, level=1)
    invoice = TaxInvoice(
        **team,
        invoice_number="FRN-INV",
        customer_id=customer.id,
        issue_date=datetime.date.today(),
        subtotal_ex_vat=1,
        vat_amount=0,
        total_inc_vat=1,
        vat_rate=0,
        is_archive=True,
    )
    bill = Bill(
        **team,
        bill_number="FRN-BILL",
        supplier_ref="",
        supplier_id=supplier.id,
        issue_date=datetime.date.today(),
        currency="ZAR",
        fx_to_zar=1,
        amount_foreign=1,
        amount_zar=1,
        is_archive=True,
    )
    async_db.add_all([bin_, invoice, bill])
    await async_db.flush()
    foreign = {
        "stock-by-bin": BinStock(**team, sku_id=sku.id, bin_id=bin_.id, on_hand=1),
        "supplier-prices": SkuSupplierPrice(
            **team, sku_id=sku.id, supplier_id=supplier.id, latest_price=1
        ),
        "sales-history": InvoiceLine(
            **team,
            invoice_id=invoice.id,
            description="Foreign sale",
            qty=1,
            unit_ex_vat=1,
            ex_vat=1,
            vat_amount=0,
            inc_vat=1,
        ),
        "purchase-history": BillLine(
            **team,
            bill_id=bill.id,
            description="Foreign purchase",
            qty=1,
            unit_amount=1,
            amount_foreign=1,
        ),
        "audit-events": BooksEvent(
            **team,
            document_type=BooksDocumentType.JOURNAL,
            document_id=uuid.uuid4(),
            action=BooksEventAction.CREATED,
        ),
        "journals": JournalEntry(
            **team, document_type=JournalDocumentType.MANUAL, document_id=uuid.uuid4()
        ),
        **_documents(team, "FRN", customer, location, supplier, invoice, owner),
    }
    # Ours, but pointing at the other business's rows: a plain foreign key allows that, and
    # nothing of theirs may be joined in (their names would be searchable and sortable).
    ours = _documents({}, "OWN", customer, location, supplier, invoice, owner)
    async_db.add_all([*foreign.values(), *ours.values()])
    await async_db.flush()
    for resource, record in foreign.items():
        listed = await _workspace_rows(owner_client, resource)
        assert str(record.id) not in listed, resource
        if resource in REPORTS:  # These endpoints share the report's query.
            assert str(record.id) not in await _endpoint_rows(owner_client, resource), resource
    for resource, record in ours.items():
        fields = DEFINITIONS[resource].fields
        joined = {"customer_name", "location_name", "supplier_name", "invoice_number"} & set(fields)
        (row,) = await light_rows(async_db, resource, joined, ids=[record.id])
        assert {field: getattr(row, field) for field in joined} == dict.fromkeys(joined), resource
        for name in ("Foreign customer", "Foreign store", "Foreign report supplier", "FRN-INV"):
            assert (await query(owner_client, resource, q=name))["total"] == 0, (resource, name)


def _documents(team: dict, prefix: str, customer, location, supplier, invoice, owner) -> dict:
    """A sales order, lay-by, return, credit note and purchase order on those rows."""
    money = {"subtotal_ex_vat": 1, "vat_amount": 0, "total_inc_vat": 1, "vat_rate": 0}
    today = datetime.date.today()
    return {
        "sales-orders": SalesOrder(
            **team,
            **money,
            so_number=f"{prefix}-SO",
            customer_id=customer.id,
            location_id=location.id,
            status=SalesOrderStatus.OPEN,
        ),
        "laybys": Layby(
            **team,
            **money,
            layby_number=f"{prefix}-LAY",
            customer_id=customer.id,
            location_id=location.id,
            due_date=today,
            hold_stock=False,
            status=LaybyStatus.OPEN,
            created_by_user_id=owner,
        ),
        "returns": StockReturn(
            **team,
            return_number=f"{prefix}-RET",
            invoice_id=invoice.id,
            location_id=location.id,
            reason=StockReturnReason.DAMAGED,
            disposition=StockReturnDisposition.RESTOCK,
            status=StockReturnStatus.DRAFT,
            created_by_user_id=owner,
        ),
        "credit-notes": CreditNote(
            **team,
            **money,
            credit_note_number=f"{prefix}-CN",
            invoice_id=invoice.id,
            issue_date=today,
        ),
        "purchase-orders": PurchaseOrder(**team, po_number=f"{prefix}-PO", supplier_id=supplier.id),
    }


async def test_report_rows_that_tie_keep_their_endpoint_order(
    owner_client: AsyncClient, async_db: AsyncSession
) -> None:
    """Two bills on one day with several lines each, and one store's bins: every row ties on the
    page's sort, so the endpoint's SQL order must decide, in both directions. The ids run against
    that order, so a tie broken by id would reverse it."""
    descending = (uuid.UUID(f"{15 - k:x}{k:031x}") for k in range(12))
    supplier = Supplier(name="Tie supplier")
    location = Location(name="Tie store", type=LocationType.WAREHOUSE)
    skus = [
        Sku(our_ref=f"TIE-{i}", our_barcode=f"TIE-{i}", name=f"Tie {i}", design=f"d{i}", fabric="f")
        for i in range(3)
    ]
    async_db.add_all([supplier, location, *skus])
    await async_db.flush()
    bills = [
        Bill(
            bill_number=f"TIE-BILL-{letter}",
            supplier_ref="",
            supplier_id=supplier.id,
            issue_date=datetime.date(2026, 3, 1),
            currency="ZAR",
            fx_to_zar=1,
            amount_foreign=1,
            amount_zar=1,
            is_archive=True,
        )
        for letter in "AB"
    ]
    bins = [
        LocationBin(location_id=location.id, code=f"T{b}", row_code="T", bay=b, level=1)
        for b in (1, 2)
    ]
    async_db.add_all([*bills, *bins])
    await async_db.flush()
    async_db.add_all(
        [
            BillLine(
                id=next(descending),
                bill_id=bill.id,
                description=f"Tie line {line}",
                qty=1,
                unit_amount=1,
                amount_foreign=1,
                sort_order=line,
            )
            for bill in bills
            for line in range(3)
        ]
        + [
            BinStock(id=next(descending), sku_id=sku.id, bin_id=bin_.id, on_hand=1)
            for bin_ in bins
            for sku in skus
        ]
    )
    await async_db.flush()
    for resource, field in (("purchase-history", "issue_date"), ("stock-by-bin", "location_name")):
        listed = list(await _endpoint_rows(owner_client, resource))
        assert len(listed) == 6 and listed != sorted(listed), resource
        for direction in ("desc", "asc"):
            sort = {"field": field, "direction": direction}
            assert list(await _workspace_rows(owner_client, resource, sort)) == listed, sort
        # Without a sort, the endpoint's order is the order.
        assert list(await _workspace_rows(owner_client, resource)) == listed, resource


async def test_search_does_not_read_hidden_ids(
    owner_client: AsyncClient, reports: dict[str, uuid.UUID]
) -> None:
    """A piece of a UUID in an ``id``/``*_id`` column is no match; ids stay filterable."""
    probed = 0
    for resource, definition in DEFINITIONS.items():
        searched = searched_fields(definition.fields, definition.searched_ids)
        hidden = [
            f for f, kind in definition.fields.items() if kind == "text" and f not in searched
        ]
        rows = (await query(owner_client, resource, lifecycle="all", limit=100))["items"]
        for field in hidden:
            value = next((row[field] for row in rows if row.get(field)), None)
            if value is None:
                continue
            probed += 1
            fragment = str(value)[9:23]
            page = await query(owner_client, resource, lifecycle="all", q=fragment, limit=100)
            # Only a shown column may match (an audit link carries its record's id).
            for row in page["items"]:
                assert any(fragment in str(row.get(f)).casefold() for f in searched), (
                    resource,
                    field,
                )
            if resource != "audit-events":
                assert page["total"] == 0, (resource, field)
            condition = {"field": field, "operator": "eq", "value": value}
            filtered = await query(owner_client, resource, lifecycle="all", filters=[condition])
            assert filtered["total"] > 0, (resource, field)
    assert probed >= 20


async def test_audit_search_still_finds_a_record_id(
    owner_client: AsyncClient, reports: dict[str, uuid.UUID]
) -> None:
    """The audit log searches by record ID on purpose, as its list endpoint does."""
    rows = (await query(owner_client, "audit-events", limit=100))["items"]
    record_id = next(row["record_id"] for row in rows if row.get("record_id"))
    page = await query(owner_client, "audit-events", q=record_id, limit=100)
    assert page["total"] > 0
    assert all(
        record_id in (row.get("record_id") or "") + (row.get("href") or "") for row in page["items"]
    )
