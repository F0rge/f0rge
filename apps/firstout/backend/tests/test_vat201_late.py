"""One sales document belongs to at most one locked return (ADR 0009)."""

from __future__ import annotations

import datetime
import uuid
from decimal import Decimal

from httpx import AsyncClient
from sqlalchemy.ext.asyncio import AsyncSession

from app.models.tax_invoice import TaxInvoice
from app.models.team import Team
from app.models.vat201_period import Vat201Period, Vat201PeriodStatus
from tests.test_repeating_invoices import _create_telephone_schedule
from tests.test_vat201_periods import _create_customer, _create_invoice, _create_period

PERIODS = "/api/v1/vat201/periods/"
PENDING = PERIODS + "late-items"
JAN = "2026-01-01", "2026-02-28"
MAR = "2026-03-01", "2026-04-30"
MAY = "2026-05-01", "2026-06-30"


async def _draft(client, period, action=""):
    path = PERIODS + period["id"]
    if action:
        body = {"reason": "Correct the worksheet"} if action == "reopen" else {}
        response = await client.post(path + "/" + action, json=body)
    else:
        response = await client.get(path)
    assert response.status_code == 200, response.text
    return response.json()["draft"]


async def test_late_sales_count_once_even_after_original_relocks(
    owner_client: AsyncClient, monkeypatch
):
    client = owner_client
    monkeypatch.setattr("app.services.credit_notes.shop_today", lambda: datetime.date(2026, 2, 28))
    customer = await _create_customer(client, "Sample")
    original = await _create_invoice(client, customer, JAN[0], "200", "Returned")
    a = await _create_period(client, *JAN)
    b = await _create_period(client, *MAR)
    c = await _create_period(client, *MAY)
    frozen = await _draft(client, a, "lock")
    late = await _create_invoice(client, customer, JAN[1], "1000", "Late")
    credit = await client.post("/api/v1/credit-notes", json={"invoice_id": original["id"]})
    assert credit.status_code == 201
    assert await _draft(client, a) == frozen
    await _create_invoice(client, customer, MAR[0], "100", "Current")
    march = await _draft(client, b)
    assert Decimal(march["output_tax"]) == 135
    assert Decimal(march["standard_rated_supplies_ex_vat"]) == 900
    assert march["invoice_count"] == 2 and march["credit_note_count"] == 1
    assert Decimal(march["control"]["timing"]) == -120
    assert Decimal(march["control"]["sales_difference"]) == 0
    assert Decimal(march["control"]["closing"]) == 165
    assert Decimal(march["control"]["difference"]) == 30
    items = march["late_items"]
    assert {d["id"]: Decimal(d["vat"]) for d in items} == {
        late["id"]: 150,
        credit.json()["id"]: -30,
    }
    assert all(d["source_id"] == a["id"] and d["target_id"] == b["id"] for d in items)
    assert (await client.get(PENDING)).json() == items
    assert (await _draft(client, c))["invoice_count"] == 0
    assert (await client.get(f"/api/v1/reports/vat201?from={MAR[0]}&to={MAR[1]}")).json() == march
    assert await _draft(client, b, "lock") == march
    assert (await client.get(PENDING)).json() == []
    await _draft(client, a, "reopen")
    january = await _draft(client, a, "lock")
    assert january["document_ids"] == [original["id"]]
    assert Decimal(january["output_tax"]) == 30
    assert Decimal(january["control"]["timing"]) == 120
    assert Decimal(january["control"]["sales_difference"]) == 0
    assert await _draft(client, b) == march
    assert (await _draft(client, c))["late_items"] == []
    for period, expected in [(a, january), (b, march)]:
        sources = (await client.get("/api/v1/reports/vat-sources/" + period["id"])).json()
        assert {d["id"] for d in sources["documents"]} == set(expected["document_ids"])
    assert (
        "20,VAT payable / refundable,135.00," in (await client.get(PERIODS + b["id"] + "/csv")).text
    )
    # Reopening the claiming period releases the claim, even after the origin relocked.
    assert (await _draft(client, b, "reopen"))["late_items"] == items


