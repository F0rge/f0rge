from __future__ import annotations

import uuid

import pytest
from sqlalchemy import event
from decimal import Decimal

from app.crud.purchase_order import LocationStockCRUD
from app.crud.sku_stock_figures import on_order_by_sku_id
from app.models.inventory import LocationStock, SkuStock
from app.models.location import Location, LocationType
from app.models.sku import Sku
from app.models.team import Team
from tests.conftest import authenticate_as, create_test_staff
from tests.test_purchase_orders import _location_id_by_name
from tests.test_record_workspace import execute, prepare, query
from tests.test_sku_bom import _sku


@pytest.mark.parametrize("projection", [{}, {"projection": "catalogue"}])
async def test_catalogue_stock_totals_filters_and_numeric_sort_before_pagination(
    owner_client, async_db, projection
):
    empty = await _sku(owner_client, "WORKSPACE-STOCK-EMPTY")
    fractional = await _sku(owner_client, "WORKSPACE-STOCK-FRACTIONAL")
    large = await _sku(owner_client, "WORKSPACE-STOCK-LARGE")
    bedfordview = await _location_id_by_name(owner_client, "Bedfordview")
    kramerville = await _location_id_by_name(owner_client, "Kramerville")
    async_db.add_all(
        [
            LocationStock(
                sku_id=uuid.UUID(fractional["id"]),
                location_id=uuid.UUID(bedfordview),
                on_hand=Decimal("1.1250"),
                unit_cost_zar=Decimal("12.50"),
            ),
            LocationStock(
                sku_id=uuid.UUID(fractional["id"]),
                location_id=uuid.UUID(kramerville),
                on_hand=Decimal("0.8751"),
            ),
            LocationStock(
                sku_id=uuid.UUID(large["id"]), location_id=uuid.UUID(bedfordview), on_hand=11
            ),
            SkuStock(sku_id=uuid.UUID(fractional["id"]), on_order=Decimal("3.5000")),
        ]
    )
    await async_db.flush()
    await create_test_staff(
        owner_client, email="catalogue-stock-warehouse@example.com", role="warehouse"
    )
    await authenticate_as(owner_client, "catalogue-stock-warehouse@example.com")

    search = {**projection, "q": "WORKSPACE-STOCK", "sort": {"field": "on_hand"}, "limit": 1}
    first = await query(owner_client, "skus", **search)
    assert first["total"] == 3
    zero = first["items"][0]
    assert (zero["id"], zero["on_hand"]) == (empty["id"], "0")
    if not projection:
        assert (zero["on_order"], zero["stock_locations"]) == ("0", [])

    next_row = (await query(owner_client, "skus", **search, offset=1))["items"][0]
    assert (next_row["id"], next_row["on_hand"]) == (fractional["id"], "2.0001")
    if projection:
        assert "stock_locations" not in next_row
        assert "average_unit_cost_zar" not in next_row
    else:
        assert next_row["on_order"] == "3.5"
        assert next_row["average_unit_cost_zar"] is None
        assert next_row["stock_locations"] == [
            {"location_id": bedfordview, "location_name": "Bedfordview", "on_hand": "1.125"},
            {"location_id": kramerville, "location_name": "Kramerville", "on_hand": "0.8751"},
        ]
    descending = await query(
        owner_client,
        "skus",
        **projection,
        q=search["q"],
        sort={"field": "on_hand", "direction": "desc"},
        filters=[{"field": "is_sellable", "operator": "eq", "value": True}],
        limit=2,
    )
    assert [row["id"] for row in descending["items"]] == [large["id"], fractional["id"]]
    assert [row["on_hand"] for row in descending["items"]] == ["11", "2.0001"]
    ordinary = await query(owner_client, "skus", q="WORKSPACE-STOCK-FRACTIONAL", **projection)
    assert ordinary["items"] == [next_row]
    stock_filtered = await query(
        owner_client,
        "skus",
        **projection,
        q=search["q"],
        filters=[{"field": "on_hand", "operator": "gte", "value": "2.0001"}],
    )
    assert {row["id"] for row in stock_filtered["items"]} == {fractional["id"], large["id"]}


