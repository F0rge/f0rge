from __future__ import annotations

import datetime
import uuid
from decimal import Decimal

from httpx import AsyncClient
from sqlalchemy.ext.asyncio import AsyncSession

from app.models.account import Account, AccountType
from app.models.books_period import BooksPeriod
from app.models.team import Team
from app.models.vat201_period import Vat201Period
from tests.conftest import authenticate_as, create_test_staff
from tests.test_journals import _account_ids, _manual_body
from tests.test_vat201_periods import _create_customer, _create_invoice, _create_period

RANGE = "?from=2026-09-01&to=2026-09-30"
REPORTS = "/api/v1/reports/"
LOCK = "/api/v1/books-periods/lock-through"
DATES = {"period_from": "2026-09-01", "period_to": "2026-10-31"}


async def test_books_ledger_balances_chart_and_comparison(
    owner_client: AsyncClient, async_db: AsyncSession
):
    ids = await _account_ids(owner_client)
    for date, amount, debit, credit in [
        ("2026-08-31", "80", "1100", "4000"),
        ("2026-09-01", "140", "1100", "4000"),
        ("2026-09-01", "60", "5000", "1100"),
    ]:
        body = _manual_body(ids, debit=amount, credit=amount)
        body["entry_date"] = date
        body["lines"][0]["account_id"] = ids[debit]
        body["lines"][1]["account_id"] = ids[credit]
        assert (await owner_client.post("/api/v1/journals", json=body)).status_code == 201
    assert (
        await owner_client.post("/api/v1/journals", json=_manual_body(ids, status="draft"))
    ).status_code == 201
    other = Team(name="Other", slug="ledger-other")
    async_db.add(other)
    await async_db.flush()
    async_db.add(
        Account(
            team_id=other.id,
            code="9977",
            type=AccountType.ASSET,
            name="Another tenant",
            is_bank=True,
        )
    )
    await async_db.flush()
    response = await owner_client.get(REPORTS + "ledger" + RANGE)
    assert response.status_code == 200, response.text
    data = response.json()
    assert "Another tenant" not in response.text
    bank = next(a for a in data["accounts"] if a["code"] == "1100")
    assert [Decimal(bank[k]) for k in ("opening", "debit", "credit", "movement", "closing")] == [
        80,
        140,
        60,
        80,
        160,
    ]
    assert list(map(Decimal, bank["month_ends"][-2:])) == [80, 160]
    assert Decimal(data["profit"]["gross_profit"]) == 80
    assert len(data["months"]) == 12
    prev = (await owner_client.get(REPORTS + "ledger?from=2026-08-01&to=2026-08-31")).json()
    assert Decimal(data["months"][-2]["sales"]) == Decimal(prev["profit"]["sales"]) == 80
    assert Decimal(data["months"][-1]["net_profit"]) == Decimal(data["profit"]["net_profit"]) == 80
    late = await owner_client.get(REPORTS + "pre-lock" + RANGE)
    assert late.status_code == 200, late.text
    assert "Another tenant" not in late.text
    assert late.json()["late_count"] == 2
    assert (
        await owner_client.get(REPORTS + "ledger?from=2026-09-02&to=2026-09-01")
    ).status_code == 400


async def test_books_ledger_masks_cost_and_scopes_late_journals(owner_client: AsyncClient):
    ids = await _account_ids(owner_client)
    body = _manual_body(ids)
    body["lines"][1]["account_id"] = ids["1300"]
    res = await owner_client.post("/api/v1/journals", json=body)
    assert res.status_code == 201
    role = await owner_client.post(
        "/api/v1/roles", json={"name": "Clerk only", "permissions": ["books.mutate"]}
    )
    email = "nocostbooks@example.com"
    await create_test_staff(owner_client, email=email, role=role.json()["slug"])
    owner_client.headers.pop("Authorization", None)
    assert (await authenticate_as(owner_client, email)).status_code == 200
    data = (await owner_client.get(REPORTS + "ledger" + RANGE)).json()
    assert all(
        data["profit"][key] is None
        for key in ["cost_of_sales", "gross_profit", "net_profit", "operating_expenses"]
    )
    assert all(row["net_profit"] is None for row in data["months"])
    for row in data["accounts"]:
        if row["code"] in ("1300", "5000"):
            assert row["closing"] is None and not row["month_ends"]
    assert (await owner_client.get(REPORTS + "pre-lock" + RANGE)).json()["late_count"] == 0


