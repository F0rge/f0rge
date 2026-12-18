"""Lists send what the screen shows: pickers get columns, never whole records.

Each light list must agree with the full list beside it, keep its permissions and cost
masking, and stay at a fixed number of statements without building ORM objects per row.
"""

from __future__ import annotations

import datetime
import uuid
from decimal import Decimal

import pytest
import sqlalchemy as sa
from httpx import ASGITransport, AsyncClient
from sqlalchemy import event
from sqlalchemy.ext.asyncio import AsyncSession

from app.crud.purchase_order import LocationStockCRUD
from app.database import get_db
from app.main import app
from app.models.account import Account, AccountType
from app.models.credit_note import CreditNote
from app.models.customer import Customer
from app.models.delivery import Delivery, DeliveryLine, DeliverySourceType, DeliveryStatus
from app.models.proforma import Proforma
from app.models.supplier import Supplier
from app.models.inventory import LocationStock
from app.models.location import Location
from app.models.membership import Membership
from app.models.pick import Pick, PickSourceType, PickStatus
from app.models.price_list import PriceList, PriceListItem
from app.models.sku import Sku
from app.models.sku_bom_line import SkuBomLine
from app.models.stock_adjustment import (
    StockAdjustment,
    StockAdjustmentLine,
    StockAdjustmentReason,
    StockAdjustmentStatus,
)
from app.models.stocktake import Stocktake, StocktakeLine, StocktakeStatus
from app.models.tax_invoice import TaxInvoice
from app.models.user import User
from f0rge_db.organisation import organisation_session
from tests.conftest import authenticate_as, signed_clerk_token
from tests.test_tenant_database import rls_database_url, tenant_database  # noqa: F401

LIGHT_LISTS = (
    "/api/v1/accounts/options",
    "/api/v1/skus/options",
    "/api/v1/skus/labels",
    "/api/v1/price-lists/options",
    "/api/v1/inventory/levels",
    "/api/v1/customers/options",
    "/api/v1/suppliers/options",
    "/api/v1/proformas/options",
)


def _sku(ref: str, **fields) -> Sku:
    return Sku(
        **{"our_ref": ref, "our_barcode": ref, "name": ref, "design": ref, "fabric": ref} | fields
    )


async def _seed(db: AsyncSession, count: int, prefix: str = "LIGHT") -> list[Sku]:
    """``count`` SKUs, each priced on one list, in stock at both locations, plus a customer."""
    skus = [
        _sku(
            f"{prefix}-{index:03d}",
            category="Sofas" if index % 2 else None,
            supplier_ref=f"S-{index}",
            retail_ex_vat=Decimal("100.1234") + index,
            wholesale_ex_vat=Decimal("80.00"),
            photo_storage_key="skus/a.jpg" if index % 3 == 0 else None,
            sell_multiple=2,
            min_sell_qty=4,
        )
        for index in range(count)
    ]
    price_list = PriceList(name=f"{prefix} list")
    supplier = Supplier(name=f"{prefix} supplier")
    db.add_all([*skus, price_list, supplier])
    await db.flush()
    db.add(
        Proforma(
            supplier_id=supplier.id,
            invoice_number=f"{prefix}-PRO",
            invoice_date=datetime.date.today(),
            currency="USD",
            pdf_storage_key="synthetic.pdf",
        )
    )
    locations = list(await db.scalars(sa.select(Location).order_by(Location.name)))
    for sku in skus:
        db.add(PriceListItem(price_list_id=price_list.id, sku_id=sku.id, unit_ex_vat=Decimal(50)))
        for step, location in enumerate(locations):
            db.add(
                LocationStock(
                    sku_id=sku.id,
                    location_id=location.id,
                    on_hand=Decimal("1.5") + step,
                    unit_cost_zar=Decimal(60) + step,
                )
            )
        db.add(Customer(name=f"{prefix} customer {sku.our_ref}"))
    await db.flush()
    return skus


