"""V2-S6 layby tests."""

from __future__ import annotations

import asyncio
import uuid
from decimal import Decimal
from typing import AsyncIterator

import pytest
import pytest_asyncio
from fastapi import Request
from httpx import ASGITransport, AsyncClient
from sqlalchemy import func, select, text
from sqlalchemy.ext.asyncio import AsyncEngine, async_sessionmaker, create_async_engine

from app.database import Base, TenantSession, get_db, tenant_id_ctx
from app.main import app
from app.models.location import Location
from app.models.sku import Sku
from app.models.tax_invoice import TaxInvoice
from app.models.unit_cost_audit import UnitCostAuditSource
from app.models.user import User
from app.services.chart_of_accounts import ChartOfAccountsSeedService
from app.services.locations import LocationSeedService
from app.services.roles import RoleSeedService
from app.services.stock_movements import StockMovementService
from app.services.users import BootstrapService
from tests.conftest import (
    OWNER_EMAIL,
    _link_test_staff,
    authenticate_as,
    create_test_staff,
    signed_clerk_token,
)
from tests.test_ledger_accounts import _account_balance
from tests.test_purchase_orders import _relogin_owner
from tests.test_till import _inventory_on_hand, _set_retail_price, _transfer_to_bedfordview
from tests.test_transfers import _receive_qty_at_location


async def _create_customer(owner_client: AsyncClient) -> str:
    resp = await owner_client.post(
        "/api/v1/customers",
        json={"name": "Layby Customer"},
    )
    assert resp.status_code == 201
    return resp.json()["id"]


async def _create_till_user(async_client: AsyncClient, owner_client: AsyncClient) -> AsyncClient:
    await _relogin_owner(owner_client)
    await create_test_staff(
        owner_client,
        **{
            "email": "till-s6-lb@example.com",
            "password": "till-password",
            "role": "till",
        },
    )

    async_client.cookies.clear()
    async_client.headers.pop("Authorization", None)
    login_resp = await authenticate_as(async_client, "till-s6-lb@example.com")
    assert login_resp.status_code == 200
    return async_client


async def _create_buyer_user(async_client: AsyncClient, owner_client: AsyncClient) -> AsyncClient:
    await _relogin_owner(owner_client)
    await create_test_staff(
        owner_client,
        **{
            "email": "buyer-s6-lb@example.com",
            "password": "buyer-password",
            "role": "buyer",
        },
    )

    async_client.cookies.clear()
    async_client.headers.pop("Authorization", None)
    login_resp = await authenticate_as(async_client, "buyer-s6-lb@example.com")
    assert login_resp.status_code == 200
    return async_client


async def _stocked_sku_at_bedford(
    async_client: AsyncClient,
    owner_client: AsyncClient,
    our_ref: str,
    qty: int = 2,
) -> tuple[str, str]:
    data = await _receive_qty_at_location(
        async_client,
        owner_client,
        qty=qty,
        location_name="Kramerville",
        our_ref=our_ref,
    )
    sku_id = data["sku"]["id"]
    await _set_retail_price(owner_client, sku_id, "1000.00")
    bedford_id = await _transfer_to_bedfordview(async_client, owner_client, sku_id, qty)
    return sku_id, bedford_id


def _layby_payload(
    customer_id: str,
    location_id: str,
    sku_id: str,
    *,
    hold_stock: bool = True,
    deposit: str = "500.00",
) -> dict:
    return {
        "customer_id": customer_id,
        "location_id": location_id,
        "due_date": "2026-12-01",
        "hold_stock": hold_stock,
        "deposit_amount": deposit,
        "tender": "cash",
        "lines": [{"sku_id": sku_id, "qty": 1}],
    }


async def test_create_hold_stock_decreases_on_hand_and_posts_deposit(
    async_client: AsyncClient,
    owner_client: AsyncClient,
) -> None:
    sku_id, bedford_id = await _stocked_sku_at_bedford(
        async_client,
        owner_client,
        "LB-HOLD",
    )
    customer_id = await _create_customer(owner_client)
    deposits_before = Decimal(await _account_balance(owner_client, "2300"))

    before = await _inventory_on_hand(owner_client, sku_id, bedford_id)
    assert before == 2

    till = await _create_till_user(async_client, owner_client)
    created = await till.post(
        "/api/v1/laybys",
        json=_layby_payload(customer_id, bedford_id, sku_id, deposit="500.00"),
    )
    assert created.status_code == 201
    body = created.json()
    assert body["status"] == "open"
    assert body["amount_paid"] == "500.00"
    assert body["total_inc_vat"] == "1150.00"
    assert body["balance"] == "650.00"

    after = await _inventory_on_hand(owner_client, sku_id, bedford_id)
    assert after == 1

    deposits_after = Decimal(await _account_balance(owner_client, "2300"))
    assert deposits_after == deposits_before - Decimal("500.00")


