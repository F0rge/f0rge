"""Bill lines carry an account and optional input VAT; posting follows them."""

from __future__ import annotations

from decimal import Decimal

from httpx import AsyncClient


async def _supplier(client: AsyncClient, name: str) -> str:
    resp = await client.post("/api/v1/suppliers", json={"name": name, "default_currency": "ZAR"})
    assert resp.status_code == 201
    return resp.json()["id"]


async def _account(client: AsyncClient, code: str, name: str, type_: str = "expense") -> None:
    resp = await client.post("/api/v1/accounts", json={"code": code, "name": name, "type": type_})
    assert resp.status_code == 201, resp.text


async def _bill(client: AsyncClient, supplier_id: str, ref: str, lines: list[dict], **extra):
    return await client.post(
        "/api/v1/bills",
        json={
            "supplier_id": supplier_id,
            "supplier_ref": ref,
            "issue_date": "2026-09-01",
            "currency": "ZAR",
            "lines": lines,
            **extra,
        },
    )


async def _balances(client: AsyncClient) -> dict[str, Decimal]:
    return {
        account["code"]: Decimal(account["balance_zar"])
        for account in (await client.get("/api/v1/accounts")).json()
    }


async def _posting(client: AsyncClient, bill_id: str) -> list[tuple[str, str, str]]:
    journals = (await client.get("/api/v1/journals", params={"limit": 100})).json()["items"]
    entry = next(
        item
        for item in journals
        if item["document_id"] == bill_id and item["status"] == "posted" and not item["source"]
    )
    lines = (await client.get(f"/api/v1/journals/{entry['id']}")).json()["lines"]
    return sorted((line["account_code"], line["debit_zar"], line["credit_zar"]) for line in lines)


def _line(unit: str, **extra) -> dict:
    return {"description": "Item", "qty": 1, "unit_amount": unit, **extra}


async def test_an_inventory_bill_posts_exactly_as_before(owner_client: AsyncClient) -> None:
    supplier = await _supplier(owner_client, "Stock Supplier")
    bill = (await _bill(owner_client, supplier, "INV-1", [_line("1000.00")])).json()
    assert bill["amount_zar"] == "1000.00"
    assert [
        (line["account_code"], line["amount_vat"], line["vat_rate"]) for line in bill["lines"]
    ] == [("1300", "0.00", None)]
    assert await _posting(owner_client, bill["id"]) == [
        ("1300", "1000.00", "0.00"),
        ("2100", "0.00", "1000.00"),
    ]


async def test_a_rent_bill_with_vat_posts_net_vat_and_gross(owner_client: AsyncClient) -> None:
    await _account(owner_client, "6200", "Rent")
    supplier = await _supplier(owner_client, "Landlord")
    resp = await _bill(
        owner_client, supplier, "RENT-9", [_line("1000.00", account_code="6200", vat="standard")]
    )
    assert resp.status_code == 201, resp.text
    bill = resp.json()
    assert bill["amount_foreign"] == "1150.00" and bill["balance_zar"] == "1150.00"
    assert bill["lines"][0]["amount_foreign"] == "1000.00"
    assert bill["lines"][0]["amount_vat"] == "150.00"
    assert Decimal(bill["lines"][0]["vat_rate"]) == Decimal("0.15")
    assert await _posting(owner_client, bill["id"]) == [
        ("2100", "0.00", "1150.00"),
        ("2200", "150.00", "0.00"),
        ("6200", "1000.00", "0.00"),
    ]
    balances = await _balances(owner_client)
    assert (balances["6200"], balances["2200"], balances["2100"]) == (
        Decimal("1000.00"),
        Decimal("150.00"),
        Decimal("-1150.00"),
    )
    assert balances["1300"] == 0

    # What is owed is the gross: paying it settles the bill.
    pay = await owner_client.post(
        "/api/v1/payments",
        json={
            "direction": "out",
            "bill_id": bill["id"],
            "amount": "1150.00",
            "currency": "ZAR",
            "paid_on": "2026-09-05",
        },
    )
    assert pay.status_code == 201, pay.text
    assert (await owner_client.get(f"/api/v1/bills/{bill['id']}")).json()["status"] == "paid"