async def test_catalogue_size_cost_lookup_uses_one_id_array(async_db):
    (sku,) = await _seed(async_db, 1)
    stock = LocationStockCRUD(async_db)
    expected = await stock.on_hand_cost_pairs([sku.id])
    assert expected[sku.id]
    ids = [uuid.UUID(int=i) for i in range(32768)]
    assert await stock.on_hand_cost_pairs([*ids, sku.id]) == expected


async def _get(client: AsyncClient, path: str):
    response = await client.get(path)
    assert response.status_code == 200, response.text
    return response.json()


@pytest.mark.parametrize("path", LIGHT_LISTS)
async def test_light_lists_need_a_sign_in_and_nothing_more(async_client, path):
    assert (await async_client.get(path)).status_code == 401
    assert (await authenticate_as(async_client, "warehouse@example.com")).status_code == 200
    assert (await async_client.get(path)).status_code == 200


@pytest.mark.parametrize("lifecycle", ["active", "all"])
async def test_sku_options_agree_with_the_full_list(owner_client, async_db, lifecycle):
    skus = await _seed(async_db, 4)
    skus[0].is_sellable = False
    skus[1].gallery_photo_keys = ["skus/1.jpg", "skus/2.jpg", "skus/3.jpg"]
    skus[2].till_no_stock_required = skus[2].exclude_from_commission = True
    skus[3].is_archived = True
    async_db.add(SkuBomLine(parent_sku_id=skus[0].id, component_sku_id=skus[2].id, qty=Decimal(1)))
    await async_db.flush()

    full = await _get(owner_client, f"/api/v1/skus?lifecycle={lifecycle}")
    options = await _get(owner_client, f"/api/v1/skus/options?lifecycle={lifecycle}")

    assert [row["id"] for row in options] == [row["id"] for row in full]
    assert (str(skus[3].id) in {row["id"] for row in options}) is (lifecycle == "all")
    for option, row in zip(options, full, strict=True):
        assert option.pop("photo_version") == row["photo_version"]
        assert option.pop("has_photo") is (row["photo_storage_key"] is not None)
        assert option == {key: row[key] for key in option}
        assert not [key for key in option if "cost" in key]
    by_id = {row["id"]: row for row in options}
    assert by_id[str(skus[0].id)]["is_kit"] and not by_id[str(skus[2].id)]["is_kit"]
    assert (await owner_client.get("/api/v1/skus/options?lifecycle=gone")).status_code == 422


async def test_sku_labels_search_across_active_catalogue_before_limiting(owner_client, async_db):
    skus = await _seed(async_db, 32)
    skus[-1].name = "Oak 10%_wide"
    skus[-2].name = "Oak 100 wide"
    skus[-3].is_archived = True
    await async_db.flush()
    path = "/api/v1/skus/labels"
    sale = await _get(owner_client, "/api/v1/skus/options")
    labels = [{key: row[key] for key in ("id", "our_ref", "name")} for row in sale]
    assert await _get(owner_client, path) == labels
    assert await _get(owner_client, path + "?limit=25") == labels[:25]
    assert await _get(owner_client, path + "?q=light-031&limit=1") == [labels[-1]]
    assert await _get(owner_client, path + "?q=10%25_") == [labels[-1]]
    assert await _get(owner_client, path + "?q=light-029") == []
    assert (await owner_client.get(path + "?limit=0")).status_code == 422


async def test_barcode_and_location_filters(owner_client, async_db):
    stocked, archived = await _seed(async_db, 2)
    archived.is_archived = True
    await async_db.flush()
    path = "/api/v1/skus/options?our_barcode="
    active_match = await _get(owner_client, path + stocked.our_barcode)
    assert [row["id"] for row in active_match] == [str(stocked.id)]
    assert await _get(owner_client, path + stocked.our_barcode.lower()) == []
    assert await _get(owner_client, path + archived.our_barcode) == []
    archived_match = await _get(owner_client, path + archived.our_barcode + "&lifecycle=all")
    assert [row["id"] for row in archived_match] == [str(archived.id)]
    path = "/api/v1/inventory/levels?sku_id="
    levels = await _get(owner_client, path + str(stocked.id))
    assert [row["sku_id"] for row in levels] == [str(stocked.id)]
    assert await _get(owner_client, path + str(uuid.uuid4())) == []


