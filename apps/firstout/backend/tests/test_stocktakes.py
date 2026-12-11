"""S2 stocktake by location."""

from __future__ import annotations

from tests.conftest import authenticate_as, create_test_staff

from httpx import AsyncClient

import pytest

from tests.catalogue_lists import ensure_categories


@pytest.fixture(autouse=True)
async def _managed_categories(async_db) -> None:
    # SKU writes resolve category names to existing categories only.
    await ensure_categories(async_db, "Sofas", "Dining")


def _sku_payload(suffix: str, **overrides: object) -> dict:
    body: dict = {
        "our_ref": f"STK-{suffix}-REF",
        "our_barcode": f"STK-{suffix}-BAR",
        "name": f"Stocktake {suffix}",
        "design": f"Stocktake {suffix} design",
        "fabric": f"Stocktake {suffix} fabric",
    }
    body.update(overrides)
    return body


async def _kramerville_id(client: AsyncClient) -> str:
    resp = await client.get("/api/v1/locations")
    assert resp.status_code == 200
    for loc in resp.json():
        if loc["name"] == "Kramerville":
            return loc["id"]
    raise AssertionError("Kramerville not found")


async def _location_on_hand(
    client: AsyncClient,
    sku_id: str,
    location_id: str,
) -> int:
    inv = await client.get("/api/v1/inventory")
    assert inv.status_code == 200
    row = next(item for item in inv.json() if item["sku_id"] == sku_id)
    loc = next(item for item in row["locations"] if item["location_id"] == location_id)
    return loc["on_hand"]


async def _create_sku_with_opening(
    client: AsyncClient,
    suffix: str,
    location_id: str,
    qty: int = 5,
    **overrides: object,
) -> dict:
    resp = await client.post(
        "/api/v1/skus",
        json=_sku_payload(
            suffix,
            opening_location_id=location_id,
            opening_qty=qty,
            opening_unit_cost_zar="100.00",
            **overrides,
        ),
    )
    assert resp.status_code == 201
    return resp.json()


def _line_for_sku(body: dict, sku_id: str) -> dict:
    return next(line for line in body["lines"] if line["sku_id"] == sku_id)


async def test_start_stocktake_snapshots_opening_on_hand(owner_client: AsyncClient) -> None:
    location_id = await _kramerville_id(owner_client)
    sku = await _create_sku_with_opening(owner_client, "SNAP", location_id, qty=5)

    started = await owner_client.post("/api/v1/stocktakes", json={"location_id": location_id})
    assert started.status_code == 201
    body = started.json()
    assert body["location_id"] == location_id
    assert body["status"] == "in_progress"
    line = _line_for_sku(body, sku["id"])
    assert line["expected_qty"] == 5
    assert line["our_ref"] == sku["our_ref"]
    assert line["counted_qty"] is None
    assert line["variance"] is None


async def test_complete_adjusts_on_hand_and_releases_lock(owner_client: AsyncClient) -> None:
    location_id = await _kramerville_id(owner_client)
    sku = await _create_sku_with_opening(owner_client, "DONE", location_id, qty=5)

    started = await owner_client.post("/api/v1/stocktakes", json={"location_id": location_id})
    assert started.status_code == 201
    stocktake_id = started.json()["id"]
    line = _line_for_sku(started.json(), sku["id"])

    patched = await owner_client.patch(
        f"/api/v1/stocktakes/{stocktake_id}/lines/{line['id']}",
        json={"counted_qty": 3},
    )
    assert patched.status_code == 200
    assert patched.json()["sku_id"] == sku["id"]
    assert patched.json()["variance"] == -2

    completed = await owner_client.post(f"/api/v1/stocktakes/{stocktake_id}/complete")
    assert completed.status_code == 200
    assert completed.json()["status"] == "completed"
    assert await _location_on_hand(owner_client, sku["id"], location_id) == 3

    second = await owner_client.post("/api/v1/stocktakes", json={"location_id": location_id})
    assert second.status_code == 201
    assert second.json()["status"] == "in_progress"


