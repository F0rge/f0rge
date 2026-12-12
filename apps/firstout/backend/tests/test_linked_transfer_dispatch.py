"""Public transfers cannot move stock attached to a pick."""

from __future__ import annotations

import asyncio
from collections.abc import AsyncIterator
from uuid import UUID

import pytest
from fastapi import Request
from f0rge_db.organisation import apply_tenant_context, tenant_id_ctx
from httpx import ASGITransport, AsyncClient
from sqlalchemy import select, text, update
from sqlalchemy.ext.asyncio import AsyncSession, async_sessionmaker

from app.database import TenantSession, get_db
from app.main import app
from app.models.team import Team
from app.models.transfer import Transfer
from app.models.user import User
from app.services.chart_of_accounts import ChartOfAccountsSeedService
from app.services.locations import LocationSeedService
from app.services.roles import RoleSeedService
from app.services.users import BootstrapService
from tests.conftest import OWNER_EMAIL, _link_test_staff, signed_clerk_token
from tests.test_picks import _kit
from tests.test_purchase_orders import _location_id_by_name
from tests.test_sale_document_kit_stock import _balances, _document_pick, _open_sale
from tests.test_stock_document_concurrency import _wait_until_blocked, race_database  # noqa: F401


@pytest.mark.parametrize("kind", ["layby", "order"])
async def test_public_transfer_cannot_attach_or_dispatch_a_sold_pick(
    owner_client: AsyncClient, async_db: AsyncSession, kind: str
) -> None:
    showroom = await _location_id_by_name(owner_client, "Bedfordview")
    warehouse = await _location_id_by_name(owner_client, "Kramerville")
    kit = await _kit(
        owner_client,
        "LINKED-TRANSFER",
        table_location_id=showroom,
        table_qty=2,
        chair_location_id=showroom,
        chair_qty=8,
    )
    url, action, sale = await _open_sale(
        owner_client, kind, kit["parent"]["id"], showroom, held=False
    )
    pick = await _document_pick(owner_client, kind, sale)
    payload = {
        "from_location_id": showroom,
        "to_location_id": warehouse,
        "lines": [
            {"sku_id": kit["table"]["id"], "qty": 1},
            {"sku_id": kit["chairs"]["id"], "qty": 4},
        ],
    }
    draft = await owner_client.post("/api/v1/transfers", json=payload)
    assert draft.status_code == 201, draft.text
    transfer_id = draft.json()["id"]
    issued = await owner_client.post(f"{url}/{action}")
    assert issued.status_code == 200, issued.text
    # Seed a linked draft left by an earlier release or import. The normal issue
    # path expects no pending staging transfer when issuing a confirmed pick.
    await async_db.execute(
        update(Transfer).where(Transfer.id == UUID(transfer_id)).values(pick_id=UUID(pick["id"]))
    )
    await async_db.commit()

    created = await owner_client.post("/api/v1/transfers", json={**payload, "pick_id": pick["id"]})
    dispatched = await owner_client.post(f"/api/v1/transfers/{transfer_id}/dispatch")
    assert (created.status_code, dispatched.status_code) == (409, 409), (
        created.text,
        dispatched.text,
    )
    response = await owner_client.get(f"/api/v1/transfers/{transfer_id}")
    assert response.json()["status"] == "draft"
    transfers = await owner_client.get("/api/v1/transfers")
    assert [row["id"] for row in transfers.json() if row["pick_id"] == pick["id"]] == [transfer_id]
    assert await _balances(owner_client, kit, showroom) == (0, 1, 4)
    assert await _balances(owner_client, kit, warehouse) == (0, 0, 0)


