"""S6 payment tests including FX gain/loss."""

from __future__ import annotations

from tests.conftest import authenticate_as, create_test_staff

from io import BytesIO

from httpx import AsyncClient
from pypdf import PdfReader

from tests.pdf_fixture import assert_pdf_openable


async def _account_balances(owner_client: AsyncClient) -> dict[str, str]:
    resp = await owner_client.get("/api/v1/accounts")
    assert resp.status_code == 200
    return {a["code"]: a["balance_zar"] for a in resp.json()}


async def _create_customer_invoice(owner_client: AsyncClient) -> dict:
    customer_resp = await owner_client.post(
        "/api/v1/customers",
        json={"name": "Pay Customer"},
    )
    assert customer_resp.status_code == 201
    resp = await owner_client.post(
        "/api/v1/invoices",
        json={
            "customer_id": customer_resp.json()["id"],
            "issue_date": "2026-09-01",
            "lines": [{"description": "Desk", "qty": 1, "unit_ex_vat": "1000.00"}],
        },
    )
    assert resp.status_code == 201
    return resp.json()


def _pdf_text(pdf_bytes: bytes) -> str:
    reader = PdfReader(BytesIO(pdf_bytes))
    return "\n".join(page.extract_text() or "" for page in reader.pages)


async def _create_usd_bill(owner_client: AsyncClient) -> dict:
    supplier_resp = await owner_client.post(
        "/api/v1/suppliers",
        json={"name": "FX Supplier", "default_currency": "USD"},
    )
    assert supplier_resp.status_code == 201
    resp = await owner_client.post(
        "/api/v1/bills",
        json={
            "supplier_id": supplier_resp.json()["id"],
            "supplier_ref": "FX-1",
            "issue_date": "2026-09-01",
            "currency": "USD",
            "fx_to_zar": "18.00",
            "lines": [{"description": "Factory invoice", "qty": 1, "unit_amount": "100.00"}],
        },
    )
    assert resp.status_code == 201
    return resp.json()


async def test_payment_in_clears_ar(owner_client: AsyncClient) -> None:
    invoice = await _create_customer_invoice(owner_client)
    resp = await owner_client.post(
        "/api/v1/payments",
        json={
            "direction": "in",
            "invoice_id": invoice["id"],
            "amount": "1150.00",
            "currency": "ZAR",
            "paid_on": "2026-09-02",
        },
    )
    assert resp.status_code == 201
    assert resp.json()["payment_number"] == "PAY-0001"
    assert resp.json()["fx_gain_loss_zar"] == "0.00"

    balances = await _account_balances(owner_client)
    assert balances["1200"] == "0.00"
    assert balances["1100"] == "1150.00"


async def test_payment_in_pdf(owner_client: AsyncClient) -> None:
    invoice = await _create_customer_invoice(owner_client)
    resp = await owner_client.post(
        "/api/v1/payments",
        json={
            "direction": "in",
            "invoice_id": invoice["id"],
            "amount": "1150.00",
            "currency": "ZAR",
            "paid_on": "2026-09-02",
        },
    )
    assert resp.status_code == 201
    body = resp.json()
    assert body["payment_number"] == "PAY-0001"

    pdf_resp = await owner_client.get(f"/api/v1/payments/{body['id']}/pdf")
    assert pdf_resp.status_code == 200
    assert pdf_resp.headers["content-type"] == "application/pdf"
    assert_pdf_openable(pdf_resp.content)
    text = _pdf_text(pdf_resp.content)
    assert "Payment receipt" in text
    assert "PAY-0001" in text
    assert "1150.00" in text
    assert invoice["invoice_number"] in text
    assert "Received" in text


async def test_unauthenticated_payment_pdf_returns_401(async_client: AsyncClient) -> None:
    resp = await async_client.get("/api/v1/payments/00000000-0000-0000-0000-000000000001/pdf")
    assert resp.status_code == 401