async def test_vat_period_documents_history_and_tenant(
    owner_client: AsyncClient, async_db: AsyncSession
):
    customer = await _create_customer(owner_client, "Test furniture")
    inv = await _create_invoice(owner_client, customer, "2026-09-10", "100", "Table")
    period = await _create_period(owner_client, *DATES.values())
    assert (
        await owner_client.post(f"/api/v1/vat201/periods/{period['id']}/lock")
    ).status_code == 200
    res = await owner_client.get(REPORTS + "vat-sources/" + period["id"])
    assert res.status_code == 200, res.text
    assert res.json()["events"][0]["action"] == "lock"
    (doc,) = res.json()["documents"]
    assert doc["id"] == inv["id"] and Decimal(doc["vat"]) == 15
    other = Team(name="Other", slug="vat-other")
    async_db.add(other)
    await async_db.flush()

    hidden = Vat201Period(
        team_id=other.id,
        period_from=datetime.date(2026, 1, 1),
        period_to=datetime.date(2026, 2, 28),
    )
    async_db.add(hidden)
    await async_db.flush()
    assert (await owner_client.get(REPORTS + "vat-sources/" + str(hidden.id))).status_code == 404


async def test_lock_through_is_atomic_and_team_year_is_editable(
    owner_client: AsyncClient, async_db: AsyncSession
):
    other = Team(name="Other", slug="other-year")
    async_db.add(other)
    await async_db.flush()
    untouched = BooksPeriod(
        team_id=other.id,
        period_from=datetime.date(2026, 9, 12),
        period_to=datetime.date(2026, 9, 18),
    )
    async_db.add(untouched)
    await async_db.flush()
    assert (await owner_client.get("/api/v1/settings")).json()["financial_year_start_month"] == 3
    assert (
        await owner_client.patch("/api/v1/settings", json={"financial_year_start_month": 7})
    ).json()["financial_year_start_month"] == 7
    assert (
        await owner_client.patch("/api/v1/settings", json={"financial_year_start_month": 13})
    ).status_code == 422
    res = await owner_client.post(LOCK, json=DATES)
    assert res.status_code == 200, res.text
    assert [p["status"] for p in res.json()] == ["locked", "locked"]
    assert str(untouched.id) not in res.text
    await async_db.refresh(untouched)
    assert untouched.status.value == "open"
    assert (await owner_client.post(LOCK, json=DATES)).json() == res.json()
    assert (
        await owner_client.post(
            "/api/v1/journals", json=_manual_body(await _account_ids(owner_client))
        )
    ).status_code == 409
    assert (
        await owner_client.post(
            "/api/v1/books-periods", json={"period_from": "2026-11-15", "period_to": "2026-12-15"}
        )
    ).status_code == 201
    before = (await owner_client.get("/api/v1/books-periods")).json()
    assert (
        await owner_client.post(LOCK, json={**DATES, "period_to": "2026-11-30"})
    ).status_code == 409
    assert (await owner_client.get("/api/v1/books-periods")).json() == before
    assert (
        await owner_client.post(LOCK, json={**DATES, "period_to": "2026-10-12"})
    ).status_code == 400
    email = "till-only@example.com"
    await create_test_staff(owner_client, email=email, role="till")
    owner_client.headers.pop("Authorization", None)
    assert (await authenticate_as(owner_client, email)).status_code == 200
    assert (await owner_client.post(LOCK, json=DATES)).status_code == 403


async def test_books_requires_staff(async_client: AsyncClient):
    for path in ["ledger" + RANGE, "pre-lock" + RANGE, "vat-sources/" + str(uuid.uuid4())]:
        assert (await async_client.get(REPORTS + path)).status_code == 401
    assert (await async_client.post(LOCK, json=DATES)).status_code == 401
