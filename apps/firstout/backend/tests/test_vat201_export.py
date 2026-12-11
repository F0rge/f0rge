from __future__ import annotations

import csv
from io import BytesIO, StringIO

import pytest
from pypdf import PdfReader

from app.schemas.bank_import import Vat201Draft
from app.services.vat201_export import build_vat201_csv, build_vat201_pdf

pytestmark = pytest.mark.no_db

WORKSHEET_ROWS = [
    ["Description", "Amount (ZAR)"],
    ["Net invoiced sales (excl. VAT)", "2000.00"],
    ["Output VAT on net invoiced sales", "300.00"],
    ["Input VAT in this worksheet", "340.00"],
    ["Worksheet VAT balance", "-40.00"],
]


@pytest.fixture
def snapshot() -> Vat201Draft:
    return Vat201Draft.model_validate(
        {
            "period_from": "2026-07-01",
            "period_to": "2026-08-31",
            "standard_rated_supplies_ex_vat": "2000.00",
            "output_tax": "300.00",
            "input_tax": "340.00",
            "net_vat_payable": "-40.00",
            "invoice_count": 2,
            "credit_note_count": 1,
            "disclaimer": "Draft for manual entry into SARS eFiling only.",
        }
    )


def test_csv_exports_worksheet_labels_and_snapshot_amounts(snapshot: Vat201Draft) -> None:
    rows = list(csv.reader(StringIO(build_vat201_csv(snapshot).decode("utf-8"))))
    start = rows.index(["Description", "Amount (ZAR)"])
    assert rows[start : start + len(WORKSHEET_ROWS)] == WORKSHEET_ROWS
    assert rows[0] == ["VAT201 worksheet"]
    assert ["Reconcile these totals before completing your return in SARS eFiling."] in rows
    assert [snapshot.disclaimer] not in rows


def test_pdf_exports_worksheet_labels_and_snapshot_amounts(snapshot: Vat201Draft) -> None:
    pdf = PdfReader(BytesIO(build_vat201_pdf(snapshot)))
    lines = pdf.pages[0].extract_text().splitlines()
    start = lines.index("Description")
    expected = [cell for row in WORKSHEET_ROWS for cell in row]
    assert lines[start : start + len(expected)] == expected
    assert "Field" not in lines
    assert lines[0] == "VAT201 worksheet"
    assert "Reconcile these totals before completing your return in SARS eFiling." in lines
    assert snapshot.disclaimer not in lines