async def test_supplier_and_proforma_picker_columns(owner_client, async_db):
    suppliers = [
        Supplier(name="Options funded", default_currency="ZAR"),
        Supplier(name="Options gone", is_archived=True),
    ]
    async_db.add_all(suppliers)
    await async_db.flush()
    active, gone = suppliers
    for supplier, number, archived, day in (
        (active, "LATER", False, 2),
        (active, "EARLIER", False, 1),
        (active, "OLD", True, 3),
        (gone, "DIFFERENT-SUPPLIER", False, 4),
    ):
        async_db.add(
            Proforma(
                supplier_id=supplier.id,
                invoice_number=number,
                invoice_date=datetime.date(2026, 1, day),
                currency="USD",
                pdf_storage_key="synthetic.pdf",
                is_archived=archived,
            )
        )
    await async_db.flush()
    path = "/api/v1/suppliers"
    fields = ("id", "name", "default_currency", "is_archived")
    for flag in ("false", "true"):
        full = await _get(owner_client, path + "?archived=" + flag)
        assert await _get(owner_client, path + "/options?archived=" + flag) == [
            {key: row[key] for key in fields} for row in full
        ]
    all_rows = await _get(owner_client, path + "/options?archived=all")
    assert [row["id"] for row in all_rows if row["name"].startswith("Options ")] == [
        str(active.id),
        str(gone.id),
    ]
    assert (await owner_client.get(path + "/options?archived=other")).status_code == 422
    full = await _get(owner_client, "/api/v1/proformas")
    fields = ("id", "supplier_id", "invoice_number", "invoice_date", "is_archived")
    assert await _get(owner_client, "/api/v1/proformas/options") == [
        {key: row[key] for key in fields} for row in full
    ]
    options = await _get(owner_client, f"/api/v1/proformas/options?supplier_id={active.id}")
    assert [row["invoice_number"] for row in options] == ["LATER", "EARLIER"]


async def test_price_list_options_are_the_active_lists_by_name(owner_client, async_db):
    async_db.add_all(
        [
            PriceList(name="Light B", till_require_listed_price=True),
            PriceList(name="Light A"),
            PriceList(name="Light C", is_archived=True),
        ]
    )
    await async_db.flush()
    full = await _get(owner_client, "/api/v1/price-lists")
    assert await _get(owner_client, "/api/v1/price-lists/options") == [
        {key: row[key] for key in ("id", "name", "till_require_listed_price", "is_cin7_generated")}
        for row in full
    ]
    assert [row["name"] for row in full if row["name"].startswith("Light")] == [
        "Light A",
        "Light B",
    ]


@pytest.mark.parametrize("email, sees_cost", [("owner", True), ("till", False)])
async def test_inventory_levels_agree_with_the_full_list(async_client, async_db, email, sees_cost):
    skus = await _seed(async_db, 2)
    empty, ordered = _sku("LIGHT-EMPTY"), _sku("LIGHT-ORDERED")
    async_db.add_all([empty, ordered])
    await async_db.flush()
    location = await async_db.scalar(sa.select(Location.id).limit(1))
    async_db.add(LocationStock(sku_id=empty.id, location_id=location, on_hand=Decimal(0)))
    await async_db.flush()
    await authenticate_as(async_client, f"{email}@example.com")

    full = {row["sku_id"]: row for row in await _get(async_client, "/api/v1/inventory")}
    levels = {row["sku_id"]: row for row in await _get(async_client, "/api/v1/inventory/levels")}

    assert levels.keys() == {key for key, row in full.items() if row["on_hand"] > 0}
    assert str(empty.id) not in levels and str(skus[0].id) in levels
    for sku_id, level in levels.items():
        row = full[sku_id]
        assert level == {
            "sku_id": sku_id,
            "on_hand": row["on_hand"],
            "unit_cost_zar": row["unit_cost_zar"],
            "locations": [
                {key: value for key, value in place.items() if key != "bins"}
                for place in row["locations"]
            ],
        }
        costs = [level["unit_cost_zar"], *(place["unit_cost_zar"] for place in level["locations"])]
        assert all((cost is not None) is sees_cost for cost in costs)


