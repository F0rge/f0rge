"""B6 repeating invoices: monthly schedule, manual run posts INV (#567)."""

from __future__ import annotations

import asyncio
from contextlib import AsyncExitStack
from datetime import date
from decimal import Decimal

import pytest
from httpx import AsyncClient
from sqlalchemy import select, text
from sqlalchemy.exc import DBAPIError
from sqlalchemy.ext.asyncio import AsyncSession, async_sessionmaker, create_async_engine

from app.database import Base, TenantSession
from app.models.customer import Customer
from app.models.repeating_invoice import RepeatingInvoice
from app.models.tax_invoice import TaxInvoice
from app.models.team import Team
from app.models.user import User
from app.schemas.repeating_invoice import (
    RepeatingInvoiceCreate,
    RepeatingInvoiceLineCreate,
    RepeatingInvoiceRunResponse,
)
from app.services.chart_of_accounts import ChartOfAccountsSeedService
from app.services.repeating_invoices import RepeatingInvoiceService
from app.services.users import BootstrapService
from f0rge_core.exceptions import ConflictError
from f0rge_db.crud import unit_of_work
from f0rge_db.organisation import tenant_id_ctx

from tests.test_ledger_invoices import _create_customer


async def _create_telephone_schedule(owner_client: AsyncClient, customer_id: str) -> dict:
    resp = await owner_client.post(
        "/api/v1/repeating-invoices",
        json={
            "customer_id": customer_id,
            "name": "Monthly telephone",
            "day_of_month": 15,
            "next_date": "2026-01-15",
            "lines": [{"description": "Telephone", "qty": 1, "unit_ex_vat": "100.00"}],
        },
    )
    assert resp.status_code == 201
    return resp.json()


async def test_run_creates_posted_invoice(owner_client: AsyncClient) -> None:
    customer_id = await _create_customer(owner_client)
    schedule = await _create_telephone_schedule(owner_client, customer_id)

    resp = await owner_client.post(f"/api/v1/repeating-invoices/{schedule['id']}/run")
    assert resp.status_code in (200, 201)
    body = resp.json()
    invoice = body["invoice"]
    assert invoice["invoice_number"].startswith("INV-")
    assert invoice["customer_id"] == customer_id
    assert invoice["lines"][0]["description"] == "Telephone"
    assert invoice["lines"][0]["qty"] == 1
    assert invoice["lines"][0]["unit_ex_vat"] == "100.00"
    assert invoice["subtotal_ex_vat"] == "100.00"

    listed = await owner_client.get("/api/v1/invoices")
    assert listed.status_code == 200
    ids = {row["id"] for row in listed.json()["items"]}
    assert invoice["id"] in ids


async def test_second_run_advances_next_date(owner_client: AsyncClient) -> None:
    customer_id = await _create_customer(owner_client)
    schedule = await _create_telephone_schedule(owner_client, customer_id)

    first = await owner_client.post(f"/api/v1/repeating-invoices/{schedule['id']}/run")
    assert first.status_code in (200, 201)
    first_next = first.json()["schedule"]["next_date"]
    assert first_next != schedule["next_date"]

    second = await owner_client.post(f"/api/v1/repeating-invoices/{schedule['id']}/run")
    assert second.status_code in (200, 201)
    second_next = second.json()["schedule"]["next_date"]
    assert second_next > first_next
    assert second.json()["invoice"]["invoice_number"].startswith("INV-")
    assert second.json()["invoice"]["id"] != first.json()["invoice"]["id"]


async def test_unauthenticated_repeating_invoices_returns_401(async_client: AsyncClient) -> None:
    resp = await async_client.post(
        "/api/v1/repeating-invoices",
        json={
            "customer_id": "00000000-0000-0000-0000-000000000001",
            "day_of_month": 15,
            "next_date": "2026-01-15",
            "lines": [{"description": "Telephone", "qty": 1, "unit_ex_vat": "100.00"}],
        },
    )
    assert resp.status_code == 401