@pytest.mark.parametrize("projection", [{}, {"projection": "catalogue"}])
async def test_catalogue_stock_scope_and_bulk_revisions(owner_client, async_db, projection):
    own = await _sku(owner_client, "WORKSPACE-STOCK-SCOPE-OWN")
    other = Team(name="Catalogue stock other organisation", slug="catalogue-stock-other-org")
    async_db.add(other)
    await async_db.flush()
    foreign_sku = Sku(
        team_id=other.id,
        our_ref="WORKSPACE-STOCK-SCOPE-FOREIGN",
        our_barcode="WORKSPACE-STOCK-SCOPE-FOREIGN",
        name="Foreign catalogue SKU",
        design="Foreign design",
        fabric="Foreign fabric",
    )
    foreign_location = Location(
        team_id=other.id, name="Foreign warehouse", type=LocationType.WAREHOUSE
    )
    async_db.add_all([foreign_sku, foreign_location])
    await async_db.flush()
    async_db.add_all(
        [
            LocationStock(
                team_id=other.id, sku_id=foreign_sku.id, location_id=foreign_location.id, on_hand=88
            ),
            SkuStock(team_id=other.id, sku_id=foreign_sku.id, on_order=99),
        ]
    )
    await async_db.flush()

    assert foreign_sku.id not in await LocationStockCRUD(async_db).on_hand_locations_by_sku_id()
    assert foreign_sku.id not in await LocationStockCRUD(async_db).catalogue_on_hand()
    assert await on_order_by_sku_id(async_db, [foreign_sku.id]) == {}
    selected = await query(
        owner_client, "skus", q="WORKSPACE-STOCK-SCOPE", sort={"field": "on_hand"}, **projection
    )
    assert [(row["id"], row["on_hand"]) for row in selected["items"]] == [(own["id"], "0")]
    if not projection:
        row = selected["items"][0]
        assert (row["on_order"], row["stock_locations"]) == ("0", [])
    assert selected["selection_ids"] == [own["id"]]

    explicit = await prepare(
        owner_client, "skus", action="archive", ids=[own["id"]], revisions=selected["revisions"]
    )
    assert explicit["eligible_count"] == 1
    frozen = await prepare(
        owner_client, "skus", action="archive", selection_token=selected["selection_token"]
    )
    assert frozen["eligible_count"] == 1
    assert (await execute(owner_client, frozen, "skus"))["succeeded"] == [own["id"]]
    past = await query(
        owner_client, "skus", q="WORKSPACE-STOCK-SCOPE", lifecycle="archived", **projection
    )
    assert [(row["id"], row["on_hand"]) for row in past["items"]] == [(own["id"], "0")]


async def test_compact_catalogue_page_wire_size_fields_and_frozen_revisions(
    owner_client, async_db, async_engine
):
    skus = [
        Sku(
            our_ref=f"SMALL-PAGE-{i:02}",
            our_barcode=f"SMALL-BAR-{i:02}",
            name=f"Catalogue chair {i:02}",
            design=f"Chair {i:02}",
            fabric="Linen",
            retail_ex_vat=Decimal("1000.00"),
            photo_storage_key=f"chair-{i}.jpg",
        )
        for i in range(25)
    ]
    async_db.add_all(skus)
    await async_db.flush()
    location = uuid.UUID(await _location_id_by_name(owner_client, "Kramerville"))
    async_db.add_all(
        LocationStock(
            sku_id=sku.id, location_id=location, on_hand=3, unit_cost_zar=Decimal("52.30")
        )
        for sku in skus
    )
    await async_db.flush()
    path = "/api/v1/record-workspaces/skus/query"
    payload = {"q": "SMALL-PAGE-", "sort": {"field": "name"}}
    statements = []

    def count_queries(_conn, _cursor, statement, *_):
        statements.append(statement)

    event.listen(async_engine.sync_engine, "before_cursor_execute", count_queries)
    try:
        full = await owner_client.post(path, json=payload)
        full_queries = len(statements)
        statements.clear()
        compact = await owner_client.post(path, json={**payload, "projection": "catalogue"})
    finally:
        event.remove(async_engine.sync_engine, "before_cursor_execute", count_queries)
    assert full.status_code == compact.status_code == 200
    before, after = full.json(), compact.json()
    assert len(before["items"]) == len(after["items"]) == 25
    fields = {
        "id",
        "name",
        "our_ref",
        "category",
        "subcategory",
        "preferred_supplier_name",
        "is_kit",
        "retail_inc_vat",
        "on_hand",
        "photo_version",
    }
    assert after["items"] == [{key: row[key] for key in fields} for row in before["items"]]
    assert all(row["photo_version"] for row in after["items"])
    for key in (
        "total",
        "counts",
        "revisions",
        "selection_ids",
        "selection_count",
        "bulk_available",
    ):
        assert after[key] == before[key]
    assert len(compact.content) < len(full.content) / 2
    assert len(statements) < full_queries

    # An edit invisible on this screen still invalidates both kinds of compact-page selection.
    first = after["items"][0]["id"]
    skus[0].fabric = "Velvet"
    await async_db.flush()
    for selection in (
        {"ids": [first], "revisions": after["revisions"]},
        {"selection_token": after["selection_token"], "excluded_ids": after["selection_ids"][1:]},
    ):
        result = await prepare(owner_client, "skus", action="archive", **selection)
        assert result["blocked"][0]["id"] == first
        assert "changed since selection" in result["blocked"][0]["reason"]

    print(
        f"25 catalogue rows: {len(full.content)} -> {len(compact.content)} bytes; "
        f"{full_queries} -> {len(statements)} SQL statements"
    )
