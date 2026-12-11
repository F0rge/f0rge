"""Workspace matching and signed revisions share an authenticated PostgreSQL snapshot."""

from __future__ import annotations

import pytest
import sqlalchemy as sa
from httpx import ASGITransport, AsyncClient

from app import database
from app.main import app
from app.models.membership import Membership
from app.models.price_list import PriceList
from app.models.supplier import Supplier
from app.models.user import User
from f0rge_db.organisation import organisation_session
from tests.conftest import signed_clerk_token
from tests.test_tenant_database import rls_database_url, tenant_database  # noqa: F401

pytestmark = pytest.mark.no_db


async def test_concurrent_renames_keep_selection_at_query_time(tenant_database, monkeypatch):  # noqa: F811
    admin, runtime, maker, team, other = tenant_database
    monkeypatch.setattr(database, "engine", runtime)
    monkeypatch.setattr(database, "async_session_maker", maker)
    ids = {}
    resources = {"suppliers": Supplier, "price-lists": PriceList}
    async with organisation_session(maker, team) as db:
        user = User(
            team_id=team,
            clerk_user_id=f"user-workspace-{team.hex}",
            email=f"workspace-{team}@example.com",
            password_hash="fixture",
            role="owner",
        )
        db.add(user)
        await db.flush()
        db.add(Membership(user_id=user.id, team_id=team, role="owner", is_legacy_home=True))
        await db.commit()
    try:
        for tenant in (team, other):
            async with organisation_session(maker, tenant) as db:
                for resource, model in resources.items():
                    row = model(name="Before selection")
                    db.add(row)
                    await db.flush()
                    ids[tenant, resource] = row.id
                await db.commit()

        # Commit through another connection immediately after the first real resource SELECT.
        # The request still has to hydrate the page and sign its selection from the same snapshot.
        def rename_after_read(model, record_id):
            renamed = False

            def on_read(conn, cursor, statement, params, context, multiple):
                nonlocal renamed
                query = context.compiled.statement if context.compiled else None
                if renamed or not isinstance(query, sa.sql.Select):
                    return
                if model.__table__ not in query.get_final_froms():
                    return
                renamed = True
                assert (
                    conn.exec_driver_sql("SHOW transaction_isolation").scalar_one()
                    == "repeatable read"
                )
                assert conn.exec_driver_sql(
                    "SELECT current_setting('app.tenant_id')"
                ).scalar_one() == str(team)

                async def rename(_driver):
                    async with admin.begin() as writer:
                        await writer.execute(
                            sa.update(model).where(model.id == record_id).values(name="Renamed")
                        )

                conn.connection.dbapi_connection.run_async(rename)

            return on_read

        token = signed_clerk_token(
            f"user-workspace-{team.hex}",
            org_id=f"org-proof-{team.hex}",
            org_slug=f"proof-{team.hex}",
        )
        async with AsyncClient(
            transport=ASGITransport(app=app),
            base_url="http://test",
            headers={"Authorization": "Bearer " + token},
        ) as client:
            for resource in resources:
                path = f"/api/v1/record-workspaces/{resource}"
                after_read = rename_after_read(resources[resource], ids[team, resource])
                sa.event.listen(runtime.sync_engine, "after_cursor_execute", after_read)
                try:
                    result = await client.post(
                        path + "/query", json={"q": "Before", "include_items": False}
                    )
                finally:
                    sa.event.remove(runtime.sync_engine, "after_cursor_execute", after_read)
                assert result.status_code == 200, result.text
                page = result.json()
                assert [row["name"] for row in page["items"]] == ["Before selection"]
                assert page["selection_ids"] == [str(ids[team, resource])]
                checked = await client.post(
                    path + "/preflight",
                    json={"action": "archive", "selection_token": page["selection_token"]},
                )
                assert checked.status_code == 200, checked.text
                review = checked.json()
                assert review["eligible_count"] == 0
                assert (
                    review["blocked"][0]["reason"]
                    == "Record changed since selection; refresh and review again"
                )
    finally:
        async with admin.begin() as conn:
            for model in resources.values():
                await conn.execute(sa.delete(model).where(model.team_id.in_([team, other])))
