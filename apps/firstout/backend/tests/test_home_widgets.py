"""Home widgets: each figure equals the page it summarises, for the right people only."""

from __future__ import annotations

import asyncio
import uuid
from datetime import date, datetime, timedelta, timezone
from decimal import Decimal

import pytest
import sqlalchemy as sa
from httpx import AsyncClient
from sqlalchemy.ext.asyncio import AsyncSession, async_sessionmaker

from app.config import settings
from app.models.home_layout import HomeLayoutRecord
from app.models.inventory import LocationStock, SkuStock
from app.models.layby import Layby, LaybyLine, LaybyStatus
from app.models.location import Location, LocationType
from app.models.purchase_order import PoLine, PurchaseOrder, PurchaseOrderStatus
from app.models.sales_order import SalesOrder, SalesOrderLine, SalesOrderStatus
from app.models.sku import Sku
from app.models.sku_bom_line import SkuBomLine
from app.models.stock_reservation import HOLDER_BASKET, StockReservation
from app.models.storefront_stock_request_report import StorefrontStockRequestReport
from app.models.supplier import Supplier
from app.models.team import Team
from app.models.user import User
from app.services.bills import BillService
from app.services.home_widgets import split_cents
from app.services.invoices import InvoiceService
from app.services.ops_commerce import OpsCommerceService
from app.services.reports import ReportsService
from app.crud.payment import PaymentCRUD
from app.schemas.ops_commerce import StorefrontStockRequest
from app.shop_dates import shop_today
from f0rge_db.organisation import tenant_id_ctx
from app.database import TenantSession
from tests.conftest import authenticate_as, create_test_staff
from tests.test_laybys import _create_customer
from tests.test_purchase_orders import _location_id_by_name

HOME = "/api/v1/home"
WIDGETS = (
    "needs-ordering",
    "running-low",
    "best-sellers",
    "orders-in-progress",
    "arriving",
    "stock-age",
    "owed",
    "bills-to-pay",
    "cash",
)
STOCK_REQUESTS = "/api/v1/ops-commerce/v1/stock-requests"
D = Decimal


async def _get(client: AsyncClient, path: str, **params) -> dict:
    response = await client.get(f"{HOME}/{path}", params=params)
    assert response.status_code == 200, response.text
    return response.json()


async def _sku(db: AsyncSession, ref: str, **fields) -> Sku:
    sku = Sku(
        our_ref=ref,
        our_barcode=ref,
        name=fields.pop("name", ref),
        design=ref,
        fabric="-",
        retail_ex_vat=D(100),
        **fields,
    )
    db.add(sku)
    await db.flush()
    return sku


async def _shelf(db: AsyncSession, sku: Sku, location: str, qty: int, cost: str = "40.00") -> None:
    db.add(
        LocationStock(
            sku_id=sku.id, location_id=uuid.UUID(location), on_hand=qty, unit_cost_zar=D(cost)
        )
    )
    await db.flush()


async def _order(
    db: AsyncSession,
    customer: str,
    number: str,
    lines: list[tuple[Sku, int, int, str]],
    *,
    paid: str,
    status: SalesOrderStatus = SalesOrderStatus.AWAITING_STOCK,
    age_days: int = 0,
) -> SalesOrder:
    """``lines`` are (product, qty, held qty, unit ex VAT)."""
    subtotal = sum((D(unit) * qty for _, qty, _, unit in lines), D(0))
    order = SalesOrder(
        so_number=number,
        customer_id=uuid.UUID(customer),
        status=status,
        subtotal_ex_vat=subtotal,
        vat_amount=subtotal * D("0.15"),
        total_inc_vat=subtotal * D("1.15"),
        vat_rate=D("0.15"),
        amount_paid=D(paid),
        created_at=datetime.utcnow() - timedelta(days=age_days),
    )
    db.add(order)
    await db.flush()
    for sku, qty, held, unit in lines:
        db.add(
            SalesOrderLine(
                sales_order_id=order.id,
                sku_id=sku.id,
                qty=qty,
                held_qty=held,
                unit_ex_vat=D(unit),
                description=sku.name,
            )
        )
    await db.flush()
    return order


async def _layby(
    db: AsyncSession,
    customer: str,
    location: str,
    number: str,
    sku: Sku,
    *,
    paid: str,
    status: LaybyStatus = LaybyStatus.OPEN,
    hold: bool = False,
) -> Layby:
    owner = await db.scalar(sa.select(User.id).where(User.role == "owner"))
    layby = Layby(
        layby_number=number,
        customer_id=uuid.UUID(customer),
        location_id=uuid.UUID(location),
        due_date=date(2027, 1, 31),
        hold_stock=hold,
        status=status,
        subtotal_ex_vat=D(1000),
        vat_amount=D(150),
        total_inc_vat=D(1150),
        vat_rate=D("0.15"),
        amount_paid=D(paid),
        created_by_user_id=owner,
    )
    db.add(layby)
    await db.flush()
    db.add(LaybyLine(layby_id=layby.id, sku_id=sku.id, qty=1, unit_ex_vat=D(1000)))
    await db.flush()
    return layby


