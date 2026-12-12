"""S7 financial reports and VAT201 draft tests."""

from __future__ import annotations

from decimal import Decimal
from pathlib import Path

import pytest
from httpx import AsyncClient

from tests.pdf_fixture import assert_pdf_openable


async def _create_invoice(owner_client: AsyncClient, ex_vat: str = "1000.00") -> dict:
    customer_resp = await owner_client.post(
        "/api/v1/customers",
        json={"name": "Report Customer"},
    )
    assert customer_resp.status_code == 201
    resp = await owner_client.post(
        "/api/v1/invoices",
        json={
            "customer_id": customer_resp.json()["id"],
            "issue_date": "2026-09-01",
            "lines": [{"description": "Desk", "qty": 1, "unit_ex_vat": ex_vat}],
        },
    )
    assert resp.status_code == 201
    return resp.json()


async def test_unauthenticated_profit_loss_returns_401(async_client: AsyncClient) -> None:
    resp = await async_client.get(
        "/api/v1/reports/profit-loss",
        params={"from": "2026-09-01", "to": "2026-09-30"},
    )
    assert resp.status_code == 401


async def test_profit_loss_includes_sales(owner_client: AsyncClient) -> None:
    await _create_invoice(owner_client)
    resp = await owner_client.get(
        "/api/v1/reports/profit-loss",
        params={"from": "2026-09-01", "to": "2026-09-30"},
    )
    assert resp.status_code == 200
    body = resp.json()
    assert body["total_income_zar"] == "1000.00"
    sales = next(line for line in body["income"] if line["code"] == "4000")
    assert sales["amount_zar"] == "1000.00"


async def test_balance_sheet_lists_assets(owner_client: AsyncClient) -> None:
    await _create_invoice(owner_client)
    resp = await owner_client.get(
        "/api/v1/reports/balance-sheet",
        params={"as_of": "2026-09-30"},
    )
    assert resp.status_code == 200
    body = resp.json()
    codes = {line["code"] for line in body["assets"]}
    assert "1200" in codes


async def test_aged_ar_shows_unpaid_invoice(owner_client: AsyncClient) -> None:
    invoice = await _create_invoice(owner_client)
    resp = await owner_client.get(
        "/api/v1/reports/aged-ar",
        params={"as_of": "2026-09-15"},
    )
    assert resp.status_code == 200
    body = resp.json()
    assert body["total_zar"] == "1150.00"
    assert any(line["document_number"] == invoice["invoice_number"] for line in body["lines"])


async def test_vat201_draft_totals_15_percent(owner_client: AsyncClient) -> None:
    await _create_invoice(owner_client, ex_vat="1000.00")
    resp = await owner_client.get(
        "/api/v1/reports/vat201",
        params={"from": "2026-09-01", "to": "2026-09-30"},
    )
    assert resp.status_code == 200
    body = resp.json()
    assert body["standard_rated_supplies_ex_vat"] == "1000.00"
    assert body["output_tax"] == "150.00"
    assert Decimal(body["output_tax"]) == Decimal(body["standard_rated_supplies_ex_vat"]) * Decimal(
        "0.15"
    )
    assert body["net_vat_payable"] == "150.00"
    assert "eFiling" in body["disclaimer"]
    assert "SARS" in body["disclaimer"]


async def test_vat201_vendor_from_settings(owner_client: AsyncClient) -> None:
    patch = await owner_client.patch(
        "/api/v1/settings",
        json={
            "legal_name": "Vendor Legal Co",
            "vat_number": "4999888777",
        },
    )
    assert patch.status_code == 200

    await _create_invoice(owner_client, ex_vat="100.00")
    resp = await owner_client.get(
        "/api/v1/reports/vat201",
        params={"from": "2026-09-01", "to": "2026-09-30"},
    )
    assert resp.status_code == 200
    body = resp.json()
    assert body["vendor_name"] == "Vendor Legal Co"
    assert body["vendor_vat_number"] == "4999888777"


