"""Follow purchase VAT through posting, voiding and VAT period locks."""

from __future__ import annotations

import datetime
import uuid
from decimal import Decimal
from io import BytesIO

import pytest
from httpx import AsyncClient
from pypdf import PdfReader
from sqlalchemy.ext.asyncio import AsyncSession

from app.models.journal import JournalEntry
from app.models.team import Team
from app.models.vat201_period import Vat201Period, Vat201PeriodStatus
from tests.conftest import authenticate_as, create_test_staff
from tests.test_bill_accounts_vat import _bill, _line, _supplier
from tests.test_journals import _account_ids
from tests.test_purchase_orders import _relogin_owner
from tests.test_vat201_control import _journal
from tests.test_vat201_late import MAR, MAY, PENDING, PERIODS, _draft
from tests.test_vat201_periods import _create_customer, _create_invoice, _create_period


JUL = "2026-07-01", "2026-08-31"


def _check(draft, amount, timing):
    control = draft["control"]
    fields = {f["number"]: Decimal(f["amount"]) for f in draft["fields"]}
    assert Decimal(draft["input_tax"]) == fields["15"] == fields["19"] == amount
    assert (
        fields["20"] == Decimal(draft["net_vat_payable"]) == Decimal(draft["output_tax"]) - amount
    )
    assert Decimal(control["sales_difference"]) == 0
    assert Decimal(control["timing"]) == timing
    assert Decimal(control["difference"]) == Decimal(control["closing"]) - fields["20"]
    assert Decimal(control["closing"]) == (
        Decimal(control["opening"])
        + fields["20"]
        - Decimal(control["settlements"])
        + Decimal(control["other_total"])
        + timing
    )
    assert "purchase_ids" not in control


async def _purchase(client, *, account="5000", status="posted"):
    return await _journal(
        client,
        await _account_ids(client),
        (account, 1000),
        ("2200", 150),
        ("1100", -1150),
        day="2026-03-15",
        status=status,
    )


@pytest.mark.parametrize("kind", ["bills", "journals"])
async def test_void_after_lock_takes_back_claimed_vat(owner_client: AsyncClient, kind):
    client = owner_client
    if kind == "bills":
        response = await _bill(
            client,
            await _supplier(client, "Sample"),
            "RENT",
            [_line("1000", vat="standard")],
            issue_date="2026-03-15",
        )
        assert response.status_code == 201, response.text
        purchase = response.json()
    else:
        purchase = await _purchase(client)
    a = await _create_period(client, *MAR)
    frozen = await _draft(client, a, "lock")
    assert Decimal(frozen["input_tax"]) == 150
    response = await client.post(f"/api/v1/{kind}/{purchase['id']}/void")
    assert response.status_code == 200, response.text
    assert await _draft(client, a) == frozen
    b = await _create_period(client, *MAY)
    assert Decimal(b["draft"]["input_tax"]) == -150
    _check(b["draft"], -150, -150)
    items = b["draft"]["control"]["late_purchases"]
    assert len(items) == 1 and items == (await client.get(PENDING)).json()
    item = items[0]
    assert item["source_id"] == a["id"] and item["target_id"] == b["id"]
    assert item["date"] == "2026-03-15" and Decimal(item["amount"]) == -150
    assert item["memo"].startswith("Void of ")
    assert (await client.get("/api/v1/journals/" + item["id"])).status_code == 200
    assert (await _draft(client, b, "lock")) == b["draft"]
    assert (await client.get(PENDING)).json() == []
    # The new lock owns the reversal. Reopening its source must keep the original debit.
    _check(await _draft(client, a, "reopen"), 150, 150)
    _check(await _draft(client, a, "lock"), 150, 150)
    assert await _draft(client, b) == b["draft"]
    assert (await _create_period(client, *JUL))["draft"]["control"]["late_purchases"] == []
    assert (await _draft(client, b, "reopen"))["control"]["late_purchases"] == items
    # Reopen both before filing and the pair cancels in March.
    _check(await _draft(client, a, "reopen"), 0, 0)
    _check(await _draft(client, a, "lock"), 0, 0)
    assert (await client.get(PENDING)).json() == []
    _check(await _draft(client, b), 0, 0)


async def test_late_journal_adds_input(owner_client: AsyncClient):
    client = owner_client
    a = await _create_period(client, *MAR)
    frozen = await _draft(client, a, "lock")
    assert Decimal(frozen["input_tax"]) == 0
    entry = await _purchase(client)
    assert await _draft(client, a) == frozen
    b = await _create_period(client, *MAY)
    assert Decimal(b["draft"]["input_tax"]) == 150
    _check(b["draft"], 150, 150)
    assert b["draft"]["control"]["late_purchases"][0]["id"] == entry["id"]
    _check(await _draft(client, a, "reopen"), 150, 0)
    _check(await _draft(client, a, "lock"), 150, 0)
    _check(await _draft(client, b, "lock"), 0, 0)
    assert (await client.get(PENDING)).json() == []