async def _invoice(client: AsyncClient, customer: str, issue: date, lines: list[tuple[Sku, int]]):
    response = await client.post(
        "/api/v1/invoices",
        json={
            "customer_id": customer,
            "issue_date": issue.isoformat(),
            "lines": [
                {"description": sku.name, "qty": qty, "sku_id": str(sku.id)} for sku, qty in lines
            ],
        },
    )
    assert response.status_code == 201, response.text
    return response.json()


@pytest.fixture
def ops_headers(monkeypatch: pytest.MonkeyPatch) -> dict[str, str]:
    company = str(tenant_id_ctx.get())
    monkeypatch.setattr(settings, "ops_commerce_company_id", company, raising=False)
    monkeypatch.setattr(settings, "ops_commerce_token", "home-test-token", raising=False)
    monkeypatch.setattr(settings, "ops_commerce_allowed_host", "test", raising=False)
    return {"Authorization": "Bearer home-test-token", "X-Ops-Company-ID": company}


def _request(sku_id: object, waiting: int = 1, days: int = 5) -> dict:
    oldest = datetime.now(timezone.utc) - timedelta(days=days)
    return {"source_sku_id": str(sku_id), "waiting": waiting, "oldest_at": oldest.isoformat()}


def test_split_cents_sums_exactly_and_favours_the_largest_remainders() -> None:
    assert split_cents(D("100.01"), [D(300), D(100)]) == [D("75.01"), D("25.00")]
    assert split_cents(D("10.00"), [D(1), D(1), D(1)]) == [D("3.34"), D("3.33"), D("3.33")]
    assert sum(split_cents(D("999.99"), [D(7), D(3), D("0.5")])) == D("999.99")
    assert split_cents(D("1.00"), [D(0), D(0)]) == [D("0.50"), D("0.50")]
    assert split_cents(D("5.00"), []) == []


async def test_empty_business(owner_client: AsyncClient) -> None:
    assert await _get(owner_client, "needs-ordering") == {"items": [], "shoppers_as_of": None}
    for path in ("running-low", "best-sellers"):
        assert await _get(owner_client, path) == {"items": []}
    orders = await _get(owner_client, "orders-in-progress")
    assert [s["count"] for s in orders["stages"]] == [0, 0, 0, 0] and orders["items"] == []
    arriving = await _get(owner_client, "arriving")
    assert arriving["late_units"] == arriving["later_units"] == arriving["unknown_units"] == 0
    assert [w["units"] for w in arriving["weeks"]] == [0] * 8
    assert (await _get(owner_client, "stock-age"))["items"] == []
    owed = await _get(owner_client, "owed")
    assert [b["zar"] for b in owed["buckets"]] == ["0.00"] * 4 and owed["items"] == []
    bills = await _get(owner_client, "bills-to-pay")
    assert bills["overdue_zar"] == bills["later_zar"] == "0.00" and bills["items"] == []
    cash = await _get(owner_client, "cash")
    assert len(cash["weeks"]) == 12
    assert cash["weeks"][-1]["week_start"] <= shop_today().isoformat()
    assert all(w["in_zar"] == w["out_zar"] == "0.00" for w in cash["weeks"])


@pytest.mark.parametrize(
    ("role", "sales", "books", "costs"),
    [
        ("warehouse", False, False, False),
        ("till", False, False, False),
        ("buyer", True, False, True),
        ("books", True, True, True),
    ],
)
async def test_each_role_sees_only_its_widgets(
    async_client: AsyncClient, role: str, sales: bool, books: bool, costs: bool
) -> None:
    for path in (*WIDGETS, "layout"):
        assert (await async_client.get(f"{HOME}/{path}")).status_code == 401
    email = f"home-{role}@example.com"
    await create_test_staff(async_client, email=email, role=role)
    assert (await authenticate_as(async_client, email)).status_code == 200
    expected = {path: 200 for path in WIDGETS}
    expected["best-sellers"] = 200 if sales else 403
    for path in ("owed", "bills-to-pay", "cash"):
        expected[path] = 200 if books else 403
    assert {
        path: (await async_client.get(f"{HOME}/{path}")).status_code for path in WIDGETS
    } == expected
    db = async_client.test_db
    sku = await _sku(db, f"AGE-{role}")
    await _shelf(db, sku, await _location_id_by_name(async_client, "Kramerville"), 2)
    age = await _get(async_client, "stock-age")
    assert (age["items"][0]["cost_zar"] is not None) is costs