async def test_vat201_csv_download(owner_client: AsyncClient) -> None:
    await _create_invoice(owner_client)
    resp = await owner_client.get(
        "/api/v1/reports/vat201/csv",
        params={"from": "2026-09-01", "to": "2026-09-30"},
    )
    assert resp.status_code == 200
    assert "text/csv" in resp.headers["content-type"]
    assert b"VAT201 worksheet" in resp.content


async def test_vat201_pdf_download(owner_client: AsyncClient) -> None:
    await _create_invoice(owner_client)
    resp = await owner_client.get(
        "/api/v1/reports/vat201/pdf",
        params={"from": "2026-09-01", "to": "2026-09-30"},
    )
    assert resp.status_code == 200
    assert resp.headers["content-type"] == "application/pdf"
    assert_pdf_openable(resp.content)


@pytest.mark.no_db
def test_no_sars_http_client_in_firstout_backend() -> None:
    """VAT201 is a draft export only — no SARS eFiling HTTP client."""
    app_root = Path(__file__).resolve().parents[1] / "app"
    hits: list[str] = []
    for path in app_root.rglob("*.py"):
        try:
            content = path.read_text(encoding="utf-8")
        except (UnicodeDecodeError, OSError):
            continue
        if "sars.gov.za" in content:
            hits.append(str(path.relative_to(app_root)))
    assert hits == [], f"Found sars.gov.za references: {hits}"


_DATE_RANGE_REPORT_PATHS = [
    "/api/v1/reports/profit-loss",
    "/api/v1/reports/vat201",
    "/api/v1/reports/vat201/csv",
    "/api/v1/reports/vat201/pdf",
    "/api/v1/reports/sales-by-sku",
    "/api/v1/reports/sales-by-sku/csv",
    "/api/v1/reports/sku-criticality",
    "/api/v1/reports/sku-criticality/csv",
    "/api/v1/reports/sales-vat",
    "/api/v1/reports/sales-vat/csv",
    "/api/v1/reports/journals",
    "/api/v1/reports/journals/csv",
    "/api/v1/reports/cash-summary",
    "/api/v1/reports/cash-summary/csv",
]


@pytest.mark.parametrize("path", _DATE_RANGE_REPORT_PATHS)
async def test_report_rejects_start_after_end(owner_client: AsyncClient, path: str) -> None:
    resp = await owner_client.get(path, params={"from": "2026-09-30", "to": "2026-09-01"})
    assert resp.status_code == 400
    assert resp.json()["detail"] == "The start date must be on or before the end date."


@pytest.mark.parametrize("path", _DATE_RANGE_REPORT_PATHS)
async def test_report_accepts_same_day_range(owner_client: AsyncClient, path: str) -> None:
    resp = await owner_client.get(path, params={"from": "2026-09-15", "to": "2026-09-15"})
    assert resp.status_code == 200


async def test_sku_criticality_rejects_half_open_range(owner_client: AsyncClient) -> None:
    resp = await owner_client.get("/api/v1/reports/sku-criticality", params={"from": "2026-09-01"})
    assert resp.status_code == 400
    assert resp.json()["detail"] == "Provide both a start and an end date, or neither."


async def test_balance_sheet_balances_owner_equity_and_debit_liability(
    owner_client: AsyncClient,
) -> None:
    accounts = {a["code"]: a["id"] for a in (await owner_client.get("/api/v1/accounts")).json()}

    async def post(debit: str, credit: str, amount: str) -> None:
        resp = await owner_client.post(
            "/api/v1/journals",
            json={
                "entry_date": "2026-09-10",
                "status": "posted",
                "lines": [
                    {"account_id": accounts[debit], "debit_zar": amount, "credit_zar": "0.00"},
                    {"account_id": accounts[credit], "debit_zar": "0.00", "credit_zar": amount},
                ],
            },
        )
        assert resp.status_code == 201, resp.text

    await post("1100", "3000", "1000.00")  # owner capital into the bank
    await post("2200", "1100", "150.00")  # input VAT leaves VAT control in debit (refund due)

    resp = await owner_client.get("/api/v1/reports/balance-sheet", params={"as_of": "2026-09-30"})
    assert resp.status_code == 200, resp.text
    body = resp.json()
    assert Decimal(body["total_assets_zar"]) == Decimal("850.00")
    assert Decimal(body["total_liabilities_zar"]) == Decimal("-150.00")
    assert Decimal(body["equity_zar"]) == Decimal("1000.00")
    assert {line["code"]: Decimal(line["balance_zar"]) for line in body["liabilities"]} == {
        "2200": Decimal("-150.00")
    }


