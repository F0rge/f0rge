"""#573 F1 carton_count (A) and virtual kit BOM (B)."""

from __future__ import annotations

from typing import Optional

from httpx import AsyncClient

from tests.test_purchase_orders import _create_till, _location_id_by_name
from tests.test_till import _inventory_on_hand


async def _sku(
    client: AsyncClient,
    our_ref: str,
    *,
    carton_count: int = 1,
    opening_location_id: Optional[str] = None,
    opening_qty: Optional[int] = None,
    opening_cost: Optional[str] = None,
    retail_ex_vat: Optional[str] = None,
) -> dict:
    payload: dict = {
        "our_ref": our_ref,
        "our_barcode": f"{our_ref}-BAR",
        "name": our_ref,
        "design": f"{our_ref} design",
        "fabric": f"{our_ref} fabric",
        "carton_count": carton_count,
    }
    if opening_location_id is not None:
        payload["opening_location_id"] = opening_location_id
        payload["opening_qty"] = opening_qty
        payload["opening_unit_cost_zar"] = opening_cost
    resp = await client.post("/api/v1/skus", json=payload)
    assert resp.status_code == 201, resp.text
    body = resp.json()
    if retail_ex_vat is not None:
        patch = await client.patch(
            f"/api/v1/skus/{body['id']}",
            json={"retail_ex_vat": retail_ex_vat},
        )
        assert patch.status_code == 200
        return patch.json()
    return body


async def test_bom_rejects_self_parent_and_duplicate_component(
    owner_client: AsyncClient,
) -> None:
    parent = await _sku(owner_client, "BOM-PARENT")
    component = await _sku(owner_client, "BOM-COMP")

    self_parent = await owner_client.put(
        f"/api/v1/skus/{parent['id']}/bom",
        json={"lines": [{"component_sku_id": parent["id"], "qty": 1}]},
    )
    assert self_parent.status_code == 400

    unknown = await owner_client.put(
        f"/api/v1/skus/{parent['id']}/bom",
        json={"lines": [{"component_sku_id": "00000000-0000-0000-0000-000000000099", "qty": 1}]},
    )
    assert unknown.status_code == 404

    dup = await owner_client.put(
        f"/api/v1/skus/{parent['id']}/bom",
        json={
            "lines": [
                {"component_sku_id": component["id"], "qty": 1},
                {"component_sku_id": component["id"], "qty": 2},
            ]
        },
    )
    assert dup.status_code == 400

    empty = await owner_client.get(f"/api/v1/skus/{parent['id']}/bom")
    assert empty.status_code == 200
    assert empty.json() == []


async def test_kit_till_consumes_components_one_parent_invoice_line(
    async_client: AsyncClient,
    owner_client: AsyncClient,
) -> None:
    bedford_id = await _location_id_by_name(owner_client, "Bedfordview")
    frame = await _sku(
        owner_client,
        "KIT-TILL-FRAME",
        opening_location_id=bedford_id,
        opening_qty=2,
        opening_cost="1000.00",
    )
    cushion = await _sku(
        owner_client,
        "KIT-TILL-CUSHION",
        opening_location_id=bedford_id,
        opening_qty=4,
        opening_cost="200.00",
    )
    parent = await _sku(owner_client, "KIT-TILL-PARENT", retail_ex_vat="4000.00")
    put = await owner_client.put(
        f"/api/v1/skus/{parent['id']}/bom",
        json={
            "lines": [
                {"component_sku_id": frame["id"], "qty": 1},
                {"component_sku_id": cushion["id"], "qty": 2},
            ]
        },
    )
    assert put.status_code == 200

    till = await _create_till(async_client, owner_client)
    sale = await till.post(
        "/api/v1/till/sales",
        json={
            "location_id": bedford_id,
            "lines": [{"sku_id": parent["id"], "qty": 1}],
            "tender": "cash",
        },
    )
    assert sale.status_code == 201
    body = sale.json()
    assert body["subtotal_ex_vat"] == "4000.00"
    assert len(body["lines"]) == 1
    assert body["lines"][0]["sku_id"] == parent["id"]
    assert body["lines"][0]["description"] == parent["name"]
    assert body["lines"][0]["qty"] == 1

    invoice = await owner_client.get(f"/api/v1/invoices/{body['invoice_id']}")
    assert invoice.status_code == 200
    assert len(invoice.json()["lines"]) == 1
    assert invoice.json()["lines"][0]["sku_id"] == parent["id"]

    assert await _inventory_on_hand(owner_client, frame["id"], bedford_id) == 1
    assert await _inventory_on_hand(owner_client, cushion["id"], bedford_id) == 2
    parent_inv = await owner_client.get("/api/v1/inventory")
    assert parent_inv.status_code == 200
    parent_row = next(
        (row for row in parent_inv.json() if row["sku_id"] == parent["id"]),
        None,
    )
    if parent_row is not None:
        locs = [loc for loc in parent_row["locations"] if loc["location_id"] == bedford_id]
        if locs:
            assert locs[0]["on_hand"] == 0


async def test_kit_till_short_component_returns_409(
    async_client: AsyncClient,
    owner_client: AsyncClient,
) -> None:
    bedford_id = await _location_id_by_name(owner_client, "Bedfordview")
    frame = await _sku(
        owner_client,
        "KIT-SHORT-FRAME",
        opening_location_id=bedford_id,
        opening_qty=1,
        opening_cost="1000.00",
    )
    cushion = await _sku(owner_client, "KIT-SHORT-CUSHION")
    parent = await _sku(owner_client, "KIT-SHORT-PARENT", retail_ex_vat="4000.00")
    put = await owner_client.put(
        f"/api/v1/skus/{parent['id']}/bom",
        json={
            "lines": [
                {"component_sku_id": frame["id"], "qty": 1},
                {"component_sku_id": cushion["id"], "qty": 1},
            ]
        },
    )
    assert put.status_code == 200

    till = await _create_till(async_client, owner_client)
    sale = await till.post(
        "/api/v1/till/sales",
        json={
            "location_id": bedford_id,
            "lines": [{"sku_id": parent["id"], "qty": 1}],
            "tender": "cash",
        },
    )
    assert sale.status_code == 409
    detail = sale.json()["detail"]
    assert detail["code"] == "kit_requires_pick"
    assert len(detail["kits"]) == 1
    block = detail["kits"][0]
    assert block["sku_id"] == parent["id"]
    assert block["sku_code"] == parent["our_ref"]
    assert block["sku_name"] == parent["name"]
    assert block["location_name"] == "Bedfordview"
    assert block["reason"] == "missing_parts"
    assert parent["name"] in block["message"]
    assert parent["our_ref"] in block["message"]
    assert "Bedfordview" in block["message"]
    assert detail["message"] == block["message"]

    invoices = await owner_client.get("/api/v1/invoices")
    assert invoices.status_code == 200
    assert invoices.json()["items"] == []
    assert invoices.json()["total"] == 0
    assert await _inventory_on_hand(owner_client, frame["id"], bedford_id) == 1