async def test_needs_ordering(owner_client: AsyncClient, ops_headers: dict[str, str]) -> None:
    db = owner_client.test_db
    showroom = await _location_id_by_name(owner_client, "Bedfordview")
    warehouse = await _location_id_by_name(owner_client, "Kramerville")
    customer = await _create_customer(owner_client)

    sofa = await _sku(db, "NO-SOFA", name="Sofa")
    await _shelf(db, sofa, showroom, 2)
    await _shelf(db, sofa, warehouse, -5)  # an oversold branch does not cancel the showroom
    db.add(
        StockReservation(
            sku_id=sofa.id,
            qty=1,
            holder_kind=HOLDER_BASKET,
            holder_id=uuid.uuid4(),
            location_id=uuid.UUID(showroom),
        )
    )
    db.add(SkuStock(sku_id=sofa.id, on_order=D(1)))
    lamp = await _sku(db, "NO-LAMP", name="Lamp")
    await _shelf(db, lamp, showroom, 5)
    held = await _sku(db, "NO-HELD", name="Held")
    order = await _order(
        db,
        customer,
        "SO-H1",
        [(sofa, 3, 0, "300"), (lamp, 1, 0, "100"), (held, 1, 1, "400")],
        paid="1000.01",
        age_days=9,
    )

    kit = await _sku(db, "NO-KIT", name="Dining set")
    table = await _sku(db, "NO-TABLE", name="Table")
    chair = await _sku(db, "NO-CHAIR", name="Chair")
    db.add_all(
        [
            SkuBomLine(parent_sku_id=kit.id, component_sku_id=table.id, qty=D(1)),
            SkuBomLine(parent_sku_id=kit.id, component_sku_id=chair.id, qty=D(4)),
        ]
    )
    await _layby(db, customer, showroom, "LB-H1", kit, paid="500.00", status=LaybyStatus.READY)
    await _layby(db, customer, showroom, "LB-H2", lamp, paid="50.00", hold=True)
    gone = await _sku(db, "NO-GONE", name="Archived", is_archived=True)
    await _order(db, customer, "SO-H2", [(gone, 1, 0, "10")], paid="0")
    await _order(
        db, customer, "SO-H3", [(sofa, 9, 0, "10")], paid="0", status=SalesOrderStatus.INVOICED
    )

    pair = await _sku(db, "NO-PAIR", name="Pair")
    await _order(db, customer, "SO-H4", [(pair, 1, 0, "10"), (pair, 1, 0, "10")], paid="0")
    wanted = await _sku(db, "NO-WANTED", name="Wanted")
    back = await _sku(db, "NO-BACK", name="Back in stock")
    await _shelf(db, back, warehouse, 1)
    taken = await _sku(db, "NO-TAKEN", name="Last one sold")
    await _shelf(db, taken, showroom, 1)
    await _order(db, customer, "SO-H5", [(taken, 1, 0, "10")], paid="0")
    await db.commit()

    data = await _get(owner_client, "needs-ordering")
    assert data["shoppers_as_of"] is None
    assert [i["our_ref"] for i in data["items"]] == ["NO-CHAIR", "NO-PAIR", "NO-SOFA", "NO-TABLE"]

    report = [
        _request(wanted.id, 3, days=20),
        _request(back.id),
        _request(taken.id, 2),
        _request(uuid.uuid4(), 9),
    ]
    response = await owner_client.put(STOCK_REQUESTS, json={"items": report}, headers=ops_headers)
    assert response.status_code == 200, response.text
    assert response.json() == {"products": 4}

    data = await _get(owner_client, "needs-ordering")
    assert data["shoppers_as_of"] is not None
    items = {i["our_ref"]: i for i in data["items"]}
    assert list(items) == [
        "NO-CHAIR",
        "NO-PAIR",
        "NO-SOFA",
        "NO-TABLE",
        "NO-TAKEN",
        "NO-WANTED",
    ]
    # The last one on the shelf goes to an order, so the shoppers still need one bought.
    last = items["NO-TAKEN"]
    assert (last["covered_qty"], last["to_order_qty"], last["shoppers_waiting"]) == (1, 1, 2)
    # One product on two lines of one order is one document of two.
    assert [d["qty"] for d in items["NO-PAIR"]["documents"]] == [2]

    # 2 on the showroom shelf less 1 in a till basket, plus 1 on order, cover 2 of the 3 sold.
    sofa_row = items["NO-SOFA"]
    assert (sofa_row["on_hand"], sofa_row["on_order"], sofa_row["sold_qty"]) == (1, 1, 3)
    assert (sofa_row["covered_qty"], sofa_row["to_order_qty"]) == (2, 1)
    # The order's payment splits over all three lines by value incl. VAT: 1035/115/460 of 1000.01.
    assert sofa_row["deposits_zar"] == "642.86"
    assert sofa_row["documents"] == [
        {
            "id": str(order.id),
            "kind": "sales_order",
            "number": "SO-H1",
            "customer_name": "Layby Customer",
            "qty": 3,
            "amount_paid": "1000.01",
            "total_inc_vat": "1610.00",
            "days_waiting": 9,
        }
    ]
    # A ready layby still takes its kit from the shelf: four chairs and a table, never the kit.
    assert (items["NO-CHAIR"]["to_order_qty"], items["NO-TABLE"]["to_order_qty"]) == (4, 1)
    assert D(items["NO-CHAIR"]["deposits_zar"]) + D(items["NO-TABLE"]["deposits_zar"]) == D(500)
    assert items["NO-CHAIR"]["documents"][0]["kind"] == "layby"
    shopper = items["NO-WANTED"]
    assert (shopper["sold_qty"], shopper["to_order_qty"], shopper["shoppers_waiting"]) == (0, 1, 3)
    assert shopper["oldest_wait_days"] == 20 and shopper["deposits_zar"] == "0.00"

    # A new report replaces the old one; duplicates and bad counts are refused.
    assert (
        await owner_client.put(STOCK_REQUESTS, json={"items": []}, headers=ops_headers)
    ).status_code == 200
    assert "NO-WANTED" not in [
        i["our_ref"] for i in (await _get(owner_client, "needs-ordering"))["items"]
    ]
    for bad in (
        [_request(wanted.id), _request(wanted.id)],
        [_request(wanted.id, 0)],
        [_request(wanted.id, 10**30)],
        # Dates Home could not turn into a shop day, or that lie ahead.
        [_request(wanted.id) | {"oldest_at": "9999-12-31T23:00:00Z"}],
        [_request(wanted.id) | {"oldest_at": "9999-12-31T23:00:00-05:00"}],
        [_request(wanted.id) | {"oldest_at": "0001-01-01T00:00:00+05:00"}],
        [_request(wanted.id, days=-2)],
    ):
        response = await owner_client.put(STOCK_REQUESTS, json={"items": bad}, headers=ops_headers)
        assert response.status_code == 422, response.text
    assert (await owner_client.put(STOCK_REQUESTS, json={"items": []})).status_code == 401


