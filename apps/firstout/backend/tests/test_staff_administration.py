from __future__ import annotations

import uuid
from contextlib import asynccontextmanager
from types import SimpleNamespace
from unittest.mock import AsyncMock

import pytest
from sqlalchemy import delete, select, update

from app.config import settings
from app.crud.user import TeamCRUD
from app.dependencies.tenant_signup import get_clerk_api
from app.main import app
from app.models.role import Role, RolePermission
from app.models.membership import Membership
from app.models.team import Team
from app.models.tenant_onboarding import TenantInvitation
from app.models.user import User
from app.permissions import SALES_ORDERS, SALES_QUOTES, USERS_MANAGE
from app.services.tenant_signup import TenantSignupService
from f0rge_core.exceptions import ExternalServiceError
from f0rge_db.crud import unit_of_work
from f0rge_db.organisation import tenant_id_ctx
from tests.conftest import authenticate_as, create_test_staff, OWNER_EMAIL
from tests.test_tenant_signup import profile

_CAPACITY = "/api/v1/organisations/current/staff-capacity"
_INVITATIONS = "/api/v1/organisations/current/invitations"


@pytest.mark.parametrize(
    "change",
    [
        "label",
        "permissions",
        "snapshot mismatch",
        "legacy",
        "reissue accepted during delivery",
        "inviter disabled",
        "inviter narrowed",
        "revoked",
    ],
)
async def test_staff_invitation_acceptance_uses_current_approval(
    owner_client, async_db, monkeypatch, change
):
    roles_path = "/api/v1/roles"
    manager_role = (
        await owner_client.post(
            roles_path,
            json={
                "name": "Invite supervisor",
                "permissions": [USERS_MANAGE, SALES_QUOTES],
            },
        )
    ).json()
    target_role = (
        await owner_client.post(
            roles_path,
            json={
                "name": "Invite quote staff",
                "permissions": [SALES_QUOTES],
            },
        )
    ).json()
    manager = await create_test_staff(
        owner_client, email="invite-supervisor@example.com", role=manager_role["slug"]
    )
    monkeypatch.setattr(settings, "clerk_secret_key", "fixture-key")
    remote = SimpleNamespace(
        members=AsyncMock(return_value=[]),
        memberships_for_user=AsyncMock(),
        organisation=AsyncMock(return_value={"max_allowed_memberships": 12}),
        invitations=AsyncMock(return_value=[]),
        invite=AsyncMock(return_value={"id": "orginv_fixture"}),
        revoke_invitation=AsyncMock(),
    )
    monkeypatch.setitem(app.dependency_overrides, get_clerk_api, lambda: remote)
    assert (await authenticate_as(owner_client, manager["email"])).status_code == 200
    body = {"email": "invite-candidate@example.com", "role": target_role["slug"]}
    legacy_approval = change in {"legacy", "reissue accepted during delivery"}
    if legacy_approval:
        legacy = TenantInvitation(
            **body, invited_by_user_id=uuid.UUID(manager["id"]), clerk_invitation_id="orginv_legacy"
        )
        async_db.add(legacy)
        async with unit_of_work(async_db):
            pass
        invite_id = str(legacy.id)
    else:
        issued = await owner_client.post(_INVITATIONS, json=body)
        assert issued.status_code == 201, issued.text
        invite_id = issued.json()["id"]
    assert (await authenticate_as(owner_client, OWNER_EMAIL)).status_code == 200
    team_id = tenant_id_ctx.get()
    team = await async_db.get(Team, team_id)
    org_id = team.clerk_org_id

    @asynccontextmanager
    async def scoped_fixture(requested_team_id):
        assert requested_team_id == team_id
        yield async_db

    monkeypatch.setattr("app.database.tenant_session", scoped_fixture)
    target_path = f"{roles_path}/{target_role['id']}"
    if change == "snapshot mismatch":
        async with unit_of_work(async_db):
            await async_db.execute(
                delete(RolePermission).where(RolePermission.role_id == uuid.UUID(target_role["id"]))
            )
    elif change == "label":
        response = await owner_client.patch(
            target_path, json={"name": "Quote desk", "permissions": [SALES_QUOTES]}
        )
    elif change == "permissions":
        response = await owner_client.patch(target_path, json={"permissions": [SALES_ORDERS]})
    elif change == "inviter disabled":
        response = await owner_client.patch(
            f"/api/v1/users/{manager['id']}", json={"is_disabled": True}
        )
    elif change == "inviter narrowed":
        response = await owner_client.patch(
            f"{roles_path}/{manager_role['id']}", json={"permissions": [USERS_MANAGE]}
        )
    elif change == "revoked":
        response = await owner_client.delete(f"{_INVITATIONS}/{invite_id}")
    if not legacy_approval and change != "snapshot mismatch":
        assert response.status_code == (204 if change == "revoked" else 200), response.text

    async def accept(marker, email=body["email"]):
        remote.memberships_for_user.return_value = [
            {
                "organization": {"id": org_id},
                "public_metadata": {"firstout_invitation_id": marker},
            }
        ]
        await TenantSignupService(async_db, remote).reconcile_invitations(
            "user_invite_candidate",
            profile("user_invite_candidate", email),
        )
        return await async_db.execute(
            select(Membership.role)
            .join(User, User.id == Membership.user_id)
            .where(
                User.clerk_user_id == "user_invite_candidate",
                Membership.team_id == team_id,
            )
        )

    assert (await accept(invite_id)).scalar_one_or_none() == (
        target_role["slug"] if change == "label" else None
    )
    directory = (await owner_client.get(_INVITATIONS)).json()
    assert directory[0]["status"] == ("accepted" if change == "label" else "revoked")
    if change == "permissions":
        remote.invitations.return_value = [
            {
                "id": "orginv_fixture",
                "public_metadata": {"firstout_invitation_id": invite_id},
            }
        ]
        fresh = await owner_client.post(_INVITATIONS, json=body)
        assert fresh.status_code == 201, fresh.text
        assert fresh.json()["id"] != invite_id
        remote.revoke_invitation.assert_awaited_once()
        assert (await accept(invite_id)).scalar_one_or_none() is None
        assert (await accept(fresh.json()["id"])).scalar_one() == target_role["slug"]
    elif legacy_approval:
        remote.organisation.return_value = {"max_allowed_memberships": 12}
        remote.members.return_value = [
            {"public_metadata": {"firstout_invitation_id": invite_id}},
            *({"id": f"orgmem_{index}"} for index in range(11)),
        ]
        assert (await owner_client.get(_CAPACITY)).json()["member_count"] == 12
        if change == "reissue accepted during delivery":
            # Let the recipient finish signing in after fresh approval commits.
            @asynccontextmanager
            async def accept_after_first_commit(db):
                async with unit_of_work(db):
                    yield
                monkeypatch.setattr("app.services.tenant_signup.unit_of_work", unit_of_work)
                assert (await accept(invite_id)).scalar_one() == target_role["slug"]

            monkeypatch.setattr(
                "app.services.tenant_signup.unit_of_work", accept_after_first_commit
            )
        fresh = await owner_client.post(_INVITATIONS, json=body)
        assert fresh.status_code == 201, fresh.text
        assert fresh.json()["id"] != invite_id
        if change == "reissue accepted during delivery":
            assert fresh.json()["status"] == "accepted"
            remote.invite.assert_not_awaited()
            return
        assert fresh.json()["delivery_confirmed"] is True
        assert (await owner_client.get(_CAPACITY)).json()["pending_count"] == 0
        remote.invite.assert_not_awaited()
        assert (await accept(invite_id, "different@example.com")).scalar_one_or_none() is None
        assert (await accept(invite_id)).scalar_one() == target_role["slug"]
        assert (await accept(invite_id)).scalar_one() == target_role["slug"]