async def test_books_can_create_payment(
    async_client: AsyncClient,
    owner_client: AsyncClient,
) -> None:
    invoice = await _create_customer_invoice(owner_client)
    await create_test_staff(
        owner_client,
        **{
            "email": "books-pay@example.com",
            "password": "books-password",
            "role": "books",
        },
    )

    async_client.cookies.clear()
    async_client.headers.pop("Authorization", None)
    login_resp = await authenticate_as(async_client, "books-pay@example.com")
    assert login_resp.status_code == 200

    resp = await async_client.post(
        "/api/v1/payments",
        json={
            "direction": "in",
            "invoice_id": invoice["id"],
            "amount": "1150.00",
            "currency": "ZAR",
            "paid_on": "2026-09-02",
        },
    )
    assert resp.status_code == 201


async def test_payment_out_fx_loss(owner_client: AsyncClient) -> None:
    bill = await _create_usd_bill(owner_client)
    balances = await _account_balances(owner_client)
    assert balances["1300"] == "1800.00"
    assert balances["2100"] == "-1800.00"

    resp = await owner_client.post(
        "/api/v1/payments",
        json={
            "direction": "out",
            "bill_id": bill["id"],
            "amount": "100.00",
            "currency": "USD",
            "fx_to_zar": "19.00",
            "paid_on": "2026-09-03",
        },
    )
    assert resp.status_code == 201
    body = resp.json()
    assert body["amount_zar"] == "1900.00"
    assert body["fx_gain_loss_zar"] == "-100.00"

    balances = await _account_balances(owner_client)
    assert balances["2100"] == "0.00"
    assert balances["1100"] == "-1900.00"
    assert balances["6100"] == "100.00"


async def test_payment_out_fx_gain(owner_client: AsyncClient) -> None:
    bill = await _create_usd_bill(owner_client)
    resp = await owner_client.post(
        "/api/v1/payments",
        json={
            "direction": "out",
            "bill_id": bill["id"],
            "amount": "100.00",
            "currency": "USD",
            "fx_to_zar": "17.00",
            "paid_on": "2026-09-04",
        },
    )
    assert resp.status_code == 201
    body = resp.json()
    assert body["amount_zar"] == "1700.00"
    assert body["fx_gain_loss_zar"] == "100.00"

    balances = await _account_balances(owner_client)
    assert balances["2100"] == "0.00"
    assert balances["1100"] == "-1700.00"
    assert balances["6100"] == "-100.00"


async def test_manual_cash_payment_matches_only_the_selected_account(
    owner_client: AsyncClient,
) -> None:
    invoice = await _create_customer_invoice(owner_client)
    response = await owner_client.get("/api/v1/accounts")
    accounts = {row["code"]: row["id"] for row in response.json()}
    payload = {
        "direction": "in",
        "invoice_id": invoice["id"],
        "amount": "1150.00",
        "currency": "ZAR",
        "paid_on": "2026-09-02",
        "tender": "cash",
    }
    rejected = await owner_client.post(
        "/api/v1/payments", json={**payload, "bank_account_id": accounts["4000"]}
    )
    assert rejected.status_code == 400
    assert rejected.json()["detail"] == "Choose an active bank or cash account."

    paid = await owner_client.post(
        "/api/v1/payments", json={**payload, "bank_account_id": accounts["1120"]}
    )
    assert paid.status_code == 201, paid.text
    assert paid.json()["bank_account_code"] == "1120"

    for code, expected in (("1100", 400), ("1120", 200)):
        uploaded = await owner_client.post(
            "/api/v1/bank-imports",
            data={"account_id": accounts[code]},
            files={
                "file": (
                    "statement.csv",
                    b"Date,Description,Reference,Amount\n2026-09-02,Cash received,C1,1150.00\n",
                    "text/csv",
                )
            },
        )
        assert uploaded.status_code == 201, uploaded.text
        statement = uploaded.json()
        match = await owner_client.post(
            f"/api/v1/bank-imports/{statement['id']}/lines/{statement['lines'][0]['id']}/match",
            json={"payment_id": paid.json()["id"]},
        )
        assert match.status_code == expected, match.text
        if expected == 400:
            assert match.json()["detail"] == "Payment is not posted to this bank account"