async def test_failed_schedule_update_rolls_back_invoice(
    owner_client: AsyncClient, async_db: AsyncSession
) -> None:
    customer_id = await _create_customer(owner_client)
    schedule = await _create_telephone_schedule(owner_client, customer_id)
    await async_db.execute(
        text("""
        CREATE FUNCTION pg_temp.reject_advance() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
            RAISE EXCEPTION 'could not advance the schedule';
        END $$;
    """)
    )
    await async_db.execute(
        text("""
        CREATE TRIGGER reject_advance BEFORE UPDATE OF next_date ON repeating_invoices
        FOR EACH ROW EXECUTE FUNCTION pg_temp.reject_advance()
    """)
    )
    await async_db.commit()  # Keep the trigger when the request rolls back its savepoint.

    path = f"/api/v1/repeating-invoices/{schedule['id']}"
    with pytest.raises(DBAPIError, match="could not advance the schedule"):
        await owner_client.post(f"{path}/run")

    listed = await owner_client.get("/api/v1/invoices")
    assert listed.status_code == 200
    assert not [row for row in listed.json()["items"] if row["customer_id"] == customer_id]
    reloaded = await owner_client.get(path)
    assert reloaded.json()["next_date"] == schedule["next_date"]


async def test_run_refuses_a_period_already_advanced(owner_client: AsyncClient) -> None:
    customer_id = await _create_customer(owner_client)
    schedule = await _create_telephone_schedule(owner_client, customer_id)
    path = f"/api/v1/repeating-invoices/{schedule['id']}/run"
    period = {"expected_next_date": schedule["next_date"]}
    created = await owner_client.post(path, json=period)
    assert created.status_code == 201, created.text

    refused = await owner_client.post(path, json=period)
    assert refused.status_code == 409, refused.text
    assert "next invoice date changed" in refused.json()["detail"]


async def test_concurrent_repeating_runs_issue_one_invoice(second_postgres_url: str) -> None:
    async with AsyncExitStack() as stack:
        engine = create_async_engine(second_postgres_url)
        stack.push_async_callback(engine.dispose)
        async with engine.begin() as conn:
            await conn.execute(text("CREATE EXTENSION citext"))
            await conn.execute(text("CREATE EXTENSION pg_trgm"))
            await conn.run_sync(Base.metadata.create_all)
        maker = async_sessionmaker(engine, expire_on_commit=False, sync_session_class=TenantSession)
        async with maker() as setup:
            await BootstrapService(setup).seed_if_empty()
            team_id = await setup.scalar(select(Team.id))
            actor_id = await setup.scalar(select(User.id))
            assert team_id is not None and actor_id is not None
        token = tenant_id_ctx.set(team_id)
        stack.callback(tenant_id_ctx.reset, token)
        async with maker() as setup:
            chart = ChartOfAccountsSeedService(setup)
            await chart.seed_if_empty()
            customer = Customer(name="Concurrent Repeat Fixture")
            async with unit_of_work(setup):
                setup.add(customer)
            schedule = await RepeatingInvoiceService(setup).create(
                RepeatingInvoiceCreate(
                    customer_id=customer.id,
                    next_date=date(2026, 1, 15),
                    day_of_month=15,
                    lines=[
                        RepeatingInvoiceLineCreate(
                            description="Rent", qty=1, unit_ex_vat=Decimal(100)
                        )
                    ],
                ),
                actor_id,
            )

        async with maker() as blocker, maker() as first, maker() as second:
            await blocker.scalar(
                select(RepeatingInvoice.id)
                .where(RepeatingInvoice.id == schedule.id)
                .with_for_update()
            )
            pids = [
                await session.scalar(text("SELECT pg_backend_pid()")) for session in (first, second)
            ]
            assert pids[0] != pids[1]
            tasks = [
                asyncio.create_task(RepeatingInvoiceService(session).run(schedule.id, actor_id))
                for session in (first, second)
            ]
            try:
                # A database lock, rather than a sleep, proves both runs reached FOR UPDATE
                # with the same expected date.
                async with asyncio.timeout(10):
                    for pid in pids:
                        while not await blocker.scalar(
                            text("SELECT cardinality(pg_blocking_pids(:pid)) > 0"), {"pid": pid}
                        ):
                            await asyncio.sleep(0.01)
            finally:
                await blocker.rollback()
                results = await asyncio.wait_for(asyncio.gather(*tasks, return_exceptions=True), 10)

        assert sum(isinstance(result, RepeatingInvoiceRunResponse) for result in results) == 1
        errors = [result for result in results if isinstance(result, ConflictError)]
        assert len(errors) == 1 and "next invoice date changed" in str(errors[0])
        async with maker() as check:
            invoices = (
                await check.scalars(select(TaxInvoice).where(TaxInvoice.customer_id == customer.id))
            ).all()
            assert [invoice.issue_date for invoice in invoices] == [date(2026, 1, 15)]
            persisted = await RepeatingInvoiceService(check).get(schedule.id)
            assert persisted.next_date == date(2026, 2, 15)