async def test_concurrent_shop_reports_replace_one_row(async_engine, ops_headers) -> None:
    team = tenant_id_ctx.get()
    maker = async_sessionmaker(
        async_engine, expire_on_commit=False, sync_session_class=TenantSession
    )

    async def report(waiting: int) -> None:
        async with maker() as db:
            await OpsCommerceService(db).replace_stock_requests(
                [
                    StorefrontStockRequest(
                        source_sku_id=uuid.uuid4(),
                        waiting=waiting,
                        oldest_at=datetime.now(timezone.utc),
                    )
                ],
                authorization=ops_headers["Authorization"],
                requested_company=str(team),
                request_host="test",
            )

    try:
        await asyncio.gather(report(1), report(2), report(3), report(4))
        async with maker() as db:
            rows = (await db.scalars(sa.select(StorefrontStockRequestReport))).all()
            assert len(rows) == 1
    finally:
        async with maker() as db:
            await db.execute(sa.delete(StorefrontStockRequestReport))
            await db.commit()


async def test_running_low(owner_client: AsyncClient) -> None:
    db = owner_client.test_db
    showroom = await _location_id_by_name(owner_client, "Bedfordview")
    customer = await _create_customer(owner_client)
    today = shop_today()
    fast = await _sku(db, "RL-FAST", lead_time_days=21)
    zero = await _sku(db, "RL-ZERO")
    plenty = await _sku(db, "RL-PLENTY")
    stopped = await _sku(db, "RL-STOP", do_not_reorder=True)
    old = await _sku(db, "RL-OLD")
    kit = await _sku(db, "RL-KIT")
    part = await _sku(db, "RL-PART")
    db.add(SkuBomLine(parent_sku_id=kit.id, component_sku_id=part.id, qty=D(1)))
    for sku, qty in ((fast, 1), (plenty, 9), (stopped, 1), (old, 0), (part, 5)):
        await _shelf(db, sku, showroom, qty)
    await db.commit()
    await _invoice(owner_client, customer, today, [(fast, 2), (zero, 1), (plenty, 1), (stopped, 1)])
    await _invoice(owner_client, customer, today - timedelta(days=10), [(fast, 1), (kit, 1)])
    await _invoice(owner_client, customer, today - timedelta(days=61), [(old, 5)])

    items = (await _get(owner_client, "running-low"))["items"]
    assert [(i["our_ref"], i["days_left"]) for i in items] == [("RL-ZERO", 0), ("RL-FAST", 20)]
    assert (items[1]["sold_qty"], items[1]["lead_time_days"], items[1]["lead_time_is_default"]) == (
        3,
        21,
        False,
    )
    assert (items[0]["lead_time_days"], items[0]["lead_time_is_default"]) == (30, True)
    wide = await _get(
        owner_client, "running-low", days=90, max_on_hand=9, include_do_not_reorder=True
    )
    assert [i["our_ref"] for i in wide["items"]] == [
        "RL-OLD",
        "RL-ZERO",
        "RL-FAST",
        "RL-STOP",
        "RL-PART",
        "RL-PLENTY",
    ]
    # The same invoiced quantities as the Sales by SKU report over the same days.
    report = await ReportsService(db).sales_by_sku(today - timedelta(days=89), today)
    by_report = {str(line.sku_id): line.qty for line in report.lines}
    by_report[str(part.id)] = by_report.pop(str(kit.id))  # the report keeps kits whole
    assert all(by_report[i["sku_id"]] == i["sold_qty"] for i in wide["items"])
    for bad in ({"days": 45}, {"max_on_hand": -1}, {"max_on_hand": 100}):
        assert (await owner_client.get(f"{HOME}/running-low", params=bad)).status_code == 422


