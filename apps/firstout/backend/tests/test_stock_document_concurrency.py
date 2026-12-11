"""Concurrent document submissions against disposable PostgreSQL."""

from __future__ import annotations

import asyncio
from collections.abc import AsyncIterator
from decimal import Decimal
from uuid import UUID

import pytest
from fastapi import Request
from f0rge_db.organisation import apply_tenant_context, tenant_id_ctx
from httpx import ASGITransport, AsyncClient
from sqlalchemy import func, select, text, update
from sqlalchemy.ext.asyncio import (
    AsyncConnection,
    AsyncSession,
    async_sessionmaker,
    create_async_engine,
)

from app.database import Base, TenantSession, get_db
from app.main import app
from app.models.inventory import SkuStock
from app.models.journal import JournalDocumentType, JournalEntry
from app.models.purchase_order import PoLine, PurchaseOrder, PurchaseOrderStatus
from app.models.team import Team
from app.models.unit_cost_audit import UnitCostAudit
from app.models.user import User
from app.services.chart_of_accounts import ChartOfAccountsSeedService
from app.services.locations import LocationSeedService
from app.services.roles import RoleSeedService
from app.services.users import BootstrapService
from tests.conftest import OWNER_EMAIL, _link_test_staff, signed_clerk_token


@pytest.fixture
async def race_database(second_postgres_url):
    # The race needs independent commits. Drop the dedicated synthetic database
    # after each case instead of sharing the suite's rollback-only fixture.
    engine = create_async_engine(second_postgres_url)
    try:
        async with engine.begin() as conn:
            await conn.execute(text("CREATE EXTENSION IF NOT EXISTS citext"))
            await conn.execute(text("CREATE EXTENSION IF NOT EXISTS pg_trgm"))
            await conn.run_sync(Base.metadata.create_all)
        yield engine
    finally:
        await engine.dispose()


async def _prepare_document(client: AsyncClient, session: AsyncSession, kind, sku_id, location_id):
    detail_path = f"/api/v1/{kind}"
    if kind == "purchase-orders":
        supplier = await client.post("/api/v1/suppliers", json={"name": "W4 Supplier"})
        assert supplier.status_code == 201, supplier.text
        po = await client.post(
            detail_path,
            json={
                "supplier_id": supplier.json()["id"],
                "lines": [{"sku_id": sku_id, "qty": 2, "factory_unit_amount": "100"}],
            },
        )
        assert po.status_code == 201, po.text
        document_id = UUID(po.json()["id"])
        # Start from a landed order. Leave another order's worth on order so the
        # on-order validation alone cannot stop a duplicate receipt.
        await session.execute(
            update(PurchaseOrder)
            .where(PurchaseOrder.id == document_id)
            .values(status=PurchaseOrderStatus.LANDED)
        )
        await session.execute(
            update(PoLine).where(PoLine.po_id == document_id).values(unit_cost_zar=100)
        )
        session.add(SkuStock(sku_id=UUID(sku_id), on_order=4))
        await session.commit()
        return (
            document_id,
            "/api/v1/receive",
            {
                "purchase_order_id": str(document_id),
                "location_id": location_id,
            },
        )

    payload = {"location_id": location_id}
    if kind == "adjustments":
        payload["reason"] = "opening"
    created = await client.post(detail_path, json=payload)
    assert created.status_code == 201, created.text
    document = created.json()
    detail_path = f"{detail_path}/{document['id']}"
    if kind == "adjustments":
        line = await client.post(
            f"{detail_path}/lines",
            json={"sku_id": sku_id, "qty_delta": 2, "unit_cost_zar": "100"},
        )
        assert line.status_code == 201, line.text
    else:
        line = await client.patch(
            f"{detail_path}/lines/{document['lines'][0]['id']}", json={"counted_qty": 7}
        )
        assert line.status_code == 200, line.text
    return UUID(document["id"]), f"{detail_path}/complete", None


async def _wait_until_blocked(observer: AsyncConnection, blocker_pid: int, request_task):
    blocked = text(
        "SELECT EXISTS (SELECT 1 FROM pg_stat_activity WHERE :blocker = ANY(pg_blocking_pids(pid)))"
    )
    async with asyncio.timeout(10):
        while not request_task.done():
            if await observer.scalar(blocked, {"blocker": blocker_pid}):
                return
            await asyncio.sleep(0.01)
    pytest.fail("The second request finished before the first transaction committed")


