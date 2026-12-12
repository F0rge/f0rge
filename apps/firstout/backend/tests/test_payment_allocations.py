from __future__ import annotations

from decimal import Decimal

from httpx import AsyncClient

from tests.test_ledger_payments import _account_balances

PAYMENTS = "/api/v1/payments"


async def _customer(client: AsyncClient, name: str = "Allocation Customer") -> str:
    response = await client.post("/api/v1/customers", json={"name": name})
    assert response.status_code == 201, response.text
    return response.json()["id"]


async def _invoice(client: AsyncClient, customer_id: str) -> str:
    response = await client.post(
        "/api/v1/invoices",
        json={
            "customer_id": customer_id,
            "issue_date": "2026-09-01",
            "lines": [{"description": "Desk", "qty": 1, "unit_ex_vat": "100.00"}],
        },
    )
    assert response.status_code == 201, response.text
    return response.json()["id"]


async def _assert_receivables(client: AsyncClient, expected: dict[str, str]) -> None:
    invoice_list = await client.get("/api/v1/invoices")
    assert invoice_list.status_code == 200
    invoices = {row["id"]: row for row in invoice_list.json()["items"]}
    for invoice_id, balance in expected.items():
        assert Decimal(invoices[invoice_id]["balance"]) == Decimal(balance)
    total = sum(map(Decimal, expected.values()))
    aged = await client.get("/api/v1/reports/aged-ar", params={"as_of": "2026-09-15"})
    assert aged.status_code == 200
    assert Decimal(aged.json()["total_zar"]) == total
    assert Decimal((await _account_balances(client))["1200"]) == total


async def test_receipt_allocates_three_invoices_and_can_apply_and_reverse_money_on_account(
    owner_client: AsyncClient,
) -> None:
    customer = await _customer(owner_client)
    first, second, third = [await _invoice(owner_client, customer) for _ in range(3)]
    payload = {
        "direction": "in",
        "party_id": customer,
        "amount": "300.00",
        "currency": "ZAR",
        "paid_on": "2026-09-02",
        "allocations": [
            {"document_id": first, "amount": "115.00"},
            {"document_id": second, "amount": "115.00"},
            {"document_id": third, "amount": "30.00"},
        ],
    }
    received = await owner_client.post(PAYMENTS, json=payload)
    assert received.status_code == 201, received.text
    receipt = received.json()
    assert len(receipt["allocations"]) == 3
    assert Decimal(receipt["amount_on_account"]) == 40
    path = f"{PAYMENTS}/{receipt['id']}"
    listed = await owner_client.get(PAYMENTS, params={"customer_id": customer})
    assert listed.status_code == 200
    assert [row["id"] for row in listed.json()["items"]] == [receipt["id"]]
    linked = await owner_client.get(PAYMENTS, params={"invoice_id": third})
    assert linked.json()["items"][0]["id"] == receipt["id"]
    await _assert_receivables(owner_client, {first: "0", second: "0", third: "85"})
    balances = await _account_balances(owner_client)
    assert Decimal(balances["1100"]) == 300
    assert Decimal(balances["2300"]) == -40
    journals = (await owner_client.get("/api/v1/journals")).json()["items"]
    payment_journal = next(row for row in journals if row["document_id"] == receipt["id"])
    journal = (await owner_client.get(f"/api/v1/journals/{payment_journal['id']}")).json()
    bank_lines = [row for row in journal["lines"] if row["account_code"] == "1100"]
    assert len(bank_lines) == 1
    assert Decimal(bank_lines[0]["debit_zar"]) == 300

    applied = await owner_client.post(
        f"{path}/apply-on-account",
        json={"invoice_id": third, "amount": "40.00", "applied_on": "2026-09-03"},
    )
    assert applied.status_code == 200, applied.text
    assert Decimal(applied.json()["amount_on_account"]) == 0
    application = next(row for row in applied.json()["allocations"] if row["applied_on"])
    await _assert_receivables(owner_client, {first: "0", second: "0", third: "45"})
    balances = await _account_balances(owner_client)
    assert Decimal(balances["1100"]) == 300
    assert Decimal(balances["2300"]) == 0

    refused = await owner_client.post(f"{path}/void", json={"reason": "Entered twice"})
    assert refused.status_code == 400
    assert "Undo the money on account applications" in refused.json()["detail"]
    undone = await owner_client.post(f"{path}/allocations/{application['id']}/reverse")
    assert undone.status_code == 200, undone.text
    assert Decimal(undone.json()["amount_on_account"]) == 40
    await _assert_receivables(owner_client, {first: "0", second: "0", third: "85"})

    voided = await owner_client.post(f"{path}/void", json={"reason": "Entered twice"})
    assert voided.status_code == 200, voided.text
    assert voided.json()["is_voided"]
    assert Decimal(voided.json()["amount_on_account"]) == 0
    await _assert_receivables(owner_client, {first: "115", second: "115", third: "115"})
    balances = await _account_balances(owner_client)
    assert Decimal(balances["1100"]) == 0
    assert Decimal(balances["2300"]) == 0