async def test_running_low_counts_a_sold_kit_as_its_components(owner_client: AsyncClient) -> None:
    db = owner_client.test_db
    showroom = await _location_id_by_name(owner_client, "Bedfordview")
    customer = await _create_customer(owner_client)
    kit = await _sku(db, "RK-SET", do_not_reorder=True)
    chair = await _sku(db, "RK-CHAIR")
    db.add(SkuBomLine(parent_sku_id=kit.id, component_sku_id=chair.id, qty=D(4)))
    await _shelf(db, chair, showroom, 2)
    await db.commit()
    await _invoice(owner_client, customer, shop_today(), [(kit, 2), (chair, 1)])

    items = (await _get(owner_client, "running-low", include_do_not_reorder=True))["items"]
    # Two sets of four and one on its own; 2 left at 9 in 60 days.
    assert [(i["our_ref"], i["sold_qty"], i["days_left"]) for i in items] == [("RK-CHAIR", 9, 13)]


async def test_arriving_by_expected_week(owner_client: AsyncClient) -> None:
    db = owner_client.test_db
    supplier = Supplier(name="Arriving Maker", default_currency="ZAR")
    db.add(supplier)
    await db.flush()
    today = shop_today()
    monday = today - timedelta(days=today.weekday())
    # Ordered 10 days ago, so the lead time alone decides when each product is expected.
    late = await _sku(db, "AR-LATE", lead_time_days=3)
    now = await _sku(db, "AR-NOW", lead_time_days=10)
    third = await _sku(db, "AR-THIRD", lead_time_days=10 + 14 + (monday - today).days)
    later = await _sku(db, "AR-LATER", lead_time_days=100)
    unknown = await _sku(db, "AR-UNKNOWN")

    async def order(number: str, lines: list[tuple[Sku, int]], **fields) -> None:
        po = PurchaseOrder(
            po_number=number,
            supplier_id=supplier.id,
            status=fields.pop("status", PurchaseOrderStatus.ON_WATER),
            ordered_at=datetime.now(timezone.utc) - timedelta(days=10),
            **fields,
        )
        db.add(po)
        await db.flush()
        db.add_all([PoLine(po_id=po.id, sku_id=sku.id, qty=D(qty)) for sku, qty in lines])

    await order("PO-A1", [(late, 2), (now, 3)])
    await order("PO-A2", [(third, 4), (later, 5), (unknown, 6)], status=PurchaseOrderStatus.OPEN)
    await order("PO-A3", [(late, 7)])
    await order("PO-A4", [(now, 50)], status=PurchaseOrderStatus.RECEIVED)
    await order("PO-A5", [(now, 50)], is_archive=True)
    await db.commit()

    data = await _get(owner_client, "arriving")
    assert (data["late_units"], data["later_units"], data["unknown_units"]) == (9, 5, 6)
    assert [w["units"] for w in data["weeks"]] == [3, 0, 4, 0, 0, 0, 0, 0]
    assert data["weeks"][0]["week_start"] == monday.isoformat()
    # An order is expected when its last product is, and late only once that day has passed.
    assert [
        (i["po_number"], i["units"], i["expected_on"], i["late_days"]) for i in data["items"]
    ] == [
        ("PO-A3", 7, (today - timedelta(days=7)).isoformat(), 7),
        ("PO-A1", 5, today.isoformat(), 0),
        ("PO-A2", 15, (today + timedelta(days=90)).isoformat(), 0),
    ]


