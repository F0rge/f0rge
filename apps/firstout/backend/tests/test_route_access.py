"""Who may call each API route, and how it answers when there is nothing to find.

Every route is checked rather than a sample.

``route_access.txt`` pins the permissions of each built-in role, then the access rule of every
operation: the permission keys of which a caller needs one, ``staff`` (any signed-in colleague)
or ``other`` (public, Clerk-only, customer portal and machine routes, which have their own
tests). A changed line is a changed access rule.
"""

from __future__ import annotations

import datetime
import re
import uuid
from pathlib import Path

import pytest
import sqlalchemy as sa

from app.main import app
from app.middleware.auth import get_current_user_id
from app.models.role import Role
from app.permissions import ROLE_PRESETS
from app.services.mcp_routes import api_routes
from tests.conftest import authenticate_as, create_test_staff

# These need a logo, an account or showroom, a storefront connection, or a call to Clerk.
NEEDS_MORE_THAN_AN_OWNER = {
    "/api/v1/settings/logo",
    "/api/v1/bank-imports/statement-balance",
    "/api/v1/till/basket",
    "/api/v1/till/held-sales",
    "/api/v1/till/reservations",
    "/api/v1/storefront/orders",
    "/api/v1/organisations/current/staff-capacity",
}
PINNED = Path(__file__).with_name("route_access.txt")


def _calls(dependant):
    for child in dependant.dependencies:
        yield child.call
        yield from _calls(child)


def _access(route) -> str:
    calls = list(_calls(route.dependant))
    guards = {" ".join(call.permissions) for call in calls if hasattr(call, "permissions")}
    assert len(guards) <= 1, route.path
    return guards.pop() if guards else "staff" if get_current_user_id in calls else "other"


ROUTES = sorted(
    (route.path, method, _access(route)) for route in api_routes(app) for method in route.methods
)


async def _statuses(client, wanted, **request) -> dict[str, int]:
    """Call the wanted staff routes with an empty body and an unknown id in the path."""
    unknown = str(uuid.UUID(int=1))
    return {
        f"{method} {path}": (
            await client.request(method, re.sub(r"{\w+}", unknown, path), json={}, **request)
        ).status_code
        for path, method, access in ROUTES
        if access != "other" and wanted(path, method, access)
    }


@pytest.mark.no_db
def test_every_role_and_route_keeps_its_pinned_access_rule():
    roles = [f"role {slug}: {' '.join(sorted(keys))}" for slug, keys in ROLE_PRESETS.items()]
    routes = [f"{method} {path} {access}" for path, method, access in ROUTES]
    assert roles + routes == PINNED.read_text().splitlines()


async def test_every_staff_route_refuses_a_caller_without_a_session(async_client):
    statuses = await _statuses(async_client, lambda *_: True)
    assert len(statuses) > 250
    assert {route: code for route, code in statuses.items() if code != 401} == {}


async def test_every_guarded_route_refuses_staff_without_its_permission(async_client, async_db):
    staff = await create_test_staff(async_client, email="no-keys@example.com", role="buyer")
    role = await async_db.scalar(
        sa.select(Role).where(Role.slug == "buyer", Role.team_id == uuid.UUID(staff["team_id"]))
    )
    role.permissions.clear()
    await async_db.flush()
    assert (await authenticate_as(async_client, staff["email"])).json()["permissions"] == []
    statuses = await _statuses(async_client, lambda path, method, access: access != "staff")
    assert len(statuses) > 100
    assert {route: code for route, code in statuses.items() if code != 403} == {}


async def test_unknown_records_are_not_found_on_any_route(owner_client, async_db):
    await async_db.commit()  # Keep the sign-in when a refused request rolls back.
    statuses = await _statuses(owner_client, lambda path, method, access: "{" in path)
    assert list(statuses.values()).count(404) >= 125
    # 422: the empty body is refused first.
    assert {route: code for route, code in statuses.items() if code not in (404, 422)} == {
        "GET /api/v1/skus/{sku_id}/cost-audit": 200,
        "GET /api/v1/storefront/orders/{handoff_id}/refunds": 503,
        "POST /api/v1/storefront/orders/{handoff_id}/retry": 503,
    }


async def test_every_list_and_report_answers_for_an_empty_business(owner_client, async_db):
    await async_db.commit()
    today = datetime.date.today()
    query = {
        "q": "sofa",
        "direction": "in",
        "document_type": "invoice",
        "document_id": str(uuid.UUID(int=1)),
        "from": today.replace(day=1),
        "to": today,
        "as_of": today,
        "month": f"{today:%Y-%m}",
    }
    statuses = await _statuses(
        owner_client,
        lambda path, method, access: (
            method == "GET" and "{" not in path and path not in NEEDS_MORE_THAN_AN_OWNER
        ),
        params=query,
    )
    assert len(statuses) > 100
    assert {route: code for route, code in statuses.items() if code != 200} == {}