async def test_complete_skips_cleared_count_and_applies_zero(owner_client: AsyncClient) -> None:
    location_id = await _kramerville_id(owner_client)
    cleared_sku = await _create_sku_with_opening(owner_client, "CLEAR", location_id, qty=5)
    zero_sku = await _create_sku_with_opening(owner_client, "ZERO", location_id, qty=4)

    started = await owner_client.post("/api/v1/stocktakes", json={"location_id": location_id})
    assert started.status_code == 201
    path = f"/api/v1/stocktakes/{started.json()['id']}"
    cleared_line = _line_for_sku(started.json(), cleared_sku["id"])
    zero_line = _line_for_sku(started.json(), zero_sku["id"])
    cleared_path = f"{path}/lines/{cleared_line['id']}"

    counted = await owner_client.patch(cleared_path, json={"counted_qty": 2})
    assert counted.status_code == 200
    assert counted.json()["counted_qty"] == 2
    for invalid in ({}, {"counted_qty": -1}):
        response = await owner_client.patch(cleared_path, json=invalid)
        assert response.status_code == 422

    cleared = await owner_client.patch(cleared_path, json={"counted_qty": None})
    assert cleared.status_code == 200, cleared.text
    assert cleared.json()["counted_qty"] is None
    assert cleared.json()["variance"] is None

    reloaded = await owner_client.get(path)
    assert reloaded.status_code == 200
    assert _line_for_sku(reloaded.json(), cleared_sku["id"])["counted_qty"] is None

    zero = await owner_client.patch(f"{path}/lines/{zero_line['id']}", json={"counted_qty": 0})
    assert zero.status_code == 200
    assert zero.json()["counted_qty"] == 0
    completed = await owner_client.post(f"{path}/complete")
    assert completed.status_code == 200
    assert completed.json()["status"] == "completed"
    assert await _location_on_hand(owner_client, cleared_sku["id"], location_id) == 5
    zero_stock = await owner_client.get(f"/api/v1/skus/{zero_sku['id']}/overview")
    assert zero_stock.status_code == 200
    assert zero_stock.json()["stock"]["on_hand"] == 0

    closed = await owner_client.patch(f"{path}/lines/{zero_line['id']}", json={"counted_qty": None})
    assert closed.status_code == 409


async def test_second_start_while_in_progress_returns_409(owner_client: AsyncClient) -> None:
    location_id = await _kramerville_id(owner_client)
    await _create_sku_with_opening(owner_client, "LOCK", location_id, qty=2)

    first = await owner_client.post("/api/v1/stocktakes", json={"location_id": location_id})
    assert first.status_code == 201

    second = await owner_client.post("/api/v1/stocktakes", json={"location_id": location_id})
    assert second.status_code == 409
    assert second.json()["detail"] == "Location is locked for stocktake"


async def test_transfer_from_locked_location_returns_409(owner_client: AsyncClient) -> None:
    from_loc = await owner_client.post(
        "/api/v1/locations",
        json={"name": "STK Lock From", "type": "warehouse"},
    )
    to_loc = await owner_client.post(
        "/api/v1/locations",
        json={"name": "STK Lock To", "type": "warehouse"},
    )
    assert from_loc.status_code == 201
    assert to_loc.status_code == 201
    from_id = from_loc.json()["id"]
    to_id = to_loc.json()["id"]

    sku = await _create_sku_with_opening(owner_client, "XFER", from_id, qty=4)
    started = await owner_client.post("/api/v1/stocktakes", json={"location_id": from_id})
    assert started.status_code == 201

    draft = await owner_client.post(
        "/api/v1/transfers",
        json={
            "from_location_id": from_id,
            "to_location_id": to_id,
            "lines": [{"sku_id": sku["id"], "qty": 1}],
        },
    )
    assert draft.status_code == 201
    transfer = await owner_client.post(f"/api/v1/transfers/{draft.json()['id']}/dispatch")
    assert transfer.status_code == 409
    assert transfer.json()["detail"] == "Location is locked for stocktake"


async def test_lookup_by_our_barcode_returns_line(owner_client: AsyncClient) -> None:
    location_id = await _kramerville_id(owner_client)
    sku = await _create_sku_with_opening(owner_client, "BAR", location_id, qty=1)

    started = await owner_client.post("/api/v1/stocktakes", json={"location_id": location_id})
    assert started.status_code == 201
    stocktake_id = started.json()["id"]
    expected_line = _line_for_sku(started.json(), sku["id"])

    lookup = await owner_client.post(
        f"/api/v1/stocktakes/{stocktake_id}/lookup",
        json={"barcode": sku["our_barcode"]},
    )
    assert lookup.status_code == 200
    body = lookup.json()
    assert body["id"] == expected_line["id"]
    assert body["sku_id"] == sku["id"]
    assert body["our_barcode"] == sku["our_barcode"]
    assert "category" in body