@pytest.mark.parametrize("operation", ["assign", "enable", "invite"])
async def test_staff_delegation_uses_current_permission_ceiling(
    owner_client, monkeypatch, operation
):
    for name, keys in {
        "Quote supervisors": [USERS_MANAGE, SALES_QUOTES],
        "Quote staff": [SALES_QUOTES],
        "Order staff": [SALES_ORDERS],
    }.items():
        assert (
            await owner_client.post("/api/v1/roles", json={"name": name, "permissions": keys})
        ).status_code == 201
    await create_test_staff(owner_client, email="supervisor@example.com", role="quote-supervisors")
    member = await create_test_staff(owner_client, email="member@example.com", role="quote-staff")
    orders = await create_test_staff(owner_client, email="orders@example.com", role="order-staff")
    member_path = f"/api/v1/users/{member['id']}"
    orders_path = f"/api/v1/users/{orders['id']}"
    assert (await owner_client.patch(orders_path, json={"is_disabled": True})).status_code == 200
    monkeypatch.setattr(settings, "clerk_secret_key", "fixture-key")
    provider = SimpleNamespace(
        members=AsyncMock(return_value=[]),
        organisation=AsyncMock(return_value={"max_allowed_memberships": 12}),
        invite=AsyncMock(return_value={"id": "orginv_delegation_fixture"}),
    )
    monkeypatch.setitem(app.dependency_overrides, get_clerk_api, lambda: provider)
    assert (await authenticate_as(owner_client, "supervisor@example.com")).status_code == 200

    if operation == "assign":
        denied = await owner_client.patch(member_path, json={"role": "order-staff"})
    elif operation == "enable":
        denied = await owner_client.patch(orders_path, json={"is_disabled": False})
    else:
        denied = await owner_client.post(
            _INVITATIONS, json={"email": "orders-invite@example.com", "role": "order-staff"}
        )
    assert denied.status_code == 403
    provider.invite.assert_not_awaited()
    staff = {row["id"]: row for row in (await owner_client.get("/api/v1/users")).json()}
    assert staff[member["id"]]["role"] == "quote-staff"
    assert staff[orders["id"]]["is_disabled"] is True
    assert (await owner_client.get(_INVITATIONS)).json() == []

    allowed = await owner_client.patch(member_path, json={"role": "quote-supervisors"})
    assert allowed.status_code == 200 and allowed.json()["role"] == "quote-supervisors"
    allowed = await owner_client.post(
        _INVITATIONS, json={"email": "quotes-invite@example.com", "role": "quote-staff"}
    )
    assert allowed.status_code == 201, allowed.text
    assert allowed.json()["role"] == "quote-staff"

    profile = await owner_client.patch("/api/v1/profile", json={"role": "quote-staff"})
    assert profile.status_code == 422
    assert (await owner_client.get("/api/v1/auth/me")).json()["role"] == "quote-supervisors"


