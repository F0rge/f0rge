"""HTTP staff authentication uses signed Clerk sessions only."""

from __future__ import annotations


from httpx import AsyncClient

from app.services.auth import JWT_COOKIE_NAME
from tests.conftest import OWNER_EMAIL, authenticate_as, create_test_staff


async def test_me_unauthenticated_returns_401(async_client: AsyncClient) -> None:
    assert (await async_client.get("/api/v1/auth/me")).status_code == 401


async def test_signed_clerk_me_returns_preserved_team_role_and_permissions(
    async_client: AsyncClient,
) -> None:
    response = await authenticate_as(async_client, OWNER_EMAIL)
    assert response.status_code == 200
    body = response.json()
    assert body["email"] == OWNER_EMAIL
    assert body["role"] == "owner"
    assert body["team"]["name"] == "Firstout" and body["team"]["id"]
    assert "default_location_id" in body
    assert {"users.manage", "till.sell"} <= set(body["permissions"])
    assert JWT_COOKIE_NAME not in response.cookies


async def test_logout_only_deletes_stale_cookie_and_clerk_signout_clears_bearer(
    owner_client: AsyncClient,
) -> None:
    owner_client.cookies.set(JWT_COOKIE_NAME, "stale-local-cookie")
    response = await owner_client.post("/api/v1/auth/logout")
    assert response.status_code == 204
    assert "Max-Age=0" in response.headers.get("set-cookie", "")
    # The local endpoint cannot invalidate an externally issued Clerk token.
    assert (await owner_client.get("/api/v1/auth/me")).status_code == 200
    owner_client.headers.pop("Authorization", None)
    assert (await owner_client.get("/api/v1/auth/me")).status_code == 401


async def test_disabled_member_cannot_use_a_signed_clerk_session(
    owner_client: AsyncClient,
) -> None:
    user = await create_test_staff(owner_client, email="disabled@example.com", role="buyer")
    disabled = await owner_client.patch(f"/api/v1/users/{user['id']}", json={"is_disabled": True})
    assert disabled.status_code == 200 and disabled.json()["is_disabled"] is True
    assert (await authenticate_as(owner_client, user["email"])).status_code == 401