async def test_customer_options_agree_with_the_full_list(owner_client, async_db):
    async_db.add_all(
        [
            Customer(name="Light open", email="open@example.com", phone="0820000001"),
            Customer(
                name="Light held", on_hold=True, payment_terms_days=30, customer_type="trade",
                price_classification="Stockist",
            ),
            Customer(name="Light gone", is_archived=True),
        ]
    )  # fmt: skip
    await async_db.flush()
    active, archived = [
        await _get(owner_client, f"/api/v1/customers?archived={flag}") for flag in ("false", "true")
    ]
    path = "/api/v1/customers/options"
    options = await _get(owner_client, path)
    assert options == [{key: row[key] for key in options[0]} for row in active]
    assert set(options[0]) == {
        "id",
        "name",
        "email",
        "phone",
        "is_archived",
        "customer_type",
        "price_classification",
        "price_list_id",
        "payment_terms_days",
        "on_hold",
    }
    gone = await _get(owner_client, f"{path}?archived=true")
    assert gone == [{key: row[key] for key in options[0]} for row in archived]
    everyone = await _get(owner_client, f"{path}?archived=all")
    assert {row["id"] for row in everyone} == {row["id"] for row in [*active, *archived]}
    assert [row["name"] for row in everyone if row["name"].startswith("Light")] == [
        "Light gone",
        "Light held",
        "Light open",
    ]


async def _cost_of(db: AsyncSession, call) -> tuple[int, int]:
    """Statements run and ORM row objects built by one call."""
    statements: list[str] = []
    loaded: list[object] = []

    def on_statement(_conn, _cursor, statement, *_args) -> None:
        if not statement.startswith(("SAVEPOINT", "RELEASE")):
            statements.append(statement)

    def on_load(target, _context) -> None:
        loaded.append(target)

    db.expunge_all()
    engine = db.bind.engine.sync_engine
    models = (
        Sku,
        PriceListItem,
        LocationStock,
        Customer,
        StocktakeLine,
        StockAdjustmentLine,
        Supplier,
        Proforma,
    )
    event.listen(engine, "before_cursor_execute", on_statement)
    for model in models:
        event.listen(model, "load", on_load)
    try:
        await call()
    finally:
        event.remove(engine, "before_cursor_execute", on_statement)
        for model in models:
            event.remove(model, "load", on_load)
    return len(statements), len(loaded)


@pytest.mark.parametrize(
    "path",
    [
        *LIGHT_LISTS,
        "/api/v1/price-lists",
        "/api/v1/reports/sku-lead-times",
        "/api/v1/stocktakes?include_lines=false",
        "/api/v1/adjustments?include_lines=false",
    ],
)
async def test_light_lists_do_not_cost_more_per_row(owner_client, async_db, path):
    owner_id = await async_db.scalar(sa.select(User.id).where(User.role == "owner"))

    async def grow(prefix: str) -> None:
        skus = await _seed(async_db, 3, prefix)
        location_id = await async_db.scalar(sa.select(Location.id).limit(1))
        count = Stocktake(
            location_id=location_id,
            status=StocktakeStatus.COMPLETED,
            started_at=sa.func.now(),
            created_by_user_id=owner_id,
        )
        adjustment = StockAdjustment(
            location_id=location_id,
            reason=StockAdjustmentReason.DAMAGE,
            status=StockAdjustmentStatus.COMPLETED,
            created_by_user_id=owner_id,
        )
        async_db.add_all([count, adjustment])
        await async_db.flush()
        for sku in skus:
            async_db.add_all(
                [
                    StocktakeLine(stocktake_id=count.id, sku_id=sku.id, expected_qty=Decimal(1)),
                    StockAdjustmentLine(
                        adjustment_id=adjustment.id, sku_id=sku.id, qty_delta=Decimal(1)
                    ),
                ]
            )
        await async_db.flush()

    async def read() -> None:
        rows = await _get(owner_client, path)
        assert rows

    await grow("FIRST")
    few, _ = await _cost_of(async_db, read)
    await grow("SECOND")
    many, objects = await _cost_of(async_db, read)
    assert many == few
    assert objects == 0