async def test_payment_to_ready_then_complete(
    async_client: AsyncClient,
    owner_client: AsyncClient,
) -> None:
    sku_id, bedford_id = await _stocked_sku_at_bedford(
        async_client,
        owner_client,
        "LB-COMPLETE",
    )
    customer_id = await _create_customer(owner_client)
    deposits_before = Decimal(await _account_balance(owner_client, "2300"))
    sales_before = Decimal(await _account_balance(owner_client, "4000"))
    vat_before = Decimal(await _account_balance(owner_client, "2200"))

    till = await _create_till_user(async_client, owner_client)
    created = await till.post(
        "/api/v1/laybys",
        json=_layby_payload(customer_id, bedford_id, sku_id, deposit="500.00"),
    )
    assert created.status_code == 201
    layby_id = created.json()["id"]

    paid = await till.post(
        f"/api/v1/laybys/{layby_id}/payments",
        json={"amount": "650.00", "tender": "card"},
    )
    assert paid.status_code == 201
    assert paid.json()["status"] == "ready"
    assert paid.json()["amount_paid"] == "1150.00"

    on_hand_before_complete = await _inventory_on_hand(owner_client, sku_id, bedford_id)
    assert on_hand_before_complete == 1

    completed = await till.post(f"/api/v1/laybys/{layby_id}/complete")
    assert completed.status_code == 200
    body = completed.json()
    assert body["status"] == "completed"
    assert body["invoice_id"] is not None
    events = await owner_client.get(
        "/api/v1/books-events",
        params={"document_type": "invoice", "document_id": body["invoice_id"]},
    )
    assert [row["action"] for row in events.json()] == ["created"]

    on_hand_after = await _inventory_on_hand(owner_client, sku_id, bedford_id)
    assert on_hand_after == 1

    deposits_after = Decimal(await _account_balance(owner_client, "2300"))
    assert deposits_after == deposits_before

    sales_after = Decimal(await _account_balance(owner_client, "4000"))
    vat_after = Decimal(await _account_balance(owner_client, "2200"))
    assert sales_after - sales_before == Decimal("-1000.00")
    assert vat_after - vat_before == Decimal("-150.00")


async def test_no_hold_stock_decrements_on_complete(
    async_client: AsyncClient,
    owner_client: AsyncClient,
) -> None:
    sku_id, bedford_id = await _stocked_sku_at_bedford(
        async_client,
        owner_client,
        "LB-NOHOLD",
    )
    customer_id = await _create_customer(owner_client)

    till = await _create_till_user(async_client, owner_client)
    created = await till.post(
        "/api/v1/laybys",
        json=_layby_payload(
            customer_id,
            bedford_id,
            sku_id,
            hold_stock=False,
            deposit="1150.00",
        ),
    )
    assert created.status_code == 201
    layby_id = created.json()["id"]
    assert created.json()["status"] == "ready"

    before = await _inventory_on_hand(owner_client, sku_id, bedford_id)
    assert before == 2

    completed = await till.post(f"/api/v1/laybys/{layby_id}/complete")
    assert completed.status_code == 200

    after = await _inventory_on_hand(owner_client, sku_id, bedford_id)
    assert after == 1


async def test_cancel_held_layby_restores_stock_and_reverses_deposits(
    async_client: AsyncClient,
    owner_client: AsyncClient,
) -> None:
    sku_id, bedford_id = await _stocked_sku_at_bedford(
        async_client,
        owner_client,
        "LB-CANCEL",
    )
    customer_id = await _create_customer(owner_client)
    deposits_before = Decimal(await _account_balance(owner_client, "2300"))

    till = await _create_till_user(async_client, owner_client)
    created = await till.post(
        "/api/v1/laybys",
        json=_layby_payload(customer_id, bedford_id, sku_id, deposit="500.00"),
    )
    assert created.status_code == 201
    layby_id = created.json()["id"]

    cancelled = await till.post(f"/api/v1/laybys/{layby_id}/cancel")
    assert cancelled.status_code == 200
    assert cancelled.json()["status"] == "cancelled"

    after = await _inventory_on_hand(owner_client, sku_id, bedford_id)
    assert after == 2

    deposits_after = Decimal(await _account_balance(owner_client, "2300"))
    assert deposits_after == deposits_before


