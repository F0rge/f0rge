"""The staff account belongs to a single browser tab until an explicit handoff."""

from __future__ import annotations

import asyncio
from unittest.mock import AsyncMock
from uuid import uuid4

import pytest
from app.dependencies.tenant_signup import get_clerk_api
from app.main import app
from app.models.team import Team
from app.models.user import User
from app.services.staff_tab import (
    STAFF_TAB_HEADER,
    STAFF_TAB_STATUS_HEADER,
    StaffTabCredential,
    StaffTabService,
)
from sqlalchemy import delete, select
from sqlalchemy.ext.asyncio import async_sessionmaker

from tests.conftest import OWNER_EMAIL, signed_clerk_token

ROOT = "/api/v1/auth/staff-tab"
ME = "/api/v1/auth/me"

pytestmark = pytest.mark.asyncio


def headers(tab):
    return {STAFF_TAB_HEADER: str(tab)}


async def test_staff_tab_claim_and_takeover_with_same_clerk_session(owner_client, monkeypatch):
    first, second = uuid4(), uuid4()
    clerk = AsyncMock()
    clerk.session_active.return_value = True
    monkeypatch.setitem(app.dependency_overrides, get_clerk_api, lambda: clerk)
    assert (await owner_client.get(ME)).status_code == 200
    assert (await owner_client.post(ROOT, json={}, headers=headers(first))).status_code == 204
    assert (await owner_client.get(ME, headers=headers(first))).status_code == 200
    assert (await owner_client.post(ROOT, json={}, headers=headers(first))).status_code == 204
    assert (await owner_client.get(ME)).status_code == 428

    denied = await owner_client.post(ROOT, json={}, headers=headers(second))
    assert denied.status_code == 409
    assert denied.headers[STAFF_TAB_STATUS_HEADER] == "blocked"
    assert (await owner_client.get(ME, headers=headers(second))).status_code == 409
    assert (await owner_client.get(ME, headers=headers(first))).status_code == 200

    move = await owner_client.post(ROOT, json={"take_over": True}, headers=headers(second))
    assert move.status_code == 204
    assert (await owner_client.get(ME, headers=headers(first))).status_code == 409
    assert (await owner_client.get(ROOT, headers=headers(first))).status_code == 409
    assert (await owner_client.get(ROOT, headers=headers(second))).status_code == 204
    assert (await owner_client.get(ME, headers=headers(second))).status_code == 200


async def test_signing_out_is_owner_only_and_cannot_reclaim_old_session(owner_client):
    previous, active = uuid4(), uuid4()
    clerk = AsyncMock()
    clerk.session_active.return_value = True
    app.dependency_overrides[get_clerk_api] = lambda: clerk
    try:
        assert (
            await owner_client.post(ROOT, json={}, headers=headers(previous))
        ).status_code == 204
        assert (
            await owner_client.post(ROOT, json={"take_over": True}, headers=headers(active))
        ).status_code == 204

        assert (
            await owner_client.post(ROOT + "/sign-out", headers=headers(previous))
        ).status_code == 409
        clerk.revoke_session.assert_not_awaited()

        assert (
            await owner_client.post(ROOT + "/sign-out", headers=headers(active))
        ).status_code == 204
        user = await owner_client.test_db.scalar(select(User).where(User.email == OWNER_EMAIL))
        clerk.revoke_session.assert_awaited_once_with(f"sess_test_{user.clerk_user_id}")
        assert (await owner_client.get(ME)).status_code == 428
        assert (
            await owner_client.post(ROOT, json={"take_over": True}, headers=headers(active))
        ).status_code == 409

        team = await owner_client.test_db.get(Team, user.team_id)
        new_bearer = signed_clerk_token(
            user.clerk_user_id, org_id=team.clerk_org_id, org_slug=team.slug, sid="sess_new"
        )
        new_login = {**headers(active), "Authorization": "Bearer " + new_bearer}
        clerk.session_active.return_value = True
        assert (await owner_client.post(ROOT, json={}, headers=new_login)).status_code == 204
        clerk.session_active.assert_awaited_with("sess_new")
        clerk.session_active.return_value = False
        assert (
            await owner_client.post(ROOT, json={"take_over": True}, headers=headers(active))
        ).status_code == 409
        assert (await owner_client.get(ME, headers=new_login)).status_code == 200
        assert (await owner_client.get(ME, headers=headers(active))).status_code == 409
    finally:
        app.dependency_overrides.pop(get_clerk_api, None)