async def test_latest_in_progress_stocktake_filters_before_limit(owner_client, async_db):
    path = "/api/v1/stocktakes"
    query = "?include_lines=false&status=in_progress&limit=1"
    assert await _get(owner_client, path + query) == []
    owner_id = await async_db.scalar(sa.select(User.id).where(User.role == "owner"))
    locations = list(await async_db.scalars(sa.select(Location.id).order_by(Location.name)))
    for day, location, status in (
        (1, locations[0], StocktakeStatus.IN_PROGRESS),
        (2, locations[1], StocktakeStatus.IN_PROGRESS),
        (3, locations[0], StocktakeStatus.CANCELLED),
        (4, locations[1], StocktakeStatus.COMPLETED),
    ):
        async_db.add(
            Stocktake(
                location_id=location,
                status=status,
                started_at=datetime.datetime(2026, 1, day),
                created_by_user_id=owner_id,
            )
        )
    await async_db.flush()
    history = await _get(owner_client, path + "?include_lines=false")
    assert [row["status"] for row in history] == [
        "completed",
        "cancelled",
        "in_progress",
        "in_progress",
    ]
    assert await _get(owner_client, path + query) == [history[2]]
    assert (await owner_client.get(path + "?status=invalid")).status_code == 422
    assert (await owner_client.get(path + "?limit=0")).status_code == 422


async def test_document_lists_can_leave_their_lines_out(owner_client, async_db):
    owner_id = await async_db.scalar(sa.select(User.id).where(User.role == "owner"))
    [sku] = await _seed(async_db, 1)
    location_id = await async_db.scalar(sa.select(Location.id).limit(1))
    common = {"location_id": location_id, "created_by_user_id": owner_id}
    count = Stocktake(status=StocktakeStatus.COMPLETED, started_at=sa.func.now(), **common)
    adjustment = StockAdjustment(
        reason=StockAdjustmentReason.DAMAGE, status=StockAdjustmentStatus.COMPLETED, **common
    )
    async_db.add_all([count, adjustment])
    await async_db.flush()
    async_db.add_all(
        [
            StocktakeLine(stocktake_id=count.id, sku_id=sku.id, expected_qty=Decimal(1)),
            StockAdjustmentLine(adjustment_id=adjustment.id, sku_id=sku.id, qty_delta=Decimal(1)),
        ]
    )
    await async_db.flush()
    async_db.expunge_all()
    for path in ("/api/v1/stocktakes", "/api/v1/adjustments"):
        full = await _get(owner_client, path)
        assert len(full[0]["lines"]) == 1
        assert await _get(owner_client, f"{path}?include_lines=false") == [
            row | {"lines": []} for row in full
        ]


def _invoice(customer: Customer, number: str) -> TaxInvoice:
    today = datetime.date.today()
    return TaxInvoice(
        invoice_number=number,
        customer_id=customer.id,
        issue_date=today,
        due_date=today,
        subtotal_ex_vat=Decimal(100),
        vat_amount=Decimal(15),
        vat_rate=Decimal("0.15"),
        total_inc_vat=Decimal(115),
    )