async def test_best_sellers_share_home_performance_documents(owner_client: AsyncClient) -> None:
    db = owner_client.test_db
    customer = await _create_customer(owner_client)
    today = shop_today()
    chair = await _sku(db, "BS-CHAIR")
    stool = await _sku(db, "BS-STOOL")
    await db.commit()
    await _invoice(owner_client, customer, today - timedelta(days=1), [(chair, 2), (stool, 1)])
    await _invoice(owner_client, customer, today - timedelta(days=8), [(chair, 1)])
    await _invoice(owner_client, customer, today, [(stool, 9)])  # today is not complete
    items = (await _get(owner_client, "best-sellers", days=7))["items"]
    assert [(i["our_ref"], i["qty"], i["net_zar"], i["previous_net_zar"]) for i in items] == [
        ("BS-CHAIR", 2, "200.00", "100.00"),
        ("BS-STOOL", 1, "100.00", "0.00"),
    ]
    performance = await _get(owner_client, "performance", days=7)
    assert performance["current"]["totals"]["net_sales_zar"] == "300.00"
    assert (await owner_client.get(f"{HOME}/best-sellers", params={"days": 14})).status_code == 422


async def test_locations_of_another_business_or_archived_are_not_found(
    owner_client: AsyncClient,
) -> None:
    db = owner_client.test_db
    team = Team(name="Elsewhere", slug="elsewhere-home")
    db.add(team)
    await db.flush()
    foreign = Location(team_id=team.id, name="Elsewhere", type=LocationType.SHOWROOM)
    archived = Location(name="Closed", type=LocationType.SHOWROOM, is_archived=True)
    db.add_all([foreign, archived])
    await db.flush()
    for location in (foreign.id, archived.id, uuid.uuid4()):
        response = await owner_client.get(
            f"{HOME}/best-sellers", params={"location_id": str(location)}
        )
        assert response.status_code == 404


async def test_orders_follow_delivery_states(owner_client: AsyncClient) -> None:
    from app.models.delivery import Delivery, DeliveryStatus

    db = owner_client.test_db
    customer = await _create_customer(owner_client)
    showroom = await _location_id_by_name(owner_client, "Bedfordview")
    owner = await db.scalar(sa.select(User.id).where(User.role == "owner"))
    sku = await _sku(db, "OIP")
    stages = {}
    for number, status, delivery in (
        ("SO-A", SalesOrderStatus.AWAITING_STOCK, None),
        ("SO-R", SalesOrderStatus.OPEN, None),
        ("SO-P", SalesOrderStatus.OPEN, DeliveryStatus.PACKED),
        ("SO-L", SalesOrderStatus.OPEN, DeliveryStatus.LOADED),
        ("SO-D", SalesOrderStatus.OPEN, DeliveryStatus.DELIVERED),
        ("SO-C", SalesOrderStatus.OPEN, DeliveryStatus.CANCELLED),
    ):
        order = await _order(db, customer, number, [(sku, 1, 1, "100")], paid="0", status=status)
        if delivery is not None:
            db.add(
                Delivery(
                    source_type="sales_order",
                    sales_order_id=order.id,
                    status=delivery,
                    delivery_number=f"DEL-{number}",
                    location_id=uuid.UUID(showroom),
                    created_by_user_id=owner,
                )
            )
        stages[number] = order
    await db.flush()
    data = await _get(owner_client, "orders-in-progress")
    assert {s["stage"]: s["count"] for s in data["stages"]} == {
        "awaiting_stock": 1,
        "ready": 2,
        "packed": 1,
        "on_the_way": 1,
    }
    assert {i["number"]: i["stage"] for i in data["items"]} == {
        "SO-A": "awaiting_stock",
        "SO-R": "ready",
        "SO-C": "ready",
        "SO-P": "packed",
        "SO-L": "on_the_way",
    }