async def test_delegated_directory_invite_capacity_retry_and_owner_protections(
    owner_client, async_db, monkeypatch
):
    owner_id = (await owner_client.get("/api/v1/auth/me")).json()["id"]
    role = Role(name="Staff administration fixture", slug="staff-administration-fixture")
    async_db.add(role)
    await async_db.flush()
    async_db.add(RolePermission(role_id=role.id, key=USERS_MANAGE))
    assistant_slug = "staff-assistant-fixture"
    async_db.add(Role(name="Staff assistant fixture", slug=assistant_slug))
    manager = await create_test_staff(
        owner_client, email="manager@example.com", role=role.slug, display_name="Manager"
    )
    regular = await create_test_staff(owner_client, email="ordinary-staff@example.com", role="till")
    async with unit_of_work(async_db):
        pass
    monkeypatch.setattr(settings, "tenant_signup_enabled", False)
    monkeypatch.setattr(settings, "clerk_secret_key", "fixture-key")
    remote = SimpleNamespace(
        members=AsyncMock(return_value=[{"id": f"orgmem_{index}"} for index in range(10)]),
        organisation=AsyncMock(return_value={"max_allowed_memberships": 11}),
        invite=AsyncMock(
            side_effect=[
                ExternalServiceError("Clerk temporarily unavailable"),
                {"id": "orginv_fixture"},
            ]
        ),
        revoke_invitation=AsyncMock(),
    )
    monkeypatch.setitem(app.dependency_overrides, get_clerk_api, lambda: remote)
    assert (await authenticate_as(owner_client, regular["email"])).status_code == 200
    assert (await owner_client.get(_CAPACITY)).status_code == 403
    assert (await owner_client.get(_INVITATIONS)).status_code == 403

    assert (await authenticate_as(owner_client, manager["email"])).status_code == 200
    assert (await owner_client.get("/api/v1/users")).status_code == 200
    capacity = (await owner_client.get(_CAPACITY)).json()
    assert set(capacity) == {"active_count", "member_count", "pending_count", "max_members"}
    assert capacity["active_count"] < capacity["member_count"] == 10
    assert capacity["pending_count"] == 0
    assert capacity["max_members"] == 11

    assert (
        await owner_client.patch(f"/api/v1/users/{owner_id}", json={"is_disabled": True})
    ).status_code == 403
    assert (
        await owner_client.patch(f"/api/v1/users/{regular['id']}", json={"role": "owner"})
    ).status_code == 403
    assert (
        await owner_client.post(
            _INVITATIONS, json={"email": "new-owner@example.com", "role": "owner"}
        )
    ).status_code == 403
    assert (
        await owner_client.patch(f"/api/v1/users/{manager['id']}", json={"role": "till"})
    ).status_code == 409
    own_profile = await owner_client.patch(
        f"/api/v1/users/{manager['id']}", json={"display_name": "Staff Manager"}
    )
    assert own_profile.json()["display_name"] == "Staff Manager"
    assert own_profile.json()["can_edit_display_name"] is True

    invitation = {"email": "new-staff@example.com", "role": assistant_slug}
    assert (await owner_client.post(_INVITATIONS, json=invitation)).status_code == 502
    pending = (await owner_client.get(_INVITATIONS)).json()[0]
    assert pending["status"] == "pending" and pending["delivery_confirmed"] is False
    assert (await owner_client.get(_CAPACITY)).json()["pending_count"] == 1
    full = await owner_client.post(
        _INVITATIONS, json={"email": "other-staff@example.com", "role": assistant_slug}
    )
    assert full.status_code == 400 and "supports 11 staff" in full.json()["detail"]
    retried = await owner_client.post(_INVITATIONS, json=invitation)
    assert retried.status_code == 201
    assert retried.json()["delivery_confirmed"] is True and retried.json()["id"] == pending["id"]
    assert remote.invite.await_count == 2
    assert (await owner_client.delete(f"{_INVITATIONS}/{pending['id']}")).status_code == 204
    assert (await owner_client.get(_CAPACITY)).json()["pending_count"] == 0
    assert (await authenticate_as(owner_client, OWNER_EMAIL)).status_code == 200


