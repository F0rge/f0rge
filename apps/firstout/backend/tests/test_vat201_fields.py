from __future__ import annotations

import csv
import datetime
from decimal import Decimal
from io import BytesIO, StringIO

from httpx import AsyncClient
from pypdf import PdfReader
from sqlalchemy.ext.asyncio import AsyncSession

from app.crud.team_settings import TeamSettingsCRUD
from app.crud.user import TeamCRUD
from tests.test_journals import _account_ids
from tests.test_vat201_control import _journal
from tests.test_vat201_periods import _create_customer, _create_invoice, _create_period

RANGE = "/api/v1/reports/vat201?from=2026-03-01&to=2026-04-30"


async def _settings(db: AsyncSession):
    team = await TeamCRUD(db).get_first()
    return await TeamSettingsCRUD(db).get_or_create_for_team(team.id)


async def test_zero_rated_sale_is_excluded_from_standard_sales(
    owner_client: AsyncClient, async_db: AsyncSession
) -> None:
    client = owner_client
    customer = await _create_customer(client, "Sample")
    await _create_invoice(client, customer, "2026-03-01", "100", "Standard sale")
    settings = await _settings(async_db)
    settings.vat_rate = Decimal("0")
    await async_db.flush()
    zero = await _create_invoice(client, customer, "2026-03-02", "200", "Zero-rated sale")
    assert Decimal(zero["vat_rate"]) == 0
    response = await client.get(RANGE)
    assert response.status_code == 200, response.text
    assert response.json()["standard_rated_supplies_ex_vat"] == "100.00"


async def test_sars_fields_follow_document_rates_and_survive_lock_and_export(
    owner_client: AsyncClient, async_db: AsyncSession, monkeypatch
) -> None:
    client = owner_client
    monkeypatch.setattr("app.services.credit_notes.shop_today", lambda: datetime.date(2026, 3, 10))
    customer = await _create_customer(client, "Sample")
    settings = await _settings(async_db)

    async def invoice(day, amount):
        return await _create_invoice(client, customer, day, amount, "Sale")

    async def credit(document):
        result = await client.post("/api/v1/credit-notes", json={"invoice_id": document["id"]})
        assert result.status_code == 201, result.text

    january = await _create_period(client, "2026-01-01", "2026-02-28")
    assert (await client.post(f"/api/v1/vat201/periods/{january['id']}/lock")).status_code == 200
    await invoice("2026-03-03", "1000")
    await credit(await invoice("2026-03-04", "100"))
    late_standard = await invoice("2026-02-15", "200")
    settings.vat_rate = Decimal("0.14")
    await async_db.flush()
    await invoice("2026-03-05", "100")
    settings.vat_rate = Decimal("0")
    await async_db.flush()
    await invoice("2026-03-06", "200")
    await credit(await invoice("2026-03-07", "50"))
    late_zero = await invoice("2026-02-18", "80")
    await _journal(
        client,
        await _account_ids(client),
        ("5000", 200),
        ("2200", 30),
        ("1100", -230),
        day="2026-03-08",
    )

    march = await _create_period(client, "2026-03-01", "2026-04-30")
    draft = march["draft"]
    expected = [
        ("1", "1495.00"),
        ("4", "195.00"),
        ("1A", "0.00"),
        ("4A", "0.00"),
        ("2", "280.00"),
        ("2A", "0.00"),
        ("3", "0.00"),
        ("12", "14.00"),
        ("13", "209.00"),
        ("14", "0.00"),
        ("14A", "0.00"),
        ("15", "30.00"),
        ("15A", "0.00"),
        ("18", "15.00"),
        ("19", "45.00"),
        ("20", "164.00"),
    ]
    assert [(field["number"], field["amount"]) for field in draft["fields"]] == expected
    assert {
        field["number"]
        for field in draft["fields"]
        if (field["note"] or "").startswith("Not recorded in Firstout")
    } == {"1A", "4A", "2A", "3", "14", "14A", "15A"}
    assert draft["output_tax"] == "194.00"
    assert draft["input_tax"] == "30.00"
    assert draft["net_vat_payable"] == "164.00"
    assert Decimal(draft["standard_rated_supplies_ex_vat"]) == 1300
    assert draft["control"]["sales_difference"] == "0.00"
    assert [
        (item["id"], item["supply_field"], item["tax_field"]) for item in draft["late_items"]
    ] == [
        (late_standard["id"], "1", "4"),
        (late_zero["id"], "2", None),
    ]
    assert (await client.get(RANGE)).json() == draft

    path = "/api/v1/vat201/periods/" + march["id"]
    assert (await client.post(path + "/lock")).json()["draft"] == draft
    await invoice("2026-03-11", "999")
    assert (await client.get(path)).json()["draft"] == draft
    csv_response = await client.get(path + "/csv")
    assert csv_response.status_code == 200
    rows = list(csv.reader(StringIO(csv_response.text)))
    all_fields = {(field["number"], field["label"]) for field in draft["fields"]}
    assert [
        (row[0], row[2]) for row in rows if len(row) == 4 and (row[0], row[1]) in all_fields
    ] == expected
    assert [
        (row[0], row[2]) for row in rows if len(row) == 4 and row[1].startswith("Late item")
    ] == [
        ("1", "230.00"),
        ("4", "30.00"),
        ("2", "80.00"),
    ]

    pdf_response = await client.get(path + "/pdf")
    assert pdf_response.status_code == 200
    pdf = " ".join(
        " ".join(
            page.extract_text() for page in PdfReader(BytesIO(pdf_response.content)).pages
        ).split()
    )
    for field in draft["fields"]:
        assert field["label"] in pdf
        assert field["amount"] in pdf
    assert late_standard["invoice_number"] in pdf
    assert late_zero["invoice_number"] in pdf