async def test_money_widgets_equal_the_books_pages(owner_client: AsyncClient) -> None:
    """Owed equals the Invoices summary, Bills the Bills summary, Cash the Payments rule."""
    db = owner_client.test_db
    customer = await _create_customer(owner_client)
    today = shop_today()
    sku = await _sku(db, "MONEY")
    await db.commit()
    for age in (0, 20, 45, 90):
        await _invoice(owner_client, customer, today - timedelta(days=age), [(sku, 1)])
    supplier = await owner_client.post(
        "/api/v1/suppliers", json={"name": "Home supplier", "default_currency": "ZAR"}
    )
    assert supplier.status_code == 201, supplier.text
    for due_in, amount, approval in (
        (-10, "100.00", "approved"),
        (3, "250.00", "approved"),
        (70, "40.00", "approved"),
        (10, "15.00", "awaiting_approval"),
        (10, "99.00", "draft"),
    ):
        bill = await owner_client.post(
            "/api/v1/bills",
            json={
                "supplier_id": supplier.json()["id"],
                "supplier_ref": f"REF-{due_in}-{approval}",
                "issue_date": (today + timedelta(days=due_in - 30)).isoformat(),
                "due_date": (today + timedelta(days=due_in)).isoformat(),
                "currency": "ZAR",
                "approval_status": approval,
                "lines": [{"description": "Stock", "qty": 1, "unit_amount": amount}],
            },
        )
        assert bill.status_code == 201, bill.text

    owed = await _get(owner_client, "owed")
    invoices = await InvoiceService(db).summary()
    assert sum(D(b["zar"]) for b in owed["buckets"]) == invoices.outstanding_zar
    assert sum(D(b["zar"]) for b in owed["buckets"][1:]) == invoices.overdue_zar
    assert sum(b["count"] for b in owed["buckets"]) == invoices.outstanding_count

    bills = await _get(owner_client, "bills-to-pay")
    summary = await BillService(db).summary()
    total = (
        D(bills["overdue_zar"]) + D(bills["later_zar"]) + sum(D(w["zar"]) for w in bills["weeks"])
    )
    assert (D(bills["overdue_zar"]), bills["overdue_count"]) == (
        summary.overdue_zar,
        summary.overdue_count,
    )
    assert total == summary.owing_zar and len(bills["items"]) == summary.owing_count

    cash = await _get(owner_client, "cash")
    crud = PaymentCRUD(db)
    for week in cash["weeks"]:
        start = date.fromisoformat(week["week_start"])
        month, *_ = await crud.summary(
            start, min(start + timedelta(days=7), today + timedelta(days=1))
        )
        assert D(week["in_zar"]) == month.get("in", (0, D(0)))[1]
        assert D(week["out_zar"]) == month.get("out", (0, D(0)))[1]


async def test_stock_age_costs_equal_the_stock_valuation_report(owner_client: AsyncClient) -> None:
    db = owner_client.test_db
    showroom = await _location_id_by_name(owner_client, "Bedfordview")
    for ref, qty, cost in (("SA-1", 3, "10.005"), ("SA-2", 1, "99.99"), ("SA-3", -2, "5.00")):
        await _shelf(db, await _sku(db, ref, category="Seating"), showroom, qty, cost)
    data = await _get(owner_client, "stock-age")
    valuation = await ReportsService(db).stock_valuation()
    assert sum(D(c) for row in data["items"] for c in row["cost_zar"]) == valuation.total_value_zar
    assert sum(u for row in data["items"] for u in row["units"]) == valuation.total_on_hand


async def test_stock_age_bands_by_last_receipt_else_creation(owner_client: AsyncClient) -> None:
    db = owner_client.test_db
    showroom = await _location_id_by_name(owner_client, "Bedfordview")
    supplier = Supplier(name="Age Maker", default_currency="ZAR")
    db.add(supplier)
    await db.flush()
    for days, qty in ((60, 1), (61, 2), (120, 4), (121, 8), (180, 16), (181, 32)):
        created = datetime.utcnow() - timedelta(days=days)
        sku = await _sku(db, f"SB-{days}", category="Seating", created_at=created)
        await _shelf(db, sku, showroom, qty)
    back = await _sku(
        db, "SB-BACK", category="Tables", created_at=datetime.utcnow() - timedelta(days=400)
    )
    await _shelf(db, back, showroom, 5)
    for age in (300, 70):
        po = PurchaseOrder(
            po_number=f"PO-SB-{age}",
            supplier_id=supplier.id,
            status=PurchaseOrderStatus.RECEIVED,
            received_at=datetime.now(timezone.utc) - timedelta(days=age),
        )
        db.add(po)
        await db.flush()
        db.add(PoLine(po_id=po.id, sku_id=back.id, qty=D(1)))
    await db.commit()

    rows = {r["category"]: r["units"] for r in (await _get(owner_client, "stock-age"))["items"]}
    assert rows == {"Seating": [1, 6, 24, 32], "Tables": [0, 5, 0, 0]}