async def test_carried_purchase_then_later_void_do_not_duplicate(owner_client: AsyncClient):
    client = owner_client
    a = await _create_period(client, *MAR)
    await _draft(client, a, "lock")
    entry = await _purchase(client)
    waiting = (await client.get(PENDING)).json()
    assert len(waiting) == 1 and waiting[0]["target_id"] is None
    assert waiting[0]["id"] == entry["id"] and waiting[0]["source_id"] == a["id"]
    c = await _create_period(client, *JUL)
    _check(c["draft"], 150, 150)
    b = await _create_period(client, *MAY)
    _check(await _draft(client, c), 0, 0)
    _check(await _draft(client, b, "lock"), 150, 150)
    _check(await _draft(client, a, "reopen"), 0, -150)
    _check(await _draft(client, a, "lock"), 0, -150)
    assert (await client.get(PENDING)).json() == []
    void = await client.post(f"/api/v1/journals/{entry['id']}/void")
    assert void.status_code == 200
    result = await _draft(client, c, "lock")
    _check(result, -150, -150)
    assert [i["id"] for i in result["control"]["late_purchases"]] == [void.json()["voided_by_id"]]
    _check(await _draft(client, a, "reopen"), 0, 0)
    _check(await _draft(client, a, "lock"), 0, 0)
    assert (await client.get(PENDING)).json() == []


async def test_vt1_lock_identifies_claims_and_legacy_lock_uses_posting_events(
    owner_client: AsyncClient,
    async_db: AsyncSession,
):
    client = owner_client
    old = await _purchase(client)
    draft = await _purchase(client, status="draft")
    cancelled = await _purchase(client)
    assert (await client.post(f"/api/v1/journals/{cancelled['id']}/void")).status_code == 200
    a = await _create_period(client, *MAR)
    await _draft(client, a, "lock")
    lock = await async_db.get(Vat201Period, uuid.UUID(a["id"]))
    # The combined PR snapshot contains purchases but no explicit list of all IDs.
    snapshot = dict(lock.snapshot_json)
    snapshot["control"] = {
        k: v for k, v in snapshot["control"].items() if k not in ("purchase_ids", "late_purchases")
    }
    lock.snapshot_json = snapshot
    await async_db.flush()
    assert (await client.get(PENDING)).json() == []
    assert (await client.post(f"/api/v1/journals/{draft['id']}/post")).status_code == 200
    void = await client.post(f"/api/v1/journals/{old['id']}/void")
    assert void.status_code == 200
    for entry_id in (draft["id"], void.json()["voided_by_id"]):
        row = await async_db.get(JournalEntry, uuid.UUID(entry_id))
        row.created_at = lock.locked_at - datetime.timedelta(days=1)
    await async_db.flush()
    b = await _create_period(client, *MAY)
    expected = {draft["id"]: 150, void.json()["voided_by_id"]: -150}
    for control in [snapshot["control"], None]:
        lock.snapshot_json = dict(snapshot, control=control)
        await async_db.flush()
        result = await _draft(client, b)
        _check(result, 0, 0)
        assert {
            i["id"]: Decimal(i["amount"]) for i in result["control"]["late_purchases"]
        } == expected


async def test_late_sales_and_purchases_reconcile_together_and_export(owner_client: AsyncClient):
    client = owner_client
    a = await _create_period(client, *MAR)
    await _draft(client, a, "lock")
    await _create_invoice(client, await _create_customer(client, "Sample"), MAR[0], "200", "Sale")
    ids = await _account_ids(client)
    entry = await _journal(
        client,
        ids,
        ("5000", 1001),
        ("2200", Decimal("150.15")),
        ("1100", Decimal("-1151.15")),
        day=MAR[0],
    )
    await _journal(client, ids, ("2200", 25), ("1100", -25), day=MAR[0])
    await _journal(client, ids, ("2200", 10), ("3000", -10), day=MAR[0])
    b = await _create_period(client, *MAY)
    await _purchase(client, status="draft")
    result = await _draft(client, b)
    _check(result, Decimal("150.15"), Decimal("120.15"))
    assert len((await client.get(PENDING)).json()) == 2
    assert result["invoice_count"] == 1
    assert result["control"]["late_purchases"][0]["id"] == entry["id"]
    assert await _draft(client, b, "lock") == result
    assert (await client.get(PENDING)).json() == []
    url = PERIODS + b["id"]
    csv = (await client.get(url + "/csv")).text
    assert f"15,Late item {entry['journal_number']} (2026-03-01),150.15" in csv
    pdf = PdfReader(BytesIO((await client.get(url + "/pdf")).content))
    assert entry["journal_number"] in "".join(page.extract_text() for page in pdf.pages)


