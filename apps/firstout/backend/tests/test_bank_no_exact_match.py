"""BR6: a bank line with no exact-amount match still has a way to be reconciled."""

from __future__ import annotations

from decimal import Decimal

from httpx import AsyncClient
from sqlalchemy.ext.asyncio import AsyncSession

from tests.test_bank_document_match import (
    _balances,
    _invoice,
    _payment_lines,
    _upload,
    _zar_bill,
)


async def _fee_account(client: AsyncClient) -> dict:
    resp = await client.post(
        "/api/v1/accounts", json={"code": "6201", "name": "Bank fees", "type": "expense"}
    )
    assert resp.status_code == 201, resp.text
    return resp.json()


def _url(statement: dict) -> str:
    return f"/api/v1/bank-imports/{statement['id']}/lines/{statement['lines'][0]['id']}"


async def test_create_journal_codes_a_line_with_no_document(owner_client: AsyncClient) -> None:
    fees = await _fee_account(owner_client)
    accounts = {a["code"]: a for a in (await owner_client.get("/api/v1/accounts")).json()}
    statement = await _upload(
        owner_client, "Date,Description,Reference,Amount\n2026-09-30,MONTHLY FEE,F1,-85.00\n"
    )
    url = _url(statement)

    refused = await owner_client.post(
        f"{url}/journal", json={"account_id": accounts["2100"]["id"], "memo": "Fee"}
    )
    assert refused.status_code == 400
    assert refused.json()["detail"].endswith("Use Match to settle an invoice or bill.")

    coded = await owner_client.post(
        f"{url}/journal", json={"account_id": fees["id"], "memo": "September bank fee"}
    )
    assert coded.status_code == 200, coded.text
    line = coded.json()
    assert line["matched_journal_id"] is not None
    assert line["match_created"] is True
    journal = (await owner_client.get(f"/api/v1/journals/{line['matched_journal_id']}")).json()
    assert journal["memo"] == "September bank fee"
    assert journal["source"] == "bank-line"
    assert {
        row["account_code"]: (row["debit_zar"], row["credit_zar"]) for row in journal["lines"]
    } == {
        "6201": ("85.00", "0.00"),
        "1100": ("0.00", "85.00"),
    }
    assert (await owner_client.get("/api/v1/bank-imports/unmatched-lines")).json() == []

    # Unmatch voids it again, as for a bank rule.
    undone = await owner_client.post(f"{url}/unmatch")
    assert undone.status_code == 200, undone.text
    balances = await _balances(owner_client)
    assert Decimal(balances["6201"]) == 0 and Decimal(balances["1100"]) == 0


async def test_any_open_document_is_offered_and_split_covers_a_larger_line(
    owner_client: AsyncClient,
) -> None:
    first = await _invoice(owner_client, "Larger Line Customer", "1000.00")  # 1150.00
    second = await _invoice(owner_client, "Larger Line Customer Two", "500.00")  # 575.00
    statement = await _upload(
        owner_client, "Date,Description,Reference,Amount\n2026-09-05,EFT two invoices,R,1725.00\n"
    )
    line = statement["lines"][0]
    # Both documents are smaller than the line; before, neither was suggested.
    suggested = {item["document_number"]: item for item in line["document_suggestions"]}
    assert set(suggested) >= {first["invoice_number"], second["invoice_number"]}
    assert suggested[first["invoice_number"]]["reason"].startswith("less than the bank line")
    assert not any(item["auto_match"] for item in line["document_suggestions"])

    candidates = (await owner_client.get(f"{_url(statement)}/match-candidates")).json()
    assert {item["document_number"] for item in candidates["documents"]} >= {
        first["invoice_number"],
        second["invoice_number"],
    }

    split = await owner_client.post(
        f"{_url(statement)}/split",
        json={
            "allocations": [
                {"invoice_id": first["id"], "amount": "1150.00"},
                {"invoice_id": second["id"], "amount": "575.00"},
            ]
        },
    )
    assert split.status_code == 200, split.text
    for invoice in (first, second):
        detail = (await owner_client.get(f"/api/v1/invoices/{invoice['id']}")).json()
        assert Decimal(detail["balance"]) == 0