async def test_open_picks_leave_out_cancelled_and_invoiced(owner_client, async_db):
    customer = Customer(name="Light pick buyer")
    async_db.add(customer)
    await async_db.flush()
    invoice = _invoice(customer, "LIGHT-INV")
    async_db.add(invoice)
    await async_db.flush()
    picks = {
        "open": Pick(status=PickStatus.STAGED),
        "cancelled": Pick(status=PickStatus.CANCELLED),
        "sold": Pick(status=PickStatus.PICKING, invoice_id=invoice.id),
    }
    for name, pick in picks.items():
        pick.number, pick.source_type = f"LIGHT-{name}", PickSourceType.TILL
        async_db.add(pick)
    await async_db.flush()

    async def numbers(query: str) -> set[str]:
        rows = await _get(owner_client, f"/api/v1/picks?source_type=till{query}")
        return {row["number"] for row in rows if row["number"].startswith("LIGHT")}

    assert await numbers("") == {"LIGHT-open", "LIGHT-cancelled", "LIGHT-sold"}
    assert await numbers("&open_only=true") == {"LIGHT-open"}
    assert await numbers("&exclude_status=cancelled&exclude_status=staged") == {"LIGHT-sold"}


async def test_account_options_include_archived_and_omit_balances(owner_client, async_db):
    account = Account(
        code="PICK", name="Historical account", type=AccountType.ASSET, is_archived=True
    )
    async_db.add(account)
    await async_db.flush()
    rows = await _get(owner_client, "/api/v1/accounts")
    options = await _get(owner_client, "/api/v1/accounts/options")
    assert options == [
        {
            key: row[key]
            for key in ("id", "code", "name", "type", "is_bank", "tax_treatment", "is_archived")
        }
        for row in rows
    ]
    assert any(row["id"] == str(account.id) and row["is_archived"] for row in options)


async def test_credit_notes_by_invoice_preserve_total_and_order(owner_client, async_db):
    customer = Customer(name="Options credited")
    async_db.add(customer)
    await async_db.flush()
    invoices = [_invoice(customer, f"OPT-INV-{n}") for n in range(3)]
    async_db.add_all(invoices)
    await async_db.flush()
    for n, inv in enumerate(invoices):
        async_db.add(
            CreditNote(
                credit_note_number=f"OPT-CN-{n}",
                invoice_id=inv.id,
                issue_date=inv.issue_date,
                subtotal_ex_vat=inv.subtotal_ex_vat,
                total_inc_vat=inv.total_inc_vat,
                vat_rate=inv.vat_rate,
                vat_amount=inv.vat_amount,
            )
        )
    await async_db.flush()
    ids = [str(invoices[0].id), str(invoices[2].id)]
    path = "/api/v1/credit-notes"
    response = await owner_client.get(path, params={"invoice_id": ids, "limit": 1})
    assert response.status_code == 200
    assert response.json()["total"] == 2
    assert [row["invoice_id"] for row in response.json()["items"]] == [ids[1]]
    assert (await owner_client.get(path, params={"invoice_id": ids, "q": "OPT-CN-0"})).json()[
        "total"
    ] == 1
    assert (await owner_client.get(path, params={"invoice_id": [ids[0]] * 101})).status_code == 422


async def test_delivery_line_filters_preserve_counts_and_page_order(owner_client, async_db):
    customer = Customer(name="Delivery picker")
    owner_id = await async_db.scalar(sa.select(User.id).where(User.role == "owner"))
    location_id = await async_db.scalar(sa.select(Location.id).limit(1))
    sku = _sku("OPTIONS-DELIVERY")
    async_db.add_all([customer, sku])
    await async_db.flush()
    for number, descriptions in (("DL-1", ["Sofa 10%_off", "SOFA"]), ("DL-2", ["Sofa 100 off"])):
        invoice = _invoice(customer, number)
        async_db.add(invoice)
        await async_db.flush()
        delivery = Delivery(
            delivery_number=number,
            source_type=DeliverySourceType.INVOICE,
            invoice_id=invoice.id,
            location_id=location_id,
            status=DeliveryStatus.DRAFT,
            created_by_user_id=owner_id,
        )
        async_db.add(delivery)
        await async_db.flush()
        for description in descriptions:
            async_db.add(
                DeliveryLine(delivery_id=delivery.id, sku_id=sku.id, description=description, qty=3)
            )
    await async_db.flush()

    async def page(**params):
        response = await owner_client.get(
            "/api/v1/deliveries", params={"status": "draft", **params}
        )
        assert response.status_code == 200
        return response.json()

    all_rows = (await page())["items"]
    selected = await page(line_sku_id=str(sku.id), line_description="sOfA", limit=1)
    assert selected["total"] == 2
    assert selected["items"] == [
        next(row for row in all_rows if row["delivery_number"] in {"DL-1", "DL-2"})
    ]
    exact = await page(line_description="%_")
    assert [(row["delivery_number"], row["line_count"]) for row in exact["items"]] == [("DL-1", 2)]
    assert (await page(line_sku_id=str(uuid.uuid4())))["total"] == 0


