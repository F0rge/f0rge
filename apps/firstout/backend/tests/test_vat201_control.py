"""Reconcile the worksheet against posted VAT control movements, in rand."""

from __future__ import annotations

import datetime
import uuid
from decimal import Decimal
from io import BytesIO

from httpx import AsyncClient
from pypdf import PdfReader
from sqlalchemy.ext.asyncio import AsyncSession

from app.models.journal import JournalDocumentType
from app.models.vat201_period import Vat201Period
from app.services.chart_of_accounts import LedgerPostingService
from tests.conftest import authenticate_as, create_test_staff
from tests.test_journals import _account_ids
from tests.test_purchase_orders import _relogin_owner
from tests.test_vat201_periods import _create_customer, _create_invoice, _create_period

START, END = "2026-09-01", "2026-10-31"
RANGE = f"/api/v1/reports/vat201?from={START}&to={END}"
PERIODS = "/api/v1/vat201/periods/"


async def _journal(client, ids, *lines, day=START, status="posted"):
    response = await client.post(
        "/api/v1/journals",
        json={
            "entry_date": day,
            "memo": "Test VAT",
            "status": status,
            "lines": [
                {
                    "account_id": ids[code],
                    "debit_zar" if amount > 0 else "credit_zar": str(abs(amount)),
                }
                for code, amount in lines
            ],
        },
    )
    assert response.status_code == 201, response.text
    return response.json()


async def test_control_reconciles_purchases_sales_settlements_and_other(
    owner_client: AsyncClient, async_db: AsyncSession, monkeypatch
):
    client = owner_client
    monkeypatch.setattr(
        "app.services.credit_notes.shop_today", lambda: datetime.date.fromisoformat(END)
    )
    customer = await _create_customer(client, "Sample")
    await _create_invoice(client, customer, "2026-08-31", "200.20", "Earlier sale")
    await _create_invoice(client, customer, START, "2000", "Sale")
    invoice = await _create_invoice(client, customer, START, "100", "Returned")
    credit = await client.post("/api/v1/credit-notes", json={"invoice_id": invoice["id"]})
    assert credit.status_code == 201, credit.text
    rent = await client.post(
        "/api/v1/accounts",
        json={"code": "6200", "name": "Rent", "type": "expense", "tax_treatment": "vat15"},
    )
    assert rent.status_code == 201
    ids = await _account_ids(client)
    purchase = await _journal(client, ids, ("6200", 1000), ("2200", 150), ("1100", -1150))
    await _journal(client, ids, ("2200", 80), ("1100", -80))
    await _journal(client, ids, ("1110", 10), ("2200", -10))
    other = await _journal(client, ids, ("3000", 12), ("2200", -12))
    adjustment = await _journal(client, ids, ("2200", 5), ("2100", -5))
    await _journal(client, ids, ("2200", 50), ("1100", -50), day="2026-11-01")
    await _journal(client, ids, ("6200", 100), ("2200", 15), ("1100", -115), status="draft")
    voided = await _journal(client, ids, ("6200", 100), ("2200", 15), ("1100", -115))
    assert (await client.post(f"/api/v1/journals/{voided['id']}/void")).status_code == 200
    # The supplier bill writer is changing independently. Exercise its posting contract.
    bill = await LedgerPostingService(async_db).post(
        JournalDocumentType.BILL,
        uuid.uuid4(),
        "Sample bill",
        [
            ("1300", Decimal("200.40"), Decimal(0)),
            ("2200", Decimal("30.06"), Decimal(0)),
            ("2100", Decimal(0), Decimal("230.46")),
        ],
        entry_date=datetime.date.fromisoformat(END),
    )
    await async_db.flush()
    draft = (await client.get(RANGE)).json()
    assert Decimal(draft["input_tax"]) == Decimal("180.06")
    assert Decimal(draft["output_tax"]) == 300
    assert Decimal(draft["net_vat_payable"]) == Decimal("119.94")
    control = draft["control"]
    assert {e["id"] for e in control["purchases"]} == {purchase["id"], str(bill.id)}
    assert {e["id"]: Decimal(e["amount"]) for e in control["other"]} == {
        other["id"]: 12,
        adjustment["id"]: -5,
    }
    assert Decimal(control["opening"]) == Decimal("30.03")
    assert Decimal(control["settlements"]) == 70
    assert Decimal(control["other_total"]) == 7
    assert Decimal(control["sales_difference"]) == 0
    assert Decimal(control["difference"]) == Decimal("-32.97")
    assert Decimal(control["closing"]) == Decimal("86.97")
    assert Decimal(control["closing"]) == (
        Decimal(control["opening"])
        + Decimal(draft["output_tax"])
        - Decimal(draft["input_tax"])
        - Decimal(control["settlements"])
        + Decimal(control["other_total"])
    )


