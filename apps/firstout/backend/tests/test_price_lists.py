"""Named price lists and customer price resolution."""

from __future__ import annotations

from decimal import Decimal
from uuid import uuid4

from httpx import AsyncClient

from tests.test_purchase_orders import _location_id_by_name
from tests.test_transfers import _receive_qty_at_location, complete_location_transfer


async def _stock_sku_at_bedford(
    async_client: AsyncClient,
    owner_client: AsyncClient,
    our_ref: str,
    qty: int = 3,
) -> tuple[str, str]:
    data = await _receive_qty_at_location(
        async_client,
        owner_client,
        qty=qty,
        location_name="Kramerville",
        our_ref=our_ref,
    )
    sku_id = data["sku"]["id"]
    await owner_client.patch(
        f"/api/v1/skus/{sku_id}",
        json={"retail_ex_vat": "1000.00", "wholesale_ex_vat": "800.00"},
    )
    kramerville_id = await _location_id_by_name(owner_client, "Kramerville")
    bedford_id = await _location_id_by_name(owner_client, "Bedfordview")
    await complete_location_transfer(
        owner_client,
        kramerville_id,
        bedford_id,
        sku_id,
        qty,
    )
    return sku_id, bedford_id


async def test_customer_price_list_id_unknown_404_valid_get(
    owner_client: AsyncClient,
) -> None:
    created = await owner_client.post(
        "/api/v1/customers",
        json={"name": "List Customer", "price_list_id": str(uuid4())},
    )
    assert created.status_code == 404

    price_list = await owner_client.post(
        "/api/v1/price-lists",
        json={"name": "Trade list"},
    )
    assert price_list.status_code == 201
    price_list_id = price_list.json()["id"]

    customer = await owner_client.post(
        "/api/v1/customers",
        json={
            "name": "Assigned Customer",
            "customer_type": "trade",
            "price_list_id": price_list_id,
        },
    )
    assert customer.status_code == 201
    customer_id = customer.json()["id"]

    fetched = await owner_client.get(f"/api/v1/customers/{customer_id}")
    assert fetched.status_code == 200
    assert fetched.json()["price_list_id"] == price_list_id


async def test_books_invoice_resolves_price_list(
    async_client: AsyncClient,
    owner_client: AsyncClient,
) -> None:
    sku_id, _bedford_id = await _stock_sku_at_bedford(async_client, owner_client, "PL-BOOKS")

    price_list = await owner_client.post(
        "/api/v1/price-lists",
        json={"name": "Books list"},
    )
    assert price_list.status_code == 201
    price_list_id = price_list.json()["id"]
    await owner_client.put(
        f"/api/v1/price-lists/{price_list_id}/items",
        json={"sku_id": sku_id, "unit_ex_vat": "900.00"},
    )

    customer = await owner_client.post(
        "/api/v1/customers",
        json={
            "name": "Books trade list",
            "customer_type": "trade",
            "price_list_id": price_list_id,
        },
    )
    assert customer.status_code == 201

    invoice = await owner_client.post(
        "/api/v1/invoices",
        json={
            "customer_id": customer.json()["id"],
            "issue_date": "2026-09-01",
            "lines": [{"description": "Listed", "qty": 1, "sku_id": sku_id}],
        },
    )
    assert invoice.status_code == 201
    assert Decimal(invoice.json()["lines"][0]["unit_ex_vat"]) == Decimal("900.00")


async def test_delete_preserves_assigned_price_list_until_explicitly_unassigned(
    owner_client: AsyncClient,
) -> None:
    created = await owner_client.post(
        "/api/v1/price-lists", json={"name": "Protected assigned list"}
    )
    assert created.status_code == 201
    price_list_id = created.json()["id"]
    customer = await owner_client.post(
        "/api/v1/customers",
        json={"name": "Protected list customer", "price_list_id": price_list_id},
    )
    assert customer.status_code == 201
    customer_id = customer.json()["id"]

    blocked = await owner_client.delete(f"/api/v1/price-lists/{price_list_id}")
    assert blocked.status_code == 409
    assert "archive it instead" in blocked.text
    assert (await owner_client.get(f"/api/v1/price-lists/{price_list_id}")).status_code == 200
    assert (await owner_client.get(f"/api/v1/customers/{customer_id}")).json()[
        "price_list_id"
    ] == price_list_id

    archived = await owner_client.patch(
        f"/api/v1/customers/{customer_id}/archive", json={"is_archived": True}
    )
    assert archived.status_code == 200
    assert (await owner_client.delete(f"/api/v1/price-lists/{price_list_id}")).status_code == 409

    unassigned = await owner_client.patch(
        f"/api/v1/customers/{customer_id}", json={"price_list_id": None}
    )
    assert unassigned.status_code == 200
    assert unassigned.json()["price_list_id"] is None
    deleted = await owner_client.delete(f"/api/v1/price-lists/{price_list_id}")
    assert deleted.status_code == 204
    assert (await owner_client.get(f"/api/v1/price-lists/{price_list_id}")).status_code == 404