async def test_claim_requires_a_verified_staff_session_and_well_formed_tab(owner_client):
    assert (await owner_client.post(ROOT, json={})).status_code == 428
    malformed = {STAFF_TAB_HEADER: "invalid"}
    assert (await owner_client.post(ROOT, json={}, headers=malformed)).status_code == 428
    invalid_session = {**headers(uuid4()), "Authorization": "Bearer bad"}
    assert (await owner_client.post(ROOT, json={}, headers=invalid_session)).status_code == 401


async def test_two_first_claims_serialize_on_the_account_row(async_engine):
    maker = async_sessionmaker(async_engine, expire_on_commit=False)
    user_id = uuid4()
    async with maker.begin() as db:
        owner = await db.scalar(select(User).where(User.email == OWNER_EMAIL))
        db.add(
            User(
                id=user_id,
                team_id=owner.team_id,
                email=f"staff-tab-{user_id}@example.test",
                password_hash="fixture",
                role="owner",
            )
        )
    credentials = [
        StaffTabCredential.from_header(user_id, session_id, str(uuid4()))
        for session_id in ("sess_first", "sess_second")
    ]
    assert all(credential is not None for credential in credentials)
    clerk = AsyncMock()

    async def claim(credential):
        async with maker() as db:
            return await StaffTabService(db).claim(credential, clerk)

    try:
        results = await asyncio.gather(*(claim(credential) for credential in credentials))
        assert sorted(results) == [False, True]
        async with maker() as db:
            user = await db.get(User, user_id)
            active = credentials[results.index(True)]
            assert active.matches(user.staff_tab_session_id, user.staff_tab_digest)
        clerk.session_active.assert_not_awaited()
    finally:
        async with maker.begin() as db:
            await db.execute(delete(User).where(User.id == user_id))


async def test_takeover_from_another_clerk_session_requires_live_provider_session(owner_client):
    primary_tab, new_tab = uuid4(), uuid4()
    assert (await owner_client.post(ROOT, json={}, headers=headers(primary_tab))).status_code == 204
    user = await owner_client.test_db.scalar(select(User).where(User.email == OWNER_EMAIL))
    team = await owner_client.test_db.get(Team, user.team_id)
    other_bearer = signed_clerk_token(
        user.clerk_user_id, org_id=team.clerk_org_id, org_slug=team.slug, sid="sess_other_device"
    )
    other = {**headers(new_tab), "Authorization": "Bearer " + other_bearer}
    clerk = AsyncMock()
    clerk.session_active.return_value = True
    app.dependency_overrides[get_clerk_api] = lambda: clerk
    try:
        assert (await owner_client.post(ROOT, json={}, headers=other)).status_code == 409
        clerk.session_active.assert_not_awaited()
        clerk.session_active.return_value = False
        assert (
            await owner_client.post(ROOT, json={"take_over": True}, headers=other)
        ).status_code == 409
        assert (await owner_client.get(ME, headers=headers(primary_tab))).status_code == 200
        clerk.session_active.return_value = True
        assert (
            await owner_client.post(ROOT, json={"take_over": True}, headers=other)
        ).status_code == 204
        assert (await owner_client.get(ME, headers=other)).status_code == 200
        assert (await owner_client.get(ME, headers=headers(primary_tab))).status_code == 409
    finally:
        app.dependency_overrides.pop(get_clerk_api, None)
