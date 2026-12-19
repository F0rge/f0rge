"""S3 catalogue suppliers API tests."""

from __future__ import annotations


from httpx import AsyncClient


async def test_create_supplier_defaults_currency_to_usd(owner_client: AsyncClient) -> None:
    resp = await owner_client.post(
        "/api/v1/suppliers",
        json={"name": "Acme Imports"},
    )
    assert resp.status_code == 201
    body = resp.json()
    assert body["name"] == "Acme Imports"
    assert body["default_currency"] == "USD"
