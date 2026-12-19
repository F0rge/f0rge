"""S3 catalogue proformas API tests."""

from __future__ import annotations

from httpx import AsyncClient

from tests.pdf_fixture import MINIMAL_PDF


async def _create_supplier(client: AsyncClient, name: str = "Proforma Supplier") -> str:
    resp = await client.post("/api/v1/suppliers", json={"name": name})
    assert resp.status_code == 201
    return resp.json()["id"]


async def test_proforma_file_unauthenticated_returns_401(
    async_client: AsyncClient,
    owner_client: AsyncClient,
) -> None:
    supplier_id = await _create_supplier(owner_client, "Auth Supplier")
    create_resp = await owner_client.post(
        "/api/v1/proformas",
        data={
            "supplier_id": supplier_id,
            "invoice_number": "INV-AUTH",
            "invoice_date": "2026-02-01",
        },
        files={"file": ("invoice.pdf", MINIMAL_PDF, "application/pdf")},
    )
    assert create_resp.status_code == 201
    proforma_id = create_resp.json()["id"]

    async_client.cookies.clear()
    async_client.headers.pop("Authorization", None)
    unauth_resp = await async_client.get(f"/api/v1/proformas/{proforma_id}/file")
    assert unauth_resp.status_code == 401


async def test_list_and_get_proforma(owner_client: AsyncClient) -> None:
    supplier_id = await _create_supplier(owner_client, "List Supplier")
    create_resp = await owner_client.post(
        "/api/v1/proformas",
        data={
            "supplier_id": supplier_id,
            "invoice_number": "INV-LIST",
            "invoice_date": "2026-03-01",
        },
        files={"file": ("invoice.pdf", MINIMAL_PDF, "application/pdf")},
    )
    assert create_resp.status_code == 201
    proforma_id = create_resp.json()["id"]

    list_resp = await owner_client.get("/api/v1/proformas")
    assert list_resp.status_code == 200
    ids = {row["id"] for row in list_resp.json()}
    assert proforma_id in ids

    get_resp = await owner_client.get(f"/api/v1/proformas/{proforma_id}")
    assert get_resp.status_code == 200
    assert get_resp.json()["invoice_number"] == "INV-LIST"
