"""Historical session settings never issue or extend a local login session."""

from __future__ import annotations

import time

import jwt
from httpx import AsyncClient

from tests.conftest import signed_clerk_token


async def test_local_ttl_cannot_extend_an_expired_signed_clerk_token(
    owner_client: AsyncClient,
) -> None:
    assert (
        await owner_client.patch("/api/v1/settings", json={"session_ttl_hours": 720})
    ).status_code == 400
    original = owner_client.headers["Authorization"].removeprefix("Bearer ")
    claims = jwt.decode(original, options={"verify_signature": False})
    now = int(time.time())
    expired = signed_clerk_token(
        claims["sub"],
        org_id=claims["o"]["id"],
        org_slug=claims["o"]["slg"],
        iat=now - 120,
        nbf=now - 120,
        exp=now - 60,
    )
    response = await owner_client.get(
        "/api/v1/auth/me", headers={"Authorization": "Bearer " + expired}
    )
    assert response.status_code == 401
    assert (await owner_client.get("/api/v1/auth/me")).status_code == 200