async def test_inventory_entry_hidden_in_notice_live_exports_and_lock(owner_client: AsyncClient):
    client = owner_client
    a = await _create_period(client, *MAR)
    await _draft(client, a, "lock")
    purchase = await _purchase(client, account="1300")
    b = await _create_period(client, *MAY)
    assert (await client.get(PENDING)).json()[0]["id"] == purchase["id"]
    role = await client.post(
        "/api/v1/roles", json={"name": "VAT clerk", "permissions": ["books.mutate"]}
    )
    email = "vat@example.com"
    await create_test_staff(client, email=email, role=role.json()["slug"])
    client.headers.pop("Authorization", None)
    assert (await authenticate_as(client, email)).status_code == 200
    assert (await client.get(PENDING)).json() == []
    url = PERIODS + b["id"]
    report = "/api/v1/reports/vat201"
    suffix = f"?from={MAY[0]}&to={MAY[1]}"

    async def check_export(path, query):
        csv = (await client.get(path + "/csv" + query)).text
        assert "150.00" in csv and purchase["journal_number"] not in csv
        pdf = PdfReader(BytesIO((await client.get(path + "/pdf" + query)).content))
        assert purchase["journal_number"] not in "".join(page.extract_text() for page in pdf.pages)

    await check_export(report, suffix)
    for response in (
        await client.get(report + suffix),
        await client.get(url),
        await client.post(url + "/lock"),
        await client.get(url),
    ):
        assert response.status_code == 200
        assert (
            purchase["id"] not in response.text and purchase["journal_number"] not in response.text
        )
        draft = response.json().get("draft", response.json())
        _check(draft, 150, 150)
        assert draft["control"]["restricted"] and not draft["control"]["late_purchases"]
    await check_export(url, "")
    await _relogin_owner(client)
    assert (await _draft(client, b))["control"]["late_purchases"][0]["id"] == purchase["id"]


async def test_late_bill_and_its_void_both_listed_once(owner_client: AsyncClient):
    client = owner_client
    a = await _create_period(client, *MAR)
    await _draft(client, a, "lock")
    bill = await _bill(
        client,
        await _supplier(client, "Sample"),
        "RENT",
        [_line("1000", vat="standard")],
        issue_date="2026-03-15",
        approval_status="draft",
    )
    assert bill.status_code == 201
    url = "/api/v1/bills/" + bill.json()["id"]
    b = await _create_period(client, *MAY)
    _check(b["draft"], 0, 0)
    assert (await client.post(url + "/approve")).status_code == 200
    _check(await _draft(client, b), 150, 150)
    assert (await client.post(url + "/void")).status_code == 200
    result = await _draft(client, b, "lock")
    _check(result, 0, 0)
    assert [Decimal(i["amount"]) for i in result["control"]["late_purchases"]] == [150, -150]
    assert (await client.get(PENDING)).json() == []
    _check(await _draft(client, a, "reopen"), 0, 0)
    _check(await _draft(client, a, "lock"), 0, 0)
    assert (await client.get(PENDING)).json() == []


async def test_other_team_cannot_claim_a_purchase_or_supply_its_destination(
    owner_client: AsyncClient,
    async_db: AsyncSession,
):
    client = owner_client
    a = await _create_period(client, *MAR)
    await _draft(client, a, "lock")
    purchase = await _purchase(client)
    other = Team(name="Other", slug="other-input-vat")
    async_db.add(other)
    await async_db.flush()
    async_db.add_all(
        [
            Vat201Period(
                team_id=other.id,
                period_from=datetime.date.fromisoformat(MAR[0]),
                period_to=datetime.date.fromisoformat(MAR[1]),
                status=Vat201PeriodStatus.LOCKED,
                snapshot_json={"control": {"purchase_ids": [purchase["id"]]}},
            ),
            Vat201Period(
                team_id=other.id,
                period_from=datetime.date.fromisoformat(MAY[0]),
                period_to=datetime.date.fromisoformat(MAY[1]),
            ),
        ]
    )
    await async_db.flush()
    c = await _create_period(client, *JUL)
    _check(c["draft"], 150, 150)
    assert [(i["id"], i["target_id"]) for i in (await client.get(PENDING)).json()] == [
        (purchase["id"], c["id"])
    ]


async def test_reversal_of_an_adjustment_does_not_create_purchase_vat(owner_client: AsyncClient):
    client = owner_client
    ids = await _account_ids(client)
    adjustment = await _journal(
        client, ids, ("5000", -1000), ("2200", -150), ("1100", 1150), day=MAR[0]
    )
    a = await _create_period(client, *MAR)
    await _draft(client, a, "lock")
    # The mirror looks like a purchase, but the original was not purchase VAT.
    assert (await client.post(f"/api/v1/journals/{adjustment['id']}/void")).status_code == 200
    assert (await client.get(PENDING)).json() == []
    b = await _create_period(client, *MAY)
    _check(b["draft"], 0, 0)