async def test_repeating_invoice_edit_changes_customer_lines_and_price(
    owner_client: AsyncClient,
) -> None:
    first_customer = await _create_customer(owner_client)
    response = await owner_client.post("/api/v1/customers", json={"name": "New Repeat Customer"})
    assert response.status_code == 201
    next_customer = response.json()["id"]
    schedule = await _create_telephone_schedule(owner_client, first_customer)
    path = f"/api/v1/repeating-invoices/{schedule['id']}"

    invalid = await owner_client.patch(path, json={"lines": []})
    assert invalid.status_code == 422
    changed = await owner_client.patch(
        path,
        json={
            "customer_id": next_customer,
            "lines": [{"description": "Storage", "qty": 2, "unit_ex_vat": "125.00"}],
        },
    )
    assert changed.status_code == 200, changed.text
    assert changed.json()["customer_id"] == next_customer
    assert changed.json()["lines"][0]["unit_ex_vat"] == "125.00"

    run = await owner_client.post(f"{path}/run")
    assert run.status_code == 201, run.text
    assert run.json()["invoice"]["customer_id"] == next_customer
    assert run.json()["invoice"]["subtotal_ex_vat"] == "250.00"
    assert run.json()["invoice"]["lines"][0]["description"] == "Storage"


async def test_repeating_invoice_end_and_backdated_confirmation(
    owner_client: AsyncClient,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    monkeypatch.setattr("app.services.repeating_invoices.shop_today", lambda: date(2026, 3, 10))
    customer = await _create_customer(owner_client)
    schedule = await _create_telephone_schedule(owner_client, customer)
    path = f"/api/v1/repeating-invoices/{schedule['id']}"
    expected = (await owner_client.get(path)).json()
    assert expected["periods_due"] == 2  # 15 January and 15 February
    assert expected["run_issue_date"] == "2026-01-15"

    ended = await owner_client.patch(path, json={"end_date": "2026-03-09"})
    assert ended.status_code == 200, ended.text
    assert ended.json()["is_ended"]
    assert ended.json()["end_date"] == "2026-03-09"
    refused = await owner_client.post(f"{path}/run")
    assert refused.status_code == 400
    assert refused.json()["detail"] == "This repeating invoice schedule has ended."

    resumed = await owner_client.patch(path, json={"end_date": None})
    assert resumed.status_code == 200
    assert not resumed.json()["is_ended"]
    run = await owner_client.post(f"{path}/run")
    assert run.status_code == 201, run.text
    assert run.json()["invoice"]["issue_date"] == "2026-01-15"


async def test_repeating_invoice_delete_requires_never_issued(owner_client: AsyncClient) -> None:
    customer = await _create_customer(owner_client)
    unused = await _create_telephone_schedule(owner_client, customer)
    unused_path = f"/api/v1/repeating-invoices/{unused['id']}"
    assert (await owner_client.delete(unused_path)).status_code == 204
    assert (await owner_client.get(unused_path)).status_code == 404

    issued = await _create_telephone_schedule(owner_client, customer)
    issued_path = f"/api/v1/repeating-invoices/{issued['id']}"
    run = await owner_client.post(f"{issued_path}/run")
    assert run.status_code == 201, run.text
    assert run.json()["schedule"]["has_issued"]
    refused = await owner_client.delete(issued_path)
    assert refused.status_code == 409
    assert "issued invoices" in refused.json()["detail"]
    assert (await owner_client.patch(issued_path, json={"is_active": False})).status_code == 200