async def test_payment_rejects_overallocation_and_cross_customer_application(
    owner_client: AsyncClient,
) -> None:
    customer = await _customer(owner_client)
    invoice = await _invoice(owner_client, customer)
    other_invoice = await _invoice(owner_client, await _customer(owner_client, "Another Customer"))
    payload = {
        "direction": "in",
        "party_id": customer,
        "currency": "ZAR",
        "paid_on": "2026-09-02",
    }
    for total, portion, detail in (
        ("99.00", "100.00", "Allocations exceed the payment amount."),
        ("200.00", "116.00", "115.00"),
    ):
        rejected = await owner_client.post(
            PAYMENTS,
            json={
                **payload,
                "amount": total,
                "allocations": [{"document_id": invoice, "amount": portion}],
            },
        )
        assert rejected.status_code == 400, rejected.text
        assert detail in rejected.json()["detail"]

    deposit = await owner_client.post(
        PAYMENTS, json={**payload, "amount": "20.00", "allocations": []}
    )
    assert deposit.status_code == 201, deposit.text
    assert Decimal(deposit.json()["amount_on_account"]) == 20
    refused = await owner_client.post(
        f"{PAYMENTS}/{deposit.json()['id']}/apply-on-account",
        json={"invoice_id": other_invoice, "amount": "20.00", "applied_on": "2026-09-02"},
    )
    assert refused.status_code == 400
    assert refused.json()["detail"] == "Choose an invoice for the selected customer."
    await _assert_receivables(owner_client, {invoice: "115", other_invoice: "115"})
    assert Decimal((await _account_balances(owner_client))["2300"]) == -20


async def test_supplier_payment_requires_full_allocation_and_keeps_exchange_difference(
    owner_client: AsyncClient,
) -> None:
    supplier = await owner_client.post(
        "/api/v1/suppliers", json={"name": "Allocation Supplier", "default_currency": "USD"}
    )
    assert supplier.status_code == 201
    supplier_id = supplier.json()["id"]
    bills = []
    for ref, rate in (("Allocation 1", "18"), ("Allocation 2", "19")):
        bill = await owner_client.post(
            "/api/v1/bills",
            json={
                "supplier_id": supplier_id,
                "supplier_ref": ref,
                "issue_date": "2026-09-01",
                "currency": "USD",
                "fx_to_zar": rate,
                "lines": [{"description": "Supplier stock", "qty": 1, "unit_amount": "100.00"}],
            },
        )
        assert bill.status_code == 201, bill.text
        bills.append(bill.json()["id"])
    payload = {
        "direction": "out",
        "party_id": supplier_id,
        "paid_on": "2026-09-02",
        "currency": "USD",
        "fx_to_zar": "20",
        "allocations": [{"document_id": bill_id, "amount": "100"} for bill_id in bills],
    }
    refused = await owner_client.post(PAYMENTS, json={**payload, "amount": "201.00"})
    assert refused.status_code == 400
    assert refused.json()["detail"] == "Allocate the full amount to bills."
    paid = await owner_client.post(PAYMENTS, json={**payload, "amount": "200.00"})
    assert paid.status_code == 201, paid.text
    assert Decimal(paid.json()["fx_gain_loss_zar"]) == -300
    balances = await _account_balances(owner_client)
    assert Decimal(balances["1100"]) == -4000
    assert Decimal(balances["2100"]) == 0
    assert Decimal(balances["6100"]) == 300

    voided = await owner_client.post(
        f"{PAYMENTS}/{paid.json()['id']}/void", json={"reason": "Use the corrected statement"}
    )
    assert voided.status_code == 200, voided.text
    balances = await _account_balances(owner_client)
    assert Decimal(balances["1100"]) == 0
    assert Decimal(balances["2100"]) == -3700
    assert Decimal(balances["6100"]) == 0


async def test_account_ledger_names_the_party_of_a_multi_document_receipt(
    owner_client: AsyncClient,
) -> None:
    customer = await _customer(owner_client, "Ledger Party Customer")
    first, second = [await _invoice(owner_client, customer) for _ in range(2)]
    paid = await owner_client.post(
        PAYMENTS,
        json={
            "direction": "in",
            "party_id": customer,
            "amount": "230.00",
            "currency": "ZAR",
            "paid_on": "2026-09-02",
            "allocations": [
                {"document_id": first, "amount": "115.00"},
                {"document_id": second, "amount": "115.00"},
            ],
        },
    )
    assert paid.status_code == 201, paid.text
    accounts = {a["code"]: a["id"] for a in (await owner_client.get("/api/v1/accounts")).json()}
    ledger = await owner_client.get(
        f"/api/v1/accounts/{accounts['1100']}/ledger",
        params={"from": "2026-09-02", "to": "2026-09-02"},
    )
    assert ledger.status_code == 200, ledger.text
    row = next(r for r in ledger.json()["items"] if r["document_id"] == paid.json()["id"])
    assert (row["party"], Decimal(row["debit_zar"])) == ("Ledger Party Customer", Decimal("230.00"))