async def test_public_dispatch_rechecks_linkage_during_invoice_commit(
    race_database,  # noqa: F811 - imported pytest fixture
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    engine = race_database
    maker = async_sessionmaker(engine, expire_on_commit=False, sync_session_class=TenantSession)
    async with maker() as setup:
        await BootstrapService(setup).seed_if_empty()
        team_id = await setup.scalar(select(Team.id))
        tenant_token = tenant_id_ctx.set(team_id)
        try:
            await apply_tenant_context(setup, team_id)
            await RoleSeedService(setup).seed()
            await LocationSeedService(setup).seed_if_empty()
            chart = ChartOfAccountsSeedService(setup)
            await chart.seed_if_empty()
            await chart.ensure_opening_equity()
            owner = await setup.scalar(select(User).where(User.email == OWNER_EMAIL))
            team = await _link_test_staff(setup, owner)
            token = signed_clerk_token(
                owner.clerk_user_id, org_id=team.clerk_org_id, org_slug=team.slug
            )
            await setup.commit()

            async with engine.connect() as invoice_conn, engine.connect() as observer:

                async def request_db(request: Request) -> AsyncIterator[AsyncSession]:
                    if request.headers.get("x-hold-invoice-transaction"):
                        async with maker(
                            bind=invoice_conn, join_transaction_mode="create_savepoint"
                        ) as session:
                            yield session
                    else:
                        async with maker() as session:
                            yield session

                monkeypatch.setitem(app.dependency_overrides, get_db, request_db)
                async with AsyncClient(
                    transport=ASGITransport(app=app),
                    base_url="http://test",
                    headers={"Authorization": f"Bearer {token}"},
                ) as client:
                    showroom = await _location_id_by_name(client, "Bedfordview")
                    warehouse = await _location_id_by_name(client, "Kramerville")
                    kit = await _kit(
                        client,
                        "TRANSFER-RACE",
                        table_location_id=showroom,
                        table_qty=2,
                        chair_location_id=showroom,
                        chair_qty=8,
                    )
                    url, action, sale = await _open_sale(
                        client, "order", kit["parent"]["id"], showroom, held=False
                    )
                    pick = await _document_pick(client, "order", sale)
                    payload = {
                        "from_location_id": showroom,
                        "to_location_id": warehouse,
                        "lines": [
                            {"sku_id": kit["table"]["id"], "qty": 1},
                            {"sku_id": kit["chairs"]["id"], "qty": 4},
                        ],
                    }
                    draft = await client.post("/api/v1/transfers", json=payload)
                    assert draft.status_code == 201, draft.text
                    transfer_id = draft.json()["id"]

                    async with invoice_conn.begin():
                        invoice_pid = await invoice_conn.scalar(text("SELECT pg_backend_pid()"))
                        issued = await client.post(
                            f"{url}/{action}", headers={"x-hold-invoice-transaction": "1"}
                        )
                        assert issued.status_code == 200, issued.text
                        # Simulate linkage imported in the invoice transaction. Dispatch
                        # cannot decide from the old standalone version of the draft.
                        await invoice_conn.execute(
                            update(Transfer)
                            .where(Transfer.id == UUID(transfer_id))
                            .values(pick_id=UUID(pick["id"]))
                        )
                        dispatch = asyncio.create_task(
                            client.post(f"/api/v1/transfers/{transfer_id}/dispatch")
                        )
                        try:
                            await _wait_until_blocked(observer, invoice_pid, dispatch)
                        except BaseException:
                            dispatch.cancel()
                            await asyncio.gather(dispatch, return_exceptions=True)
                            raise

                    rejected = await asyncio.wait_for(dispatch, 10)
                    assert rejected.status_code == 409, rejected.text
                    assert await _balances(client, kit, showroom) == (0, 1, 4)
                    assert await _balances(client, kit, warehouse) == (0, 0, 0)
                    still_draft = await client.get(f"/api/v1/transfers/{transfer_id}")
                    assert still_draft.json()["status"] == "draft"
        finally:
            tenant_id_ctx.reset(tenant_token)


async def test_cancel_legacy_pick_draft_then_retry_through_staging(
    owner_client: AsyncClient, async_db: AsyncSession
) -> None:
    showroom = await _location_id_by_name(owner_client, "Bedfordview")
    warehouse = await _location_id_by_name(owner_client, "Kramerville")
    kit = await _kit(
        owner_client,
        "LEGACY-PICK-DRAFT",
        table_location_id=warehouse,
        chair_location_id=showroom,
        chair_qty=8,
    )
    _, _, sale = await _open_sale(owner_client, "layby", kit["parent"]["id"], showroom, held=False)
    pick = await _document_pick(owner_client, "layby", sale)
    draft = await owner_client.post(
        "/api/v1/transfers",
        json={
            "from_location_id": showroom,
            "to_location_id": warehouse,
            "lines": [{"sku_id": kit["chairs"]["id"], "qty": 4}],
        },
    )
    assert draft.status_code == 201, draft.text
    transfer_id = draft.json()["id"]
    await async_db.execute(
        update(Transfer).where(Transfer.id == UUID(transfer_id)).values(pick_id=UUID(pick["id"]))
    )
    await async_db.commit()

    rejected = await owner_client.post(f"/api/v1/transfers/{transfer_id}/dispatch")
    assert rejected.status_code == 409, rejected.text
    cancelled = await owner_client.post(f"/api/v1/transfers/{transfer_id}/cancel")
    assert cancelled.status_code == 200, cancelled.text
    assert cancelled.json()["status"] == "cancelled"

    staged = await owner_client.post(
        f"/api/v1/picks/{pick['id']}/complete", json={"staging_location_id": warehouse}
    )
    assert staged.status_code == 200, staged.text
    assert staged.json()["status"] == "picking"
    transfers = await owner_client.get("/api/v1/transfers")
    assert sorted(row["status"] for row in transfers.json() if row["pick_id"] == pick["id"]) == [
        "cancelled",
        "in_transit",
    ]
    assert await _balances(owner_client, kit, showroom) == (0, 0, 4)
    assert await _balances(owner_client, kit, warehouse) == (0, 1, 0)