@pytest.mark.no_db
async def test_light_lists_stay_inside_the_organisation(tenant_database):  # noqa: F811
    """The runtime role under FORCE RLS: each organisation sees its own rows only."""
    admin, _runtime, maker, a, b = tenant_database
    own_ids: dict[uuid.UUID, dict[str, str]] = {}
    for team in (a, b):
        async with organisation_session(maker, team) as session:
            user = User(
                team_id=team,
                clerk_user_id=f"user-light-{team.hex}",
                email=f"light-{team}@example.com",
                password_hash="synthetic",
                role="owner",
            )
            sku, customer = _sku(f"LIGHT-{team.hex[:8]}"), Customer(name=f"Light {team}")
            price_list = PriceList(name=f"Light {team}")
            place = Location(name=f"Light {team}", type="showroom")
            account = Account(code="PICK", name=f"Light {team}", type=AccountType.ASSET)
            session.add(account)
            supplier = Supplier(name=f"Light {team}")
            session.add_all([user, sku, customer, price_list, place, supplier])
            await session.flush()
            proforma = Proforma(
                supplier_id=supplier.id,
                invoice_number="LIGHT-PRO",
                invoice_date=datetime.date.today(),
                currency="USD",
                pdf_storage_key="synthetic.pdf",
            )
            session.add(proforma)
            await session.flush()
            session.add_all(
                [
                    LocationStock(sku_id=sku.id, location_id=place.id, on_hand=Decimal(1)),
                    Membership(
                        user_id=user.id,
                        team_id=team,
                        role="owner",
                        permission_source="legacy",
                        is_legacy_home=True,
                    ),
                ]
            )
            own_ids[team] = {
                "/api/v1/skus/options?lifecycle=all": str(sku.id),
                "/api/v1/skus/labels": str(sku.id),
                "/api/v1/price-lists/options": str(price_list.id),
                "/api/v1/inventory/levels": str(sku.id),
                "/api/v1/customers/options?archived=all": str(customer.id),
                "/api/v1/suppliers/options?archived=all": str(supplier.id),
                "/api/v1/proformas/options": str(proforma.id),
                "/api/v1/accounts/options": str(account.id),
            }
            await session.commit()

    async def runtime_get_db():
        async with organisation_session(maker) as session:
            yield session

    app.dependency_overrides[get_db] = runtime_get_db
    try:
        async with AsyncClient(transport=ASGITransport(app=app), base_url="http://test") as client:
            for own, foreign in ((a, b), (b, a)):
                client.headers["Authorization"] = "Bearer " + signed_clerk_token(
                    f"user-light-{own.hex}",
                    org_id=f"org-proof-{own.hex}",
                    org_slug=f"proof-{own.hex}",
                )
                for path, own_id in own_ids[own].items():
                    ids = {row.get("id") or row["sku_id"] for row in await _get(client, path)}
                    assert own_id in ids and own_ids[foreign][path] not in ids, path
    finally:
        app.dependency_overrides.pop(get_db, None)
        async with admin.begin() as conn:
            for table in ("location_stock", "price_lists", "proformas", "suppliers"):
                await conn.execute(
                    sa.text(f"DELETE FROM {table} WHERE team_id IN (:a,:b)"), {"a": a, "b": b}
                )