async def _post_pair(
    client: AsyncClient, accounts: dict, date: str, debit: str, credit: str, amount: str
):
    resp = await client.post(
        "/api/v1/journals",
        json={
            "entry_date": date,
            "status": "posted",
            "lines": [
                {"account_id": accounts[debit], "debit_zar": amount, "credit_zar": "0.00"},
                {"account_id": accounts[credit], "debit_zar": "0.00", "credit_zar": amount},
            ],
        },
    )
    assert resp.status_code == 201, resp.text


def _equity_identity(body: dict) -> None:
    parts = (
        sum(Decimal(line["balance_zar"]) for line in body["equity"])
        + Decimal(body["profit_this_year_zar"])
        + Decimal(body["profit_earlier_years_zar"])
    )
    assert parts == Decimal(body["equity_zar"])
    assert Decimal(body["total_assets_zar"]) - Decimal(body["total_liabilities_zar"]) == parts


async def test_balance_sheet_lists_equity_and_profit_by_financial_year(
    owner_client: AsyncClient,
) -> None:
    accounts = {a["code"]: a["id"] for a in (await owner_client.get("/api/v1/accounts")).json()}
    await _post_pair(owner_client, accounts, "2025-06-01", "1100", "3000", "1000.00")  # opening
    await _post_pair(
        owner_client, accounts, "2026-01-15", "1100", "4000", "500.00"
    )  # FY 2025/26 sale
    await _post_pair(
        owner_client, accounts, "2026-02-10", "5000", "1100", "120.00"
    )  # FY 2025/26 cost
    await _post_pair(owner_client, accounts, "2026-04-01", "1100", "4000", "300.00")  # this year
    await _post_pair(
        owner_client, accounts, "2026-05-01", "5000", "2100", "50.00"
    )  # this year, owed

    body = (
        await owner_client.get("/api/v1/reports/balance-sheet", params={"as_of": "2026-09-30"})
    ).json()
    assert body["financial_year_start"] == "2026-03-01"  # March, the default
    assert [
        (line["code"], line["type"], Decimal(line["balance_zar"])) for line in body["equity"]
    ] == [("3000", "equity", Decimal("1000.00"))]
    assert Decimal(body["profit_earlier_years_zar"]) == Decimal("380.00")
    assert Decimal(body["profit_this_year_zar"]) == Decimal("250.00")
    assert Decimal(body["equity_zar"]) == Decimal("1630.00")
    _equity_identity(body)

    # A team year starting in July moves the split; the totals stay the same.
    assert (
        await owner_client.patch("/api/v1/settings", json={"financial_year_start_month": 7})
    ).status_code == 200
    july = (
        await owner_client.get("/api/v1/reports/balance-sheet", params={"as_of": "2026-09-30"})
    ).json()
    assert july["financial_year_start"] == "2026-07-01"
    assert Decimal(july["profit_this_year_zar"]) == 0
    assert Decimal(july["profit_earlier_years_zar"]) == Decimal("630.00")
    _equity_identity(july)


async def test_balance_sheet_shows_a_loss_as_negative_profit(owner_client: AsyncClient) -> None:
    accounts = {a["code"]: a["id"] for a in (await owner_client.get("/api/v1/accounts")).json()}
    await _post_pair(owner_client, accounts, "2026-03-05", "1100", "3000", "200.00")
    await _post_pair(owner_client, accounts, "2026-04-05", "5000", "1100", "260.00")
    body = (
        await owner_client.get("/api/v1/reports/balance-sheet", params={"as_of": "2026-04-30"})
    ).json()
    assert Decimal(body["profit_this_year_zar"]) == Decimal("-260.00")
    assert Decimal(body["profit_earlier_years_zar"]) == 0
    assert Decimal(body["equity_zar"]) == Decimal("-60.00")
    assert Decimal(body["total_assets_zar"]) == Decimal("-60.00")
    _equity_identity(body)
