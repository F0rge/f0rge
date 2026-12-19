"""S6 ledger chart of accounts tests."""

from __future__ import annotations


from httpx import AsyncClient


async def _account_balance(owner_client: AsyncClient, code: str) -> str:
    resp = await owner_client.get("/api/v1/accounts")
    assert resp.status_code == 200
    for account in resp.json():
        if account["code"] == code:
            return account["balance_zar"]
    raise AssertionError(f"Account {code} not found")


async def test_patch_account_name(owner_client: AsyncClient) -> None:
    accounts = (await owner_client.get("/api/v1/accounts")).json()
    bank = next(a for a in accounts if a["code"] == "1100")
    resp = await owner_client.patch(
        f"/api/v1/accounts/{bank['id']}",
        json={"name": "Main Bank"},
    )
    assert resp.status_code == 200
    assert resp.json()["name"] == "Main Bank"