async def test_imported_purchase_and_locked_exports(owner_client: AsyncClient):
    client = owner_client
    csv = "Date,Narration,Account,Debit,Credit\n2026-09-01,Expense,5000,100.00,\n2026-09-01,VAT,2200,15.00,\n2026-09-01,Paid,1100,,115.00\n"
    imported = await client.post(
        "/api/v1/journal-imports/commit", files={"file": ("purchase.csv", csv, "text/csv")}
    )
    assert imported.status_code == 201, imported.text
    period = await _create_period(client, START, END)
    url = PERIODS + period["id"]
    locked = (await client.post(url + "/lock")).json()["draft"]
    assert Decimal(locked["net_vat_payable"]) == -15
    assert locked["control"]["purchases"][0]["id"] == imported.json()[0]["id"]
    assert not locked["control"]["other"]
    await _journal(client, await _account_ids(client), ("5000", 200), ("2200", 30), ("1100", -230))
    assert (await client.get(url)).json()["draft"] == locked
    for path, suffix, amount in [
        (url, "", "15.00"),
        ("/api/v1/reports/vat201", RANGE[RANGE.index("?") :], "45.00"),
    ]:
        assert f"19,Total input tax,{amount}," in (await client.get(path + "/csv" + suffix)).text
        pdf = PdfReader(BytesIO((await client.get(path + "/pdf" + suffix)).content))
        assert (
            f"19\nTotal input tax\n{amount}\n20\nVAT payable / refundable\n-{amount}"
            in pdf.pages[0].extract_text()
        )


async def test_control_keeps_totals_but_scopes_live_and_frozen_journals(owner_client: AsyncClient):
    client = owner_client
    ids = await _account_ids(client)
    purchase = await _journal(client, ids, ("1300", 200), ("2200", 30), ("2100", -230))
    other = await _journal(client, ids, ("1300", 5), ("2200", -5))
    url = PERIODS + (await _create_period(client, START, END))["id"]
    role = await client.post(
        "/api/v1/roles", json={"name": "VAT clerk", "permissions": ["books.mutate"]}
    )
    email = "vat@example.com"
    await create_test_staff(client, email=email, role=role.json()["slug"])
    client.headers.pop("Authorization", None)
    assert (await authenticate_as(client, email)).status_code == 200
    for response in (
        await client.get(RANGE),
        await client.get(url),
        await client.post(url + "/lock"),
        await client.get(url),
    ):
        assert response.status_code == 200, response.text
        assert purchase["id"] not in response.text and other["id"] not in response.text
        draft = response.json().get("draft", response.json())
        assert Decimal(draft["input_tax"]) == 30
        assert draft["control"]["restricted"]
        assert draft["control"]["other"] == draft["control"]["purchases"] == []
    await _relogin_owner(client)
    control = (await client.get(url)).json()["draft"]["control"]
    assert control["purchases"][0]["id"] == purchase["id"]
    assert control["other"][0]["id"] == other["id"]


async def test_legacy_lock_does_not_recalculate_input(
    owner_client: AsyncClient, async_db: AsyncSession
):
    client = owner_client
    period = await _create_period(client, START, END)
    url = PERIODS + period["id"]
    await client.post(url + "/lock")
    row = await async_db.get(Vat201Period, uuid.UUID(period["id"]))
    row.snapshot_json = {
        k: v for k, v in row.snapshot_json.items() if k not in ("control", "fields", "field_note")
    }
    await async_db.flush()
    await _journal(client, await _account_ids(client), ("5000", 100), ("2200", 15), ("1100", -115))
    draft = (await client.get(url)).json()["draft"]
    assert Decimal(draft["input_tax"]) == 0 and draft["control"] is None
    assert draft["field_note"].startswith("As filed.")
    assert [field["number"] for field in draft["fields"]] == [None, None, None, "20"]
    assert [field["amount"] for field in draft["fields"]] == ["0.00"] * 4
    assert draft["field_note"] in (await client.get(url + "/csv")).text


async def test_payment_refund_mixed_vat_and_unmatched_output(
    owner_client: AsyncClient, async_db: AsyncSession
):
    post = LedgerPostingService(async_db).post
    for kind, code in [
        (JournalDocumentType.PAYMENT, "1100"),
        (JournalDocumentType.INVOICE, "1200"),
    ]:
        await post(
            kind,
            uuid.uuid4(),
            "Sample",
            [(code, Decimal(25), Decimal(0)), ("2200", Decimal(0), Decimal(25))],
            entry_date=datetime.date.fromisoformat(START),
        )
    mixed = await _journal(
        owner_client,
        await _account_ids(owner_client),
        ("5000", 100),
        ("2200", 15),
        ("2200", -5),
        ("1100", -110),
    )
    draft = (await owner_client.get(RANGE)).json()
    assert Decimal(draft["output_tax"]) == Decimal(draft["input_tax"]) == 0
    control = draft["control"]
    assert Decimal(control["settlements"]) == -25
    assert Decimal(control["sales_difference"]) == 25
    assert Decimal(control["closing"]) == 40
    assert [entry["id"] for entry in control["other"]] == [mixed["id"]]
    assert Decimal(control["other_total"]) == -10