async def test_a_mixed_bill_rounds_per_line_and_balances(owner_client: AsyncClient) -> None:
    await _account(owner_client, "6300", "Electricity")
    supplier = await _supplier(owner_client, "Mixed Supplier")
    bill = (
        await _bill(
            owner_client,
            supplier,
            "MIX-1",
            [
                _line("100.03", vat="standard"),
                _line("0.33", account_code="6300", vat="standard"),
                _line("0.33", account_code="6300", vat="standard"),
                _line("50.00", account_code="6300"),
            ],
        )
    ).json()
    # VAT per line: 15.00 (15.0045), 0.05, 0.05 -> 15.10; gross 150.69 + 15.10.
    assert bill["amount_zar"] == "165.79"
    assert await _posting(owner_client, bill["id"]) == [
        ("1300", "100.03", "0.00"),
        ("2100", "0.00", "165.79"),
        ("2200", "15.10", "0.00"),
        ("6300", "50.66", "0.00"),
    ]


async def test_a_foreign_bill_converts_at_its_rate_and_balances(owner_client: AsyncClient) -> None:
    await _account(owner_client, "6400", "Freight")
    supplier = await _supplier(owner_client, "Shipping Line")
    bill = (
        await _bill(
            owner_client,
            supplier,
            "USD-1",
            [_line("100.01"), _line("33.33", account_code="6400", vat="standard")],
            currency="USD",
            fx_to_zar="18.3333",
        )
    ).json()
    # Gross 100.01 + 33.33 + 5.00 VAT = 138.34 USD = R 2 536.23 (rounded once).
    assert bill["amount_foreign"] == "138.34" and bill["amount_zar"] == "2536.23"
    posting = await _posting(owner_client, bill["id"])
    debits = sum(Decimal(debit) for _, debit, _ in posting)
    assert debits == Decimal("2536.23")
    assert ("2100", "0.00", "2536.23") in posting
    # 100.01 x 18.3333 = 1833.51, 33.33 x 18.3333 = 611.05, 5.00 x 18.3333 = 91.67 (sum 2536.23).
    assert ("1300", "1833.51", "0.00") in posting and ("2200", "91.67", "0.00") in posting


async def test_void_reverses_the_vat_too(owner_client: AsyncClient) -> None:
    await _account(owner_client, "6500", "Cleaning")
    supplier = await _supplier(owner_client, "Cleaner")
    bill = (
        await _bill(
            owner_client, supplier, "CLN-1", [_line("200.00", account_code="6500", vat="standard")]
        )
    ).json()
    assert (await _balances(owner_client))["2200"] == Decimal("30.00")
    assert (await owner_client.post(f"/api/v1/bills/{bill['id']}/void")).status_code == 200
    balances = await _balances(owner_client)
    assert (balances["2200"], balances["6500"], balances["2100"]) == (0, 0, 0)


async def test_bill_lines_only_use_inventory_or_own_expense_and_asset_accounts(
    owner_client: AsyncClient,
) -> None:
    await _account(owner_client, "6600", "Office")
    await _account(owner_client, "1500", "Equipment", "asset")
    await _account(owner_client, "4500", "Other income", "income")
    supplier = await _supplier(owner_client, "Picky Supplier")
    for index, code in enumerate(["1100", "1200", "2100", "2200", "4000", "5000", "4500", "9999"]):
        resp = await _bill(
            owner_client, supplier, f"BAD-{index}", [_line("10.00", account_code=code)]
        )
        assert resp.status_code == 400, (code, resp.text)
    offered = {item["code"] for item in (await owner_client.get("/api/v1/bills/accounts")).json()}
    assert {"1300", "6600", "1500"} <= offered
    assert not offered & {"1100", "1200", "2100", "2200", "4000", "5000", "4500"}
    ok = await _bill(owner_client, supplier, "GOOD", [_line("10.00", account_code="1500")])
    assert ok.status_code == 201, ok.text