async def test_exact_match_still_ranks_first(owner_client: AsyncClient) -> None:
    larger = await _invoice(owner_client, "Ranking Larger", "2000.00")
    exact = await _invoice(owner_client, "Ranking Exact", "1000.00")
    smaller = await _invoice(owner_client, "Ranking Smaller", "100.00")
    statement = await _upload(
        owner_client,
        f"Date,Description,Reference,Amount\n2026-09-02,Receipt {exact['invoice_number']},R,1150.00\n",
    )
    suggestions = statement["lines"][0]["document_suggestions"]
    assert suggestions[0]["document_number"] == exact["invoice_number"]
    assert suggestions[0]["auto_match"] is True
    assert {item["document_number"] for item in suggestions[1:]} >= {
        larger["invoice_number"],
        smaller["invoice_number"],
    }


async def test_settle_an_invoice_and_send_a_kept_fee_to_an_account(
    owner_client: AsyncClient, async_db: AsyncSession
) -> None:
    fees = await _fee_account(owner_client)
    invoice = await _invoice(owner_client, "Fee Kept Customer", "1000.00")  # 1150.00
    statement = await _upload(
        owner_client, "Date,Description,Reference,Amount\n2026-09-02,EFT less fee,R,1145.00\n"
    )
    matched = await owner_client.post(
        f"{_url(statement)}/match-document",
        json={"invoice_id": invoice["id"], "difference_account_id": fees["id"]},
    )
    assert matched.status_code == 200, matched.text
    payment_id = matched.json()["matched_payment_id"]
    assert await _payment_lines(async_db, payment_id) == [
        ("1100", "1145.00", "0.00"),
        ("1200", "0.00", "1150.00"),
        ("6201", "5.00", "0.00"),
    ]
    detail = (await owner_client.get(f"/api/v1/invoices/{invoice['id']}")).json()
    assert Decimal(detail["balance"]) == 0
    balances = await _balances(owner_client)
    assert balances["1100"] == "1145.00"
    assert Decimal(balances["1200"]) == 0

    # Unmatch reverses the whole entry, fee included.
    assert (await owner_client.post(f"{_url(statement)}/unmatch")).status_code == 200
    balances = await _balances(owner_client)
    assert Decimal(balances["1100"]) == 0 and Decimal(balances["6201"]) == 0
    assert balances["1200"] == "1150.00"


async def test_settle_a_bill_when_the_bank_charged_a_fee_on_top(
    owner_client: AsyncClient, async_db: AsyncSession
) -> None:
    fees = await _fee_account(owner_client)
    bill = await _zar_bill(owner_client, "Fee On Top Supplier", "1000.00")
    owing = Decimal(bill["amount_zar"])
    statement = await _upload(
        owner_client,
        f"Date,Description,Reference,Amount\n2026-09-03,Supplier EFT,R,-{owing + 5:.2f}\n",
    )
    url = _url(statement)
    # Without a difference account the line is more than the bill owes.
    assert (
        await owner_client.post(f"{url}/match-document", json={"bill_id": bill["id"]})
    ).status_code == 400
    matched = await owner_client.post(
        f"{url}/match-document",
        json={"bill_id": bill["id"], "difference_account_id": fees["id"]},
    )
    assert matched.status_code == 200, matched.text
    assert await _payment_lines(async_db, matched.json()["matched_payment_id"]) == [
        ("1100", "0.00", f"{owing + 5:.2f}"),
        ("2100", f"{owing:.2f}", "0.00"),
        ("6201", "5.00", "0.00"),
    ]
    detail = (await owner_client.get(f"/api/v1/bills/{bill['id']}")).json()
    assert Decimal(detail["balance_zar"]) == 0