@pytest.mark.parametrize("mutation", ["member grant", "owner invite", "owner revoke"])
async def test_owner_operations_recheck_permission_after_the_team_lock(
    owner_client, async_db, monkeypatch, mutation
):
    owner_id = (await owner_client.get("/api/v1/auth/me")).json()["id"]
    acting_owner = await create_test_staff(
        owner_client, email="acting-owner@example.com", role="owner"
    )
    manager = Role(name="Delegated managers", slug="delegated-managers")
    async_db.add(manager)
    await async_db.flush()
    async_db.add(RolePermission(role_id=manager.id, key=USERS_MANAGE))
    async with unit_of_work(async_db):
        pass

    monkeypatch.setattr(settings, "clerk_secret_key", "fixture-key")
    provider = SimpleNamespace(
        members=AsyncMock(return_value=[]),
        organisation=AsyncMock(return_value={"max_allowed_memberships": 10}),
        invite=AsyncMock(return_value={"id": "orginv_fixture"}),
        revoke_invitation=AsyncMock(),
    )
    monkeypatch.setitem(app.dependency_overrides, get_clerk_api, lambda: provider)

    request_data = {"email": "pending-owner@example.com", "role": "owner"}
    pending = None
    if mutation == "owner revoke":
        accepted = await owner_client.post(_INVITATIONS, json=request_data)
        assert accepted.status_code == 201
        pending = accepted.json()["id"]
        provider.invite.reset_mock()

    assert (await authenticate_as(owner_client, acting_owner["email"])).status_code == 200
    lock_current = TeamCRUD.lock_current

    async def lock_after_owner_role_changes(crud):
        # Simulate the change that committed while the request held a cached
        # owner identity and was waiting for the same team lock.
        await lock_current(crud)
        await crud.db.execute(
            update(User)
            .where(User.id == uuid.UUID(acting_owner["id"]))
            .values(role=manager.slug)
            .execution_options(synchronize_session=False)
        )

    monkeypatch.setattr(TeamCRUD, "lock_current", lock_after_owner_role_changes)
    if mutation == "member grant":
        response = await owner_client.patch(f"/api/v1/users/{owner_id}", json={"is_disabled": True})
    elif mutation == "owner invite":
        response = await owner_client.post(_INVITATIONS, json=request_data)
    else:
        response = await owner_client.delete(f"{_INVITATIONS}/{pending}")

    assert response.status_code == 403, response.text
    assert "Only an owner" in response.json()["detail"]
    provider.invite.assert_not_awaited()
    provider.revoke_invitation.assert_not_awaited()
