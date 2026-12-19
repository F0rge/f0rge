"""V2-S13 SKU preferred supplier, lead time, and computed last landed cost."""

from __future__ import annotations

from tests.conftest import authenticate_as, create_test_staff

import uuid

from httpx import AsyncClient


async def _create_sku(owner_client: AsyncClient, suffix: str) -> dict:
    resp = await owner_client.post(
        "/api/v1/skus",
        json={
            "our_ref": f"VEL-SUP-{suffix}",
            "our_barcode": f"BAR-SUP-{suffix}",
            "name": f"Supplier test {suffix}",
            "design": f"Design {suffix}",
            "fabric": f"Fabric {suffix}",
        },
    )
    assert resp.status_code == 201
    return resp.json()


async def _create_supplier(owner_client: AsyncClient, name: str) -> dict:
    resp = await owner_client.post("/api/v1/suppliers", json={"name": name})
    assert resp.status_code == 201
    return resp.json()


async def test_patch_unknown_preferred_supplier_returns_404(owner_client: AsyncClient) -> None:
    sku = await _create_sku(owner_client, "404")
    resp = await owner_client.patch(
        f"/api/v1/skus/{sku['id']}",
        json={"preferred_supplier_id": str(uuid.uuid4())},
    )
    assert resp.status_code == 404
    assert resp.json()["detail"] == "Supplier not found"


async def test_clear_supplier_fields_with_null(owner_client: AsyncClient) -> None:
    supplier = await _create_supplier(owner_client, "Clearable Supplier")
    sku = await _create_sku(owner_client, "CLEAR")

    set_resp = await owner_client.patch(
        f"/api/v1/skus/{sku['id']}",
        json={
            "preferred_supplier_id": supplier["id"],
            "lead_time_days": 14,
            "supplier_ref": "TEMP-REF",
        },
    )
    assert set_resp.status_code == 200

    clear_resp = await owner_client.patch(
        f"/api/v1/skus/{sku['id']}",
        json={
            "preferred_supplier_id": None,
            "lead_time_days": None,
            "supplier_ref": None,
        },
    )
    assert clear_resp.status_code == 200
    body = clear_resp.json()
    assert body["preferred_supplier_id"] is None
    assert body["preferred_supplier_name"] is None
    assert body["lead_time_days"] is None
    assert body["supplier_ref"] is None


async def test_warehouse_cannot_patch_supplier_fields(
    async_client: AsyncClient,
    owner_client: AsyncClient,
) -> None:
    supplier = await _create_supplier(owner_client, "Warehouse Block Supplier")
    sku = await _create_sku(owner_client, "WH")

    await create_test_staff(
        owner_client,
        **{
            "email": "warehouse-supplier@example.com",
            "password": "warehouse-password",
            "role": "warehouse",
        },
    )

    async_client.cookies.clear()
    async_client.headers.pop("Authorization", None)
    login_resp = await authenticate_as(async_client, "warehouse-supplier@example.com")
    assert login_resp.status_code == 200

    patch_resp = await async_client.patch(
        f"/api/v1/skus/{sku['id']}",
        json={
            "preferred_supplier_id": supplier["id"],
            "lead_time_days": 7,
        },
    )
    assert patch_resp.status_code == 403


async def test_unauthenticated_patch_returns_401(
    async_client: AsyncClient,
    owner_client: AsyncClient,
) -> None:
    sku = await _create_sku(owner_client, "UNAUTH")
    async_client.cookies.clear()
    async_client.headers.pop("Authorization", None)
    resp = await async_client.patch(
        f"/api/v1/skus/{sku['id']}",
        json={"lead_time_days": 10},
    )
    assert resp.status_code == 401
