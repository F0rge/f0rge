"""Home performance uses the same documents and stock costs as the retail journeys."""

from __future__ import annotations

import uuid
from datetime import date, timedelta
from decimal import Decimal

import pytest
from httpx import AsyncClient
from sqlalchemy.ext.asyncio import AsyncSession

from app.models.inventory import LocationStock
from app.models.location import Location, LocationType
from app.models.sku import Sku
from app.models.team import Team
from app.shop_dates import shop_today
from tests.catalogue_lists import ensure_category
from tests.conftest import authenticate_as, create_test_staff
from tests.test_laybys import _create_customer, _layby_payload
from tests.test_purchase_orders import _location_id_by_name
from tests.test_sku_photos import set_keys
from tests.test_stock_returns import _return_payload
from tests.test_till_any_location import _move, _sell
from tests.test_till_reservations import _stocked

URL = "/api/v1/home/performance"
STOCK_URL = "/api/v1/home/low-stock"


async def _view(client: AsyncClient, **params) -> dict:
    response = await client.get(URL, params=params)
    assert response.status_code == 200, response.text
    return response.json()


async def test_empty_days_and_invalid_filters(owner_client: AsyncClient) -> None:
    data = await _view(owner_client, days=30)
    assert len(data["current"]["daily"]) == len(data["previous"]["daily"]) == 30
    assert data["current"]["totals"] == {
        "net_sales_zar": "0.00",
        "orders": 0,
        "average_order_zar": None,
        "gross_margin_percent": None,
    }
    assert data["categories"] == data["low_stock"] == []
    assert data["low_stock_count"] == 0
    assert (await owner_client.get(URL, params={"days": 28})).status_code == 422
    assert (await owner_client.get(URL, params={"location_id": "bad-id"})).status_code == 422
    assert (await owner_client.get(URL, params={"location_id": uuid.uuid4()})).status_code == 404


async def test_deny_anonymous_and_staff_without_sales_reports(async_client: AsyncClient) -> None:
    assert (await async_client.get(URL)).status_code == 401
    assert (await async_client.get(STOCK_URL)).status_code == 401
    email = "floor@example.com"
    await create_test_staff(async_client, email=email, role="warehouse")
    assert (await authenticate_as(async_client, email)).status_code == 200
    assert (await async_client.get(URL)).status_code == 403
    assert (await async_client.get(STOCK_URL)).status_code == 403
    assert (await async_client.get("/api/v1/home")).status_code == 200


async def test_other_team_cannot_be_selected(
    owner_client: AsyncClient, async_db: AsyncSession
) -> None:
    team = Team(name="Outside", slug="outside")
    async_db.add(team)
    await async_db.flush()
    location = Location(team_id=team.id, name="Outside", type=LocationType.SHOWROOM)
    async_db.add(location)
    await async_db.flush()
    data = await _view(owner_client)
    assert all(row["name"] != "Outside" for row in data["locations"])
    for url in (URL, STOCK_URL):
        assert (await owner_client.get(url, params={"location_id": location.id})).status_code == 404


async def test_net_sales_follow_issue_dates_and_exclude_today(
    owner_client: AsyncClient, monkeypatch: pytest.MonkeyPatch
) -> None:
    today = date(2026, 12, 12)
    monkeypatch.setattr("app.services.home_performance.shop_today", lambda: today)
    monkeypatch.setattr("app.services.credit_notes.shop_today", lambda: today - timedelta(days=1))
    customer = await _create_customer(owner_client)
    for age in (15, 14, 8, 7, 0):
        response = await owner_client.post(
            "/api/v1/invoices",
            json={
                "customer_id": customer,
                "issue_date": (today - timedelta(days=age)).isoformat(),
                "lines": [
                    {"description": "Manual", "qty": 1, "unit_ex_vat": str(100 + age)},
                    {"description": "Service", "qty": 1, "unit_ex_vat": "20"},
                ],
            },
        )
        assert response.status_code == 201, response.text
        if age == 8:
            credit = await owner_client.post(
                "/api/v1/credit-notes", json={"invoice_id": response.json()["id"]}
            )
            assert credit.status_code == 201, credit.text

    data = await _view(owner_client)
    current, previous = data["current"], data["previous"]
    assert current["totals"]["orders"] == 1
    assert current["totals"]["net_sales_zar"] == "-1.00"
    assert current["totals"]["gross_margin_percent"] is None
    assert previous["totals"]["orders"] == 2
    assert previous["totals"]["net_sales_zar"] == "262.00"
    assert previous["totals"]["average_order_zar"] == "131.00"
    assert previous["totals"]["gross_margin_percent"] is None  # No posted cost on manual invoices.
    assert current["daily"][-1]["net_sales_zar"] == "-128.00"
    assert current["daily"][-1]["average_order_zar"] is None
    assert [row["date"] for row in current["daily"]] == [
        (today - timedelta(days=i)).isoformat() for i in range(7, 0, -1)
    ]
    assert data["locations"][-1]["name"] == "Unassigned"
    assert data["locations"][-1]["previous_net_sales_zar"] == "262.00"
    assert data["categories"] == [
        {
            "name": "Uncategorised",
            "sales_zar": "127.00",
            "locations": [{"location_id": None, "sales_zar": "127.00"}],
        }
    ]


