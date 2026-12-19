"""Sale hold time setting (till_hold_hours), spec #979 / ticket #982."""

from __future__ import annotations

from httpx import AsyncClient

from tests.conftest import authenticate_as


async def test_books_cannot_change_till_hold_hours(async_client: AsyncClient) -> None:
    async_client.cookies.clear()
    async_client.headers.pop("Authorization", None)
    assert (await authenticate_as(async_client, "books@example.com")).status_code == 200
    resp = await async_client.patch("/api/v1/settings", json={"till_hold_hours": 5})
    assert resp.status_code == 403