async def test_buyer_forbidden_till_allowed(
    async_client: AsyncClient,
    owner_client: AsyncClient,
) -> None:
    sku_id, bedford_id = await _stocked_sku_at_bedford(
        async_client,
        owner_client,
        "LB-ROLE",
    )
    customer_id = await _create_customer(owner_client)
    payload = _layby_payload(customer_id, bedford_id, sku_id)

    buyer = await _create_buyer_user(async_client, owner_client)
    forbidden = await buyer.post("/api/v1/laybys", json=payload)
    assert forbidden.status_code == 403

    till = await _create_till_user(async_client, owner_client)
    allowed = await till.post("/api/v1/laybys", json=payload)
    assert allowed.status_code == 201


async def test_hold_blocked_during_stocktake(
    async_client: AsyncClient,
    owner_client: AsyncClient,
) -> None:
    sku_id, bedford_id = await _stocked_sku_at_bedford(
        async_client,
        owner_client,
        "LB-LOCK",
    )
    customer_id = await _create_customer(owner_client)

    started = await owner_client.post("/api/v1/stocktakes", json={"location_id": bedford_id})
    assert started.status_code == 201

    till = await _create_till_user(async_client, owner_client)
    created = await till.post(
        "/api/v1/laybys",
        json=_layby_payload(customer_id, bedford_id, sku_id),
    )
    assert created.status_code == 409
    assert created.json()["detail"] == "Location is locked for stocktake"


async def test_deposit_over_total_rejected_and_complete_while_open_conflicts(
    async_client: AsyncClient,
    owner_client: AsyncClient,
) -> None:
    sku_id, bedford_id = await _stocked_sku_at_bedford(
        async_client,
        owner_client,
        "LB-VALID",
    )
    customer_id = await _create_customer(owner_client)

    till = await _create_till_user(async_client, owner_client)
    over = await till.post(
        "/api/v1/laybys",
        json=_layby_payload(customer_id, bedford_id, sku_id, deposit="1200.00"),
    )
    assert over.status_code == 400
    assert over.json()["detail"] == "Deposit cannot exceed layby total"

    created = await till.post(
        "/api/v1/laybys",
        json=_layby_payload(customer_id, bedford_id, sku_id, deposit="500.00"),
    )
    assert created.status_code == 201
    layby_id = created.json()["id"]

    complete = await till.post(f"/api/v1/laybys/{layby_id}/complete")
    assert complete.status_code == 409
    assert complete.json()["detail"] == "Layby is not ready to complete"


@pytest_asyncio.fixture
async def concurrent_layby_engine(
    second_postgres_url: str,
) -> AsyncIterator[AsyncEngine]:
    # Real commits from independent sessions require a database outside the
    # usual shared SAVEPOINT fixture. This one is dropped after each case.
    engine = create_async_engine(second_postgres_url)
    tenant_token = tenant_id_ctx.set(None)
    try:
        async with engine.begin() as conn:
            await conn.execute(text("CREATE EXTENSION IF NOT EXISTS citext"))
            await conn.execute(text("CREATE EXTENSION IF NOT EXISTS pg_trgm"))
            await conn.run_sync(Base.metadata.create_all)
        yield engine
    finally:
        tenant_id_ctx.reset(tenant_token)
        await engine.dispose()