async def test_layout_is_per_person_and_drops_retired_widgets(
    owner_client: AsyncClient, async_client: AsyncClient
) -> None:
    default = (await owner_client.get(f"{HOME}/layout")).json()
    assert default == {
        "widgets": None,
        "running_low": {"max_on_hand": 2, "days": 60, "include_do_not_reorder": False},
    }
    layout = {
        "widgets": [{"key": "sales", "size": "l"}, {"key": "to-order", "size": "m"}],
        "running_low": {"max_on_hand": 4, "days": 90, "include_do_not_reorder": True},
    }
    for _ in range(2):  # saving again replaces the one row
        response = await owner_client.put(f"{HOME}/layout", json=layout)
        assert response.status_code == 200 and response.json() == layout
    assert (await owner_client.get(f"{HOME}/layout")).json() == layout

    db = owner_client.test_db
    owner = await db.scalar(sa.select(User.id).where(User.role == "owner"))
    record = await db.scalar(sa.select(HomeLayoutRecord).where(HomeLayoutRecord.user_id == owner))
    record.widgets = [
        {"key": "retired", "size": "m"},
        {"key": "cash", "size": "xl"},
        *layout["widgets"],
    ]
    record.running_low = {"days": 7}
    await db.flush()
    assert (await owner_client.get(f"{HOME}/layout")).json() == {
        "widgets": layout["widgets"],
        "running_low": default["running_low"],
    }

    for bad in (
        {"widgets": [{"key": "sales", "size": "s"}, {"key": "sales", "size": "m"}]},
        {"widgets": [{"key": "unknown", "size": "s"}]},
        {"running_low": {"days": 45}},
        {"user_id": str(owner)},
    ):
        assert (await owner_client.put(f"{HOME}/layout", json=bad)).status_code == 422

    # owner_client is async_client signed in as the owner; now it is someone else.
    await create_test_staff(async_client, email="home-layout@example.com", role="till")
    assert (await authenticate_as(async_client, "home-layout@example.com")).status_code == 200
    assert (await async_client.get(f"{HOME}/layout")).json() == default
    assert (await async_client.put(f"{HOME}/layout", json={"widgets": []})).status_code == 200
    rows = (await db.execute(sa.select(HomeLayoutRecord.widgets))).scalars().all()
    # Reading dropped the retired widgets from the answer, not from what was stored.
    assert sorted(len(widgets) for widgets in rows) == [0, 4]


async def _statements(db: AsyncSession, async_engine, call) -> int:
    statements: list[str] = []
    # Each request starts a fresh transaction on an empty session.
    await db.commit()
    db.expunge_all()

    def on_statement(_conn, _cursor, statement, *_args) -> None:
        if not statement.startswith(("SAVEPOINT", "RELEASE")):
            statements.append(statement)

    sa.event.listen(async_engine.sync_engine, "before_cursor_execute", on_statement)
    try:
        await call()
    finally:
        sa.event.remove(async_engine.sync_engine, "before_cursor_execute", on_statement)
    return len(statements)


async def test_query_count_does_not_grow_with_products(
    owner_client: AsyncClient, async_engine, ops_headers: dict[str, str]
) -> None:
    db = owner_client.test_db
    showroom = await _location_id_by_name(owner_client, "Bedfordview")
    customer = await _create_customer(owner_client)
    yesterday = shop_today() - timedelta(days=1)

    async def grow(prefix: str) -> None:
        skus = [await _sku(db, f"{prefix}-{n}", lead_time_days=n) for n in range(1, 4)]
        for sku in skus:
            await _shelf(db, sku, showroom, 1)
        await _order(db, customer, f"SO-{prefix}", [(s, 2, 0, "10") for s in skus], paid="5")
        await db.commit()
        await _invoice(owner_client, customer, yesterday, [(s, 1) for s in skus])
        response = await owner_client.put(
            STOCK_REQUESTS, json={"items": [_request(s.id) for s in skus]}, headers=ops_headers
        )
        assert response.status_code == 200

    async def read_all() -> None:
        for path in WIDGETS:
            await _get(owner_client, path)

    await grow("QC-A")
    await read_all()  # warm per-process caches before counting
    few = await _statements(db, async_engine, read_all)
    await grow("QC-B")
    await grow("QC-C")
    assert await _statements(db, async_engine, read_all) == few


async def test_another_business_stays_out(owner_client: AsyncClient) -> None:
    db = owner_client.test_db
    team = Team(name="Neighbour", slug="neighbour-home")
    db.add(team)
    await db.flush()
    location = Location(team_id=team.id, name="Neighbour", type=LocationType.SHOWROOM)
    customer = await _create_customer(owner_client)
    db.add(location)
    await db.flush()
    sku = await _sku(db, "NB-SOFA", team_id=team.id)
    db.add(LocationStock(team_id=team.id, sku_id=sku.id, location_id=location.id, on_hand=3))
    order = await _order(db, customer, "SO-NB", [(sku, 2, 0, "10")], paid="0")
    order.team_id = team.id
    for line in await db.scalars(
        sa.select(SalesOrderLine).where(SalesOrderLine.sales_order_id == order.id)
    ):
        line.team_id = team.id
    db.add(
        StorefrontStockRequestReport(
            team_id=team.id,
            received_at=datetime.now(timezone.utc),
            items=[{"sku_id": str(sku.id), "waiting": 4, "oldest_at": "2026-12-01T00:00:00+00:00"}],
        )
    )
    await db.flush()
    assert await _get(owner_client, "needs-ordering") == {"items": [], "shoppers_as_of": None}
    assert (await _get(owner_client, "stock-age"))["items"] == []
    orders = await _get(owner_client, "orders-in-progress")
    assert orders["items"] == []