async def test_home_counts_match_the_positive_balances_in_stock(owner_client: AsyncClient) -> None:
    branch = await _location_id_by_name(owner_client, "Bedfordview")
    warehouse = await _location_id_by_name(owner_client, "Kramerville")
    sku = await _stocked(owner_client, "HOME-MIXED", branch, 5)
    db = owner_client.test_db
    db.add(LocationStock(sku_id=uuid.UUID(sku["id"]), location_id=uuid.UUID(warehouse), on_hand=-3))
    await db.flush()
    assert (await _view(owner_client))["low_stock_count"] == 0
    assert (await owner_client.get("/api/v1/home")).json()["low_stock_count"] == 0


async def test_low_stock_tracks_gallery_only_photo_versions(owner_client: AsyncClient) -> None:
    branch = await _location_id_by_name(owner_client, "Bedfordview")
    sku = await _stocked(owner_client, "HOME-GALLERY", branch, 1)
    assert (await _view(owner_client))["low_stock"][0]["photo_version"] is None
    for key in ("skus/gallery.jpg", "skus/replacement.jpg"):
        version = await set_keys(
            owner_client, sku["id"], gallery_photo_keys=[key, "skus/b.jpg", "skus/c.jpg"]
        )
        assert version
        (item,) = (await _view(owner_client, location_id=branch))["low_stock"]
        assert item["photo_version"] == version
        assert key not in str(item)


async def test_branch_layby_and_unassigned_till_with_cost_grant(
    owner_client: AsyncClient, monkeypatch: pytest.MonkeyPatch
) -> None:
    tomorrow = shop_today() + timedelta(days=1)
    monkeypatch.setattr("app.services.home_performance.shop_today", lambda: tomorrow)
    branch = await _location_id_by_name(owner_client, "Bedfordview")
    warehouse = await _location_id_by_name(owner_client, "Kramerville")
    sku = await _stocked(owner_client, "HOME-CHAIR", branch, 4)
    payload = _layby_payload(
        await _create_customer(owner_client), branch, sku["id"], deposit="115.00"
    )
    payload["due_date"] = tomorrow.isoformat()
    created = await owner_client.post("/api/v1/laybys", json=payload)
    assert created.status_code == 201, created.text
    completed = await owner_client.post(f"/api/v1/laybys/{created.json()['id']}/complete")
    assert completed.status_code == 200, completed.text
    sale = await _sell(owner_client, branch, sku, 2)
    assert sale.status_code == 201, sale.text
    data = await _view(owner_client)
    assert data["can_view_margin"]
    assert data["current"]["totals"] == {
        "net_sales_zar": "300.00",
        "orders": 2,
        "average_order_zar": "150.00",
        "gross_margin_percent": "60.00",
    }
    assert data["low_stock_count"] == 1
    (item,) = data["low_stock"]
    assert item["sku_id"] == sku["id"] and item["on_hand"] == 1
    assert item["location_name"] == "Bedfordview"
    assert data["locations"][-1]["name"] == "Unassigned"
    assert data["locations"][-1]["net_sales_zar"] == "200.00"
    filtered = await _view(owner_client, location_id=branch)
    assert filtered["locations"] == data["locations"]
    assert filtered["current"]["totals"]["net_sales_zar"] == "100.00"
    branch_sales = {"location_id": branch, "sales_zar": "100.00"}
    assert data["categories"][0]["locations"] == [
        branch_sales,
        {"location_id": None, "sales_zar": "200.00"},
    ]
    assert filtered["categories"][0]["sales_zar"] == "100.00"
    assert filtered["categories"][0]["locations"] == [branch_sales]
    assert (await _view(owner_client, location_id=warehouse))["low_stock_count"] == 0

    role = await owner_client.post(
        "/api/v1/roles", json={"name": "No costs", "permissions": ["po.raise"]}
    )
    assert role.status_code == 201
    email = "reader@example.com"
    await create_test_staff(owner_client, email=email, role=role.json()["slug"])
    assert (await authenticate_as(owner_client, email)).status_code == 200
    redacted = await _view(owner_client)
    assert not redacted["can_view_margin"]
    assert redacted["current"]["totals"]["net_sales_zar"] == "300.00"
    for period in (redacted["current"], redacted["previous"]):
        assert period["totals"]["gross_margin_percent"] is None
        assert all(day["gross_margin_percent"] is None for day in period["daily"])