async def test_till_role_cannot_start_stocktake(
    async_client: AsyncClient,
    owner_client: AsyncClient,
) -> None:
    location_id = await _kramerville_id(owner_client)
    await create_test_staff(
        owner_client,
        **{
            "email": "till-stocktakes@example.com",
            "password": "till-password",
            "role": "till",
        },
    )

    async_client.cookies.clear()
    async_client.headers.pop("Authorization", None)
    login_resp = await authenticate_as(async_client, "till-stocktakes@example.com")
    assert login_resp.status_code == 200

    started = await async_client.post("/api/v1/stocktakes", json={"location_id": location_id})
    assert started.status_code == 403


async def test_cancel_unlocks_without_changing_qty(owner_client: AsyncClient) -> None:
    location_id = await _kramerville_id(owner_client)
    sku = await _create_sku_with_opening(owner_client, "CAN", location_id, qty=6)

    started = await owner_client.post("/api/v1/stocktakes", json={"location_id": location_id})
    assert started.status_code == 201
    stocktake_id = started.json()["id"]
    line = _line_for_sku(started.json(), sku["id"])

    patched = await owner_client.patch(
        f"/api/v1/stocktakes/{stocktake_id}/lines/{line['id']}",
        json={"counted_qty": 1},
    )
    assert patched.status_code == 200

    cancelled = await owner_client.post(f"/api/v1/stocktakes/{stocktake_id}/cancel")
    assert cancelled.status_code == 200
    assert cancelled.json()["status"] == "cancelled"
    assert await _location_on_hand(owner_client, sku["id"], location_id) == 6

    second = await owner_client.post("/api/v1/stocktakes", json={"location_id": location_id})
    assert second.status_code == 201


async def test_category_stocktake_counts_and_posts_only_matching_skus(
    owner_client: AsyncClient,
) -> None:
    location_id = await _kramerville_id(owner_client)
    sofa = await _create_sku_with_opening(
        owner_client, "SOFA", location_id, qty=4, category="Sofas"
    )
    dining = await _create_sku_with_opening(
        owner_client, "DINE", location_id, qty=7, category="Dining"
    )
    uncategorised = await _create_sku_with_opening(owner_client, "NONE", location_id, qty=2)

    missing = await owner_client.post(
        "/api/v1/stocktakes",
        json={"location_id": location_id, "category": "Chairs"},
    )
    assert missing.status_code == 409
    assert missing.json()["detail"] == "No SKUs in that category"

    started = await owner_client.post(
        "/api/v1/stocktakes",
        json={"location_id": location_id, "category": "sofas"},
    )
    assert started.status_code == 201
    body = started.json()
    assert body["category"] == "sofas"
    assert body["status"] == "in_progress"
    sku_ids = {line["sku_id"] for line in body["lines"]}
    assert sofa["id"] in sku_ids
    assert dining["id"] not in sku_ids
    assert uncategorised["id"] not in sku_ids
    assert all((line["category"] or "").strip().lower() == "sofas" for line in body["lines"])

    locked = await owner_client.post(
        "/api/v1/stocktakes",
        json={"location_id": location_id, "category": "Dining"},
    )
    assert locked.status_code == 409
    assert locked.json()["detail"] == "Location is locked for stocktake"

    absent = await owner_client.post(
        f"/api/v1/stocktakes/{body['id']}/lookup",
        json={"barcode": dining["our_barcode"]},
    )
    assert absent.status_code == 404

    line = _line_for_sku(body, sofa["id"])
    patched = await owner_client.patch(
        f"/api/v1/stocktakes/{body['id']}/lines/{line['id']}",
        json={"counted_qty": 1},
    )
    assert patched.status_code == 200

    completed = await owner_client.post(f"/api/v1/stocktakes/{body['id']}/complete")
    assert completed.status_code == 200
    assert completed.json()["category"] == "sofas"
    completed_ids = {entry["sku_id"] for entry in completed.json()["lines"]}
    assert sofa["id"] in completed_ids
    assert dining["id"] not in completed_ids
    assert await _location_on_hand(owner_client, sofa["id"], location_id) == 1
    assert await _location_on_hand(owner_client, dining["id"], location_id) == 7
    assert await _location_on_hand(owner_client, uncategorised["id"], location_id) == 2
