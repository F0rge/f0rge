from __future__ import annotations

import csv
import io

from httpx import AsyncClient

from app.services.csv_export import safe_cell
from tests.test_journals import _account_ids


def test_safe_cell_neutralises_formulas_but_keeps_numbers() -> None:
    assert safe_cell('=HYPERLINK("http://x","y")') == '\'=HYPERLINK("http://x","y")'
    assert safe_cell("+27 82 000") == "'+27 82 000"
    assert safe_cell("@SUM(A1)") == "'@SUM(A1)"
    assert safe_cell("-cmd") == "'-cmd"
    assert safe_cell("\tX") == "'\tX"
    assert safe_cell("\rX") == "'\rX"
    assert safe_cell("-125.50") == "-125.50"
    assert safe_cell("12") == "12"
    assert safe_cell(-3) == -3
    assert safe_cell("Rent = R10") == "Rent = R10"


def _rows(text: str) -> list[list[str]]:
    return [row for row in csv.reader(io.StringIO(text)) if len(row) > 1]


async def test_book_exports_neutralise_typed_text_and_keep_amounts(
    owner_client: AsyncClient,
) -> None:
    for body in (
        {"code": "6900", "name": "@Rent", "type": "expense"},
        {"code": "1190", "name": "+Till float", "type": "asset", "is_bank": True},
    ):
        assert (await owner_client.post("/api/v1/accounts", json=body)).status_code == 201
    ids = await _account_ids(owner_client)
    resp = await owner_client.post(
        "/api/v1/journals",
        json={
            "entry_date": "2026-09-01",
            "memo": '=HYPERLINK("http://x","y")',
            "status": "posted",
            "lines": [
                {"account_id": ids["6900"], "debit_zar": "125.50", "credit_zar": "0"},
                {"account_id": ids["1190"], "debit_zar": "0", "credit_zar": "125.50"},
            ],
        },
    )
    assert resp.status_code == 201, resp.text
    period = {"from": "2026-09-01", "to": "2026-09-30"}

    journals = _rows((await owner_client.get("/api/v1/reports/journals/csv", params=period)).text)
    rent = next(row for row in journals if row[6:7] == ["6900"])
    assert rent[4] == '\'=HYPERLINK("http://x","y")'
    assert rent[7] == "'@Rent"
    assert rent[8] == "125.50"

    cash = _rows((await owner_client.get("/api/v1/reports/cash-summary/csv", params=period)).text)
    till = next(row for row in cash if row[0] == "1190")
    assert till[1] == "'+Till float"
    assert till[3:] == ["125.50", "-125.50"]  # the negative net stays a number

    trial = _rows(
        (
            await owner_client.get(
                "/api/v1/reports/trial-balance/csv", params={"as_of": "2026-09-30"}
            )
        ).text
    )
    assert next(row for row in trial if row[0] == "1190")[1] == "'+Till float"
