"""Marrow account binding for browser tabs that share a session cookie."""

from __future__ import annotations

import uuid

from httpx import AsyncClient, Response

from app.services.auth import JWT_COOKIE_NAME, create_access_token
from tests.helpers import signup_payload

_HEADER = "X-Marrow-Account"
_ME = "/api/v1/auth/me"
_ENTRIES = "/api/v1/entries"
_DATE = "2026-03-19"
_DAY = f"{_ENTRIES}/{_DATE}"


def _assert_changed(response: Response) -> None:
    assert response.status_code == 409
    assert response.json() == {"detail": "Account changed. Reload Marrow."}
    assert _HEADER not in response.headers
    assert "set-cookie" not in response.headers


async def test_stale_tab_cannot_read_or_change_a_second_accounts_day(
    authed_client: AsyncClient,
) -> None:
    client = authed_client
    first = await client.get(_ME)
    assert first.status_code == 200
    account_a = str(uuid.UUID(first.json()["user_id"]))
    assert first.headers[_HEADER] == account_a
    stale = {_HEADER: account_a}

    # Another tab changes the shared cookie. Auth routes must still let it resync.
    signup = await client.post(
        "/api/v1/auth/signup",
        json=signup_payload("second@example.com", "test-password-12"),
        headers={_HEADER: "stale"},
    )
    assert signup.status_code == 200
    account_b = str(uuid.UUID(signup.json()["user_id"]))
    assert account_a != account_b
    assert _HEADER not in signup.headers
    current = await client.get(_ME, headers=stale)
    assert current.status_code == 200
    assert current.headers[_HEADER] == account_b

    # Legacy clients may omit the header. The new client sends it on reads and writes.
    created = await client.post(
        _ENTRIES,
        json={"date": _DATE, "notes": "B only", "diet_risk": "", "supplements": "", "sick": False},
    )
    assert created.status_code == 201
    _assert_changed(await client.get(_DAY, headers=stale))
    _assert_changed(await client.put(_DAY, headers=stale, json={"notes": "A only"}))
    _assert_changed(
        await client.post(
            f"{_DAY}/meals/manual",
            headers=stale,
            json={"name": "A meal", "meal_time": f"{_DATE}T12:00:00Z"},
        )
    )
    _assert_changed(await client.delete(_DAY, headers=stale))
    good = await client.get(_DAY, headers={_HEADER: account_b})
    assert good.status_code == 200
    assert good.json()["notes"] == "B only"
    assert good.json()["photos"] == []
    assert _HEADER not in good.headers
    updated = await client.put(_DAY, headers={_HEADER: account_b}, json={"notes": "B updated"})
    assert updated.status_code == 200
    assert updated.json()["notes"] == "B updated"
    assert (await client.post("/api/v1/auth/logout", headers=stale)).status_code == 200
    assert JWT_COOKIE_NAME not in client.cookies


async def test_account_header_is_not_a_credential(async_client: AsyncClient) -> None:
    missing = uuid.uuid4()
    headers = {_HEADER: str(missing)}
    for path in (_ME, _ENTRIES):
        response = await async_client.get(path, headers=headers)
        assert response.status_code == 401
        assert _HEADER not in response.headers

    # A signed token still cannot identify an account that no longer exists.
    async_client.cookies.set(JWT_COOKIE_NAME, create_access_token(missing))
    failed_me = await async_client.get(_ME, headers=headers)
    assert failed_me.status_code == 401
    assert _HEADER not in failed_me.headers


async def test_guard_uses_the_same_bearer_precedence_as_auth(authed_client: AsyncClient) -> None:
    client = authed_client
    bearer = {"Authorization": f"Bearer {client.cookies[JWT_COOKIE_NAME]}"}
    account_a = (await client.get(_ME)).json()["user_id"]
    second = await client.post(
        "/api/v1/auth/signup",
        json=signup_payload("other@example.com", "test-password-12"),
    )
    assert second.status_code == 200
    account_b = second.json()["user_id"]
    assert (await client.get(_ME, headers=bearer)).headers[_HEADER] == account_a
    _assert_changed(await client.get(_ENTRIES, headers={**bearer, _HEADER: account_b}))
    matching = await client.get(_ENTRIES, headers={**bearer, _HEADER: account_a})
    assert matching.status_code == 200
    for value in ("", "malformed"):
        _assert_changed(await client.get(_ENTRIES, headers={_HEADER: value}))
    _assert_changed(
        await client.get(_ENTRIES, headers=[(_HEADER, account_b), (_HEADER, account_a)])
    )