async def test_till_pending_pick_does_not_inflate_margin(
    owner_client: AsyncClient, monkeypatch: pytest.MonkeyPatch
) -> None:
    tomorrow = shop_today() + timedelta(days=1)
    monkeypatch.setattr("app.services.home_performance.shop_today", lambda: tomorrow)
    branch = await _location_id_by_name(owner_client, "Bedfordview")
    warehouse = await _location_id_by_name(owner_client, "Kramerville")
    sku = await _stocked(owner_client, "HOME-PICK", warehouse, 4)
    await _move(owner_client, sku, warehouse, branch, 1)
    sale = await _sell(owner_client, branch, sku, 2)
    assert sale.status_code == 201 and sale.json()["pick_id"]
    data = await _view(owner_client)
    assert Decimal(data["current"]["totals"]["net_sales_zar"]) == 200
    assert data["current"]["totals"]["gross_margin_percent"] is None

    # The second posting for the same invoice mustn't count its revenue twice.
    sold = sale.json()
    confirmed = await owner_client.post(f"/api/v1/picks/{sold['pick_id']}/confirm", json={})
    assert confirmed.status_code == 200, confirmed.text
    data = await _view(owner_client)
    assert data["current"]["totals"]["net_sales_zar"] == "200.00"
    assert data["current"]["totals"]["gross_margin_percent"] == "60.00"

    payload = _return_payload(sold["invoice_id"], warehouse, sold["lines"][0]["id"], "restock")
    created = await owner_client.post("/api/v1/returns", json=payload)
    assert created.status_code == 201, created.text
    returned = await owner_client.post(f"/api/v1/returns/{created.json()['id']}/complete")
    assert returned.status_code == 200, returned.text
    data = await _view(owner_client)
    assert data["current"]["totals"]["net_sales_zar"] == "100.00"
    assert data["current"]["totals"]["gross_margin_percent"] == "60.00"
    assert data["categories"][0]["sales_zar"] == "200.00"


async def test_low_stock_pages_match_home_and_preserve_filtered_count(
    owner_client: AsyncClient,
) -> None:
    branch = await _location_id_by_name(owner_client, "Bedfordview")
    warehouse = await _location_id_by_name(owner_client, "Kramerville")
    for i in range(11):
        await _stocked(owner_client, f"PAGE-{i:02}", branch, 1)
    await _stocked(owner_client, "OTHER", warehouse, 2)

    async def page(**params) -> dict:
        response = await owner_client.get(STOCK_URL, params=params)
        assert response.status_code == 200, response.text
        return response.json()

    assert (await owner_client.get(STOCK_URL, params={"offset": -1})).status_code == 422
    assert (await page())["low_stock_count"] == 12
    first = await page(location_id=branch)
    assert first["low_stock_count"] == 11
    assert len(first["low_stock"]) == 10
    assert first["low_stock"][:3] == (await _view(owner_client, location_id=branch))["low_stock"]
    second = await page(location_id=branch, offset=10)
    assert second["low_stock_count"] == 11
    assert [row["our_ref"] for row in first["low_stock"] + second["low_stock"]] == [
        f"PAGE-{i:02}" for i in range(11)
    ]
    assert await page(location_id=branch, offset=20) == {"low_stock_count": 11, "low_stock": []}


async def test_category_ranking_merges_other_sales_per_location(
    owner_client: AsyncClient, monkeypatch: pytest.MonkeyPatch
) -> None:
    tomorrow = shop_today() + timedelta(days=1)
    monkeypatch.setattr("app.services.home_performance.shop_today", lambda: tomorrow)
    branch = await _location_id_by_name(owner_client, "Bedfordview")
    for i in range(7):
        sku = await _stocked(owner_client, f"RANK-{i}", branch, 7)
        sale = await _sell(owner_client, branch, sku, i + 1)
        assert sale.status_code == 201, sale.text
        product = await owner_client.test_db.get(Sku, uuid.UUID(sku["id"]))
        category = await ensure_category(owner_client, f"Category {i}")
        product.category_id, product.category = category.id, category.name
        await owner_client.test_db.flush()

    groups = (await _view(owner_client))["categories"]
    assert [group["name"] for group in groups] == [
        *(f"Category {i}" for i in range(6, 1, -1)),
        "Other categories",
    ]
    assert groups[-1]["sales_zar"] == "300.00"
    assert groups[-1]["locations"] == [{"location_id": None, "sales_zar": "300.00"}]