async def test_reopening_before_carry_keeps_sale_in_original_return(owner_client: AsyncClient):
    client = owner_client
    a = await _create_period(client, *JAN)
    b = await _create_period(client, *MAR)
    await _draft(client, a, "lock")
    late = await _create_invoice(
        client, await _create_customer(client, "Sample"), JAN[0], "1000", "Late"
    )
    assert (await _draft(client, b))["invoice_count"] == 1
    assert (await _draft(client, a, "reopen"))["document_ids"] == [late["id"]]
    assert (await _draft(client, a, "lock"))["document_ids"] == [late["id"]]
    assert (await _draft(client, b, "lock"))["document_ids"] == []
    assert (await client.get(PENDING)).json() == []


async def test_repeating_run_waits_for_first_later_open_return(owner_client: AsyncClient):
    client = owner_client
    schedule = await _create_telephone_schedule(client, await _create_customer(client, "Sample"))
    a = await _create_period(client, *JAN)
    b = await _create_period(client, *MAR)
    await _draft(client, a, "lock")
    await _draft(client, b, "lock")
    run = await client.post(f"/api/v1/repeating-invoices/{schedule['id']}/run")
    assert run.status_code in (200, 201)
    invoice = run.json()["invoice"]
    assert invoice["issue_date"] == "2026-01-15"
    pending = (await client.get(PENDING)).json()
    assert len(pending) == 1 and pending[0]["target_id"] is None
    c = await _create_period(client, *MAY)
    assert Decimal(c["draft"]["output_tax"]) == 15
    assert c["draft"]["late_items"][0]["id"] == invoice["id"]
    assert (await _draft(client, c, "lock"))["document_ids"] == [invoice["id"]]


async def test_legacy_lock_uses_creation_time_but_new_lock_uses_membership(
    owner_client: AsyncClient, async_db: AsyncSession
):
    client = owner_client
    customer = await _create_customer(client, "Sample")
    await _create_invoice(client, customer, JAN[0], "50", "On time")
    a = await _create_period(client, *JAN)
    await _draft(client, a, "lock")
    late = await _create_invoice(client, customer, JAN[0], "100", "Late")
    b = await _create_period(client, *MAR)
    row = await async_db.get(Vat201Period, uuid.UUID(a["id"]))
    invoice = await async_db.get(TaxInvoice, uuid.UUID(late["id"]))
    # Transaction started before lock, visible only afterwards.
    invoice.created_at = row.locked_at - datetime.timedelta(seconds=1)
    await async_db.flush()
    assert (await _draft(client, b))["document_ids"] == [late["id"]]
    row.snapshot_json = {
        k: v for k, v in row.snapshot_json.items() if k not in ("document_ids", "late_items")
    }
    await async_db.flush()
    assert (await _draft(client, b))["document_ids"] == []
    invoice.created_at = row.locked_at + datetime.timedelta(seconds=1)
    await async_db.flush()
    assert (await _draft(client, b))["document_ids"] == [late["id"]]


async def test_another_teams_lock_cannot_claim_or_redirect_a_late_invoice(
    owner_client: AsyncClient, async_db: AsyncSession
):
    client = owner_client
    a = await _create_period(client, *JAN)
    await _draft(client, a, "lock")
    late = await _create_invoice(
        client, await _create_customer(client, "Sample"), JAN[0], "100", "Late"
    )
    other = Team(name="Other", slug="other-vat")
    async_db.add(other)
    await async_db.flush()
    # Test fixtures bypass RLS. A foreign lock must not consume this team's
    # ID, and an earlier open return in that team must not receive it.
    hidden = Vat201Period(
        team_id=other.id,
        period_from=datetime.date.fromisoformat(JAN[0]),
        period_to=datetime.date.fromisoformat(JAN[1]),
        status=Vat201PeriodStatus.LOCKED,
        snapshot_json={"document_ids": [late["id"]]},
    )
    async_db.add_all(
        [
            hidden,
            Vat201Period(
                team_id=other.id,
                period_from=datetime.date.fromisoformat(MAR[0]),
                period_to=datetime.date.fromisoformat(MAR[1]),
            ),
        ]
    )
    await async_db.flush()
    assert (await client.get(PERIODS + str(hidden.id))).status_code == 404
    b = await _create_period(client, *MAY)
    assert b["draft"]["document_ids"] == [late["id"]]
    pending = (await client.get(PENDING)).json()
    assert len(pending) == 1 and pending[0]["target_id"] == b["id"]
