"""S6 supplier bill tests."""

from __future__ import annotations

from httpx import AsyncClient


async def _create_supplier(owner_client: AsyncClient) -> str:
    resp = await owner_client.post(
        "/api/v1/suppliers",
        json={"name": "Bill Supplier", "default_currency": "USD"},
    )
    assert resp.status_code == 201
    return resp.json()["id"]


async def test_create_bill_posts_inventory_and_ap(owner_client: AsyncClient) -> None:
    supplier_id = await _create_supplier(owner_client)
    resp = await owner_client.post(
        "/api/v1/bills",
        json={
            "supplier_id": supplier_id,
            "supplier_ref": "FAC-88",
            "issue_date": "2026-09-01",
            "currency": "USD",
            "fx_to_zar": "18.00",
            "lines": [{"description": "Factory invoice", "qty": 1, "unit_amount": "100.00"}],
        },
    )
    assert resp.status_code == 201
    body = resp.json()
    assert body["bill_number"] == "BILL-0001"
    assert body["amount_foreign"] == "100.00"
    assert body["amount_zar"] == "1800.00"

    accounts = (await owner_client.get("/api/v1/accounts")).json()
    balances = {a["code"]: a["balance_zar"] for a in accounts}
    assert balances["1300"] == "1800.00"
    assert balances["2100"] == "-1800.00"
