"""S6 ledger chart of accounts tests."""

from __future__ import annotations

from tests.conftest import authenticate_as, create_test_staff

from httpx import AsyncClient


async def _account_balance(owner_client: AsyncClient, code: str) -> str:
    resp = await owner_client.get("/api/v1/accounts")
    assert resp.status_code == 200
    for account in resp.json():
        if account["code"] == code:
            return account["balance_zar"]
    raise AssertionError(f"Account {code} not found")


async def test_till_cannot_create_account(
    async_client: AsyncClient,
    owner_client: AsyncClient,
) -> None:
    await create_test_staff(
        owner_client,
        **{
            "email": "till-ledger@example.com",
            "password": "till-password",
            "role": "till",
        },
    )

    async_client.cookies.clear()
    async_client.headers.pop("Authorization", None)
    login_resp = await authenticate_as(async_client, "till-ledger@example.com")
    assert login_resp.status_code == 200

    resp = await async_client.post(
        "/api/v1/accounts",
        json={"code": "9999", "name": "Extra", "type": "expense"},
    )
    assert resp.status_code == 403

    list_resp = await async_client.get("/api/v1/accounts")
    assert list_resp.status_code == 200


async def test_patch_account_name(owner_client: AsyncClient) -> None:
    accounts = (await owner_client.get("/api/v1/accounts")).json()
    bank = next(a for a in accounts if a["code"] == "1100")
    resp = await owner_client.patch(
        f"/api/v1/accounts/{bank['id']}",
        json={"name": "Main Bank"},
    )
    assert resp.status_code == 200
    assert resp.json()["name"] == "Main Bank"