@pytest.mark.parametrize(
    ("action", "hold_stock", "deposit", "on_hand", "ledger", "error"),
    [
        ("payments", True, "500.00", 1, (1150, -1150, 0, 0), "Payment would exceed layby total"),
        ("complete", False, "1150.00", 1, (1150, 0, -1000, -150), "Layby is not ready to complete"),
        ("cancel", True, "500.00", 2, (0, 0, 0, 0), "Layby cannot be cancelled"),
    ],
)
async def test_concurrent_layby_mutations_post_once(
    concurrent_layby_engine, monkeypatch, action, hold_stock, deposit, on_hand, ledger, error
):
    maker = async_sessionmaker(
        concurrent_layby_engine, expire_on_commit=False, sync_session_class=TenantSession
    )
    async with maker() as setup:
        await BootstrapService(setup).seed_if_empty()
        owner = (await setup.scalars(select(User).where(User.email == OWNER_EMAIL))).one()
        tenant_id_ctx.set(owner.team_id)
        team = await _link_test_staff(setup, owner)
        await setup.commit()
        await RoleSeedService(setup).seed()
        await LocationSeedService(setup).seed_if_empty()
        await ChartOfAccountsSeedService(setup).seed_if_empty()

        location = (
            await setup.scalars(select(Location).where(Location.name == "Bedfordview"))
        ).one()
        sku = Sku(
            our_ref="LB-RACE",
            our_barcode="LB-RACE",
            name="Test chair",
            design="Test",
            fabric="Test",
            retail_ex_vat=Decimal(1000),
        )
        setup.add(sku)
        await setup.flush()
        await StockMovementService(setup).apply_incoming_qty(
            sku.id,
            location.id,
            Decimal(2),
            Decimal(200),
            owner.id,
            UnitCostAuditSource.ADJUSTMENT,
            "Layby concurrency fixture",
        )
        await setup.commit()
        sku_id, location_id = str(sku.id), str(location.id)
        token = signed_clerk_token(
            owner.clerk_user_id, org_id=team.clerk_org_id, org_slug=team.slug
        )

    async with concurrent_layby_engine.connect() as conn, maker() as observer:
        transaction = await conn.begin()
        first_pid = await conn.scalar(select(func.pg_backend_pid()))

        async def request_db(request: Request):
            # Keep the first request's real writes pending after its response
            # so the second request reaches PostgreSQL before they are visible.
            bind = (
                conn if request.headers.get("x-test-hold-transaction") else concurrent_layby_engine
            )
            async with maker(bind=bind) as session:
                yield session

        monkeypatch.setitem(app.dependency_overrides, get_db, request_db)
        async with AsyncClient(
            transport=ASGITransport(app=app),
            base_url="http://test",
            headers={"Authorization": f"Bearer {token}"},
        ) as client:
            customer_id = await _create_customer(client)
            created = await client.post(
                "/api/v1/laybys",
                json=_layby_payload(
                    customer_id, location_id, sku_id, hold_stock=hold_stock, deposit=deposit
                ),
            )
            assert created.status_code == 201, created.text
            detail_url = f"/api/v1/laybys/{created.json()['id']}"
            url = f"{detail_url}/{action}"
            payload = {"amount": "650.00", "tender": "card"} if action == "payments" else None
            first = await client.post(url, json=payload, headers={"x-test-hold-transaction": "1"})
            assert first.status_code == (201 if action == "payments" else 200), first.text

            async def wait_for_blocker():
                while not second.done():
                    # Clear PostgreSQL's cached activity snapshot between polls.
                    await observer.execute(select(func.pg_stat_clear_snapshot()))
                    if await observer.scalar(
                        text(
                            "SELECT EXISTS (SELECT FROM pg_stat_activity "
                            "WHERE datname = current_database() AND :pid = ANY(pg_blocking_pids(pid)))"
                        ),
                        {"pid": first_pid},
                    ):
                        return
                    await asyncio.sleep(0.01)
                pytest.fail("The second request finished before the first transaction committed")

            second = asyncio.create_task(client.post(url, json=payload))
            try:
                try:
                    await asyncio.wait_for(wait_for_blocker(), timeout=10)
                finally:
                    await transaction.commit()
                rejected = await asyncio.wait_for(second, timeout=10)
            finally:
                if not second.done():
                    second.cancel()
                    await asyncio.gather(second, return_exceptions=True)

            final = (await client.get(detail_url)).json()
            assert (
                final["status"]
                == {"payments": "ready", "complete": "completed", "cancel": "cancelled"}[action]
            )
            assert [Decimal(payment["amount"]) for payment in final["payments"]] == (
                [Decimal(500), Decimal(650)] if action == "payments" else [Decimal(deposit)]
            )
            assert Decimal(final["amount_paid"]) == sum(
                Decimal(payment["amount"]) for payment in final["payments"]
            )
            invoice_ids = (
                await observer.scalars(
                    select(TaxInvoice.id).where(TaxInvoice.customer_id == uuid.UUID(customer_id))
                )
            ).all()
            assert [str(invoice_id) for invoice_id in invoice_ids] == (
                [final["invoice_id"]] if action == "complete" else []
            )
            assert await _inventory_on_hand(client, sku_id, location_id) == on_hand
            balances = [
                Decimal(await _account_balance(client, code))
                for code in ("1100", "2300", "4000", "2200")
            ]
            assert balances == list(ledger)
            assert rejected.status_code == (400 if action == "payments" else 409), rejected.text
            assert rejected.json()["detail"] == error