@pytest.mark.parametrize(
    ("kind", "status", "conflict", "source", "competing_action"),
    [
        ("purchase-orders", "received", "Purchase order already received", "receive", "receive"),
        ("adjustments", "completed", "Adjustment is not a draft", "adjustment", "complete"),
        ("adjustments", "completed", "Adjustment is not a draft", "adjustment", "cancel"),
        ("adjustments", "completed", "Adjustment is not a draft", "adjustment", "edit"),
        ("stocktakes", "completed", "Stocktake is not in progress", "stocktake", "complete"),
        ("stocktakes", "completed", "Stocktake is not in progress", "stocktake", "cancel"),
        ("stocktakes", "completed", "Stocktake is not in progress", "stocktake", "edit"),
    ],
)
async def test_concurrent_stock_document_transition_applies_once(
    race_database, monkeypatch, kind, status, conflict, source, competing_action
):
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

            async with engine.connect() as winner_conn, engine.connect() as observer:

                async def request_db(request: Request) -> AsyncIterator[AsyncSession]:
                    if request.headers.get("x-w4-hold-transaction"):
                        async with maker(
                            bind=winner_conn, join_transaction_mode="create_savepoint"
                        ) as session:
                            yield session
                    else:
                        async with maker() as session:
                            yield session

                monkeypatch.setitem(app.dependency_overrides, get_db, request_db)
                owner = await setup.scalar(select(User).where(User.email == OWNER_EMAIL))
                team = await _link_test_staff(setup, owner)
                token = signed_clerk_token(
                    owner.clerk_user_id, org_id=team.clerk_org_id, org_slug=team.slug
                )
                await setup.commit()
                async with AsyncClient(
                    transport=ASGITransport(app=app),
                    base_url="http://test",
                    headers={"Authorization": f"Bearer {token}"},
                ) as client:
                    assert (await client.get("/api/v1/auth/me")).status_code == 200
                    locations = await client.get("/api/v1/locations")
                    assert locations.status_code == 200, locations.text
                    location_id = locations.json()[0]["id"]
                    sku = await client.post(
                        "/api/v1/skus",
                        json={
                            "our_ref": "W4-SKU",
                            "our_barcode": "W4-BC",
                            "name": "W4 Stock",
                            "design": "W4 Design",
                            "fabric": "W4 Fabric",
                            "opening_location_id": location_id,
                            "opening_qty": 5,
                            "opening_unit_cost_zar": "100",
                        },
                    )
                    assert sku.status_code == 201, sku.text
                    sku_id = sku.json()["id"]
                    document_id, action, payload = await _prepare_document(
                        client, setup, kind, sku_id, location_id
                    )

                    # The request commits its savepoint. Keep the underlying
                    # transaction open until the overlapping request is waiting.
                    async with winner_conn.begin():
                        winner_pid = await winner_conn.scalar(text("SELECT pg_backend_pid()"))
                        first = await client.post(
                            action, json=payload, headers={"x-w4-hold-transaction": "1"}
                        )
                        assert first.status_code == 200, first.text
                        assert first.json()["status"] == status
                        if competing_action == "cancel":
                            request = client.post(action.removesuffix("/complete") + "/cancel")
                        elif competing_action == "edit":
                            detail = action.removesuffix("/complete")
                            line_id = first.json()["lines"][0]["id"]
                            change = (
                                {"counted_qty": None} if kind == "stocktakes" else {"qty_delta": 8}
                            )
                            request = client.patch(f"{detail}/lines/{line_id}", json=change)
                        else:
                            request = client.post(action, json=payload)
                        second_task = asyncio.create_task(request)
                        try:
                            await _wait_until_blocked(observer, winner_pid, second_task)
                        except BaseException:
                            second_task.cancel()
                            await asyncio.gather(second_task, return_exceptions=True)
                            raise

                    second = await asyncio.wait_for(second_task, 10)
                    assert (second.status_code, second.json().get("detail")) == (409, conflict)
                    inv = await client.get("/api/v1/inventory")
                    assert inv.status_code == 200, inv.text
                    stock = next(row for row in inv.json() if row["sku_id"] == sku_id)
                    assert Decimal(stock["on_hand"]) == 7
                    assert Decimal(stock["on_order"]) == (2 if kind == "purchase-orders" else 0)

            async with maker() as check:
                assert (
                    await check.scalar(
                        select(func.count())
                        .select_from(UnitCostAudit)
                        .where(UnitCostAudit.sku_id == UUID(sku_id), UnitCostAudit.source == source)
                    )
                    == 1
                )
                if kind == "adjustments":
                    assert (
                        await check.scalar(
                            select(func.count())
                            .select_from(JournalEntry)
                            .where(
                                JournalEntry.document_id == document_id,
                                JournalEntry.document_type == JournalDocumentType.STOCK_ADJUSTMENT,
                            )
                        )
                        == 1
                    )
        finally:
            tenant_id_ctx.reset(tenant_token)
