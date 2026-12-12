"""BR2: unmatch a bank line and put the books back to where they were before the match."""

from __future__ import annotations

from httpx import AsyncClient

from tests.conftest import authenticate_as, create_test_staff
from tests.test_bank_imports import _create_customer_invoice
from tests.test_bank_rules import TELEPHONE_CSV, _accounts_by_code, _create_telephone_rule
from tests.test_books_periods import _create_books_period, _reopen_books_period


async def _upload(client: AsyncClient, csv: str) -> dict:
    resp = await client.post(
        "/api/v1/bank-imports", files={"file": ("b.csv", csv.encode(), "text/csv")}
    )
    assert resp.status_code == 201, resp.text
    return resp.json()


async def _balances(client: AsyncClient) -> dict[str, str]:
    return {
        code: account["balance_zar"] for code, account in (await _accounts_by_code(client)).items()
    }


def _zero(value: str) -> bool:
    return value in ("0", "0.00")


async def _queue_ids(client: AsyncClient) -> list[str]:
    return [
        line["id"] for line in (await client.get("/api/v1/bank-imports/unmatched-lines")).json()
    ]


async def test_unmatch_voids_the_payment_the_match_recorded(owner_client: AsyncClient) -> None:
    invoice = await _create_customer_invoice(owner_client)
    statement = await _upload(
        owner_client,
        f"Date,Description,Reference,Amount\n2026-09-02,Receipt {invoice['invoice_number']},R1,1150.00\n",
    )
    url = f"/api/v1/bank-imports/{statement['id']}/lines/{statement['lines'][0]['id']}"
    matched = await owner_client.post(f"{url}/match-document", json={"invoice_id": invoice["id"]})
    assert matched.status_code == 200, matched.text
    assert matched.json()["match_created"] is True
    payment_id = matched.json()["matched_payment_id"]

    undone = await owner_client.post(f"{url}/unmatch")
    assert undone.status_code == 200, undone.text
    line = undone.json()
    assert line["matched_payment_id"] is None
    assert line["allocations"] == []
    assert line["id"] in await _queue_ids(owner_client)

    payment = (await owner_client.get("/api/v1/payments")).json()["items"][0]
    assert payment["id"] == payment_id
    assert payment["is_voided"] is True
    assert payment["is_reconciled"] is False
    reopened = (await owner_client.get(f"/api/v1/invoices/{invoice['id']}")).json()
    assert reopened["balance"] in ("1150.00", "1150")
    balances = await _balances(owner_client)
    assert _zero(balances["1100"])
    assert balances["1200"] in ("1150.00", "1150")

    events = (
        await owner_client.get(
            "/api/v1/books-events",
            params={"document_type": "bank_import", "document_id": statement["id"]},
        )
    ).json()
    assert events[-1]["note"] == (
        f"Bank line unmatched: Receipt {invoice['invoice_number']}; "
        f"voided {payment['payment_number']}."
    )
    # The line can be matched again.
    again = await owner_client.post(f"{url}/match-document", json={"invoice_id": invoice["id"]})
    assert again.status_code == 200, again.text


async def test_unmatch_keeps_a_payment_that_existed_before(owner_client: AsyncClient) -> None:
    invoice = await _create_customer_invoice(owner_client)
    payment = (
        await owner_client.post(
            "/api/v1/payments",
            json={
                "direction": "in",
                "invoice_id": invoice["id"],
                "amount": "1150.00",
                "currency": "ZAR",
                "paid_on": "2026-09-02",
            },
        )
    ).json()
    statement = await _upload(owner_client, "Date,Description,Amount\n2026-09-02,Deposit,1150.00\n")
    url = f"/api/v1/bank-imports/{statement['id']}/lines/{statement['lines'][0]['id']}"
    matched = await owner_client.post(f"{url}/match", json={"payment_id": payment["id"]})
    assert matched.status_code == 200, matched.text
    assert matched.json()["match_created"] is False

    undone = await owner_client.post(f"{url}/unmatch")
    assert undone.status_code == 200, undone.text
    kept = (await owner_client.get("/api/v1/payments")).json()["items"][0]
    assert kept["is_voided"] is False
    assert kept["is_reconciled"] is False
    assert (await _balances(owner_client))["1100"] in ("1150.00", "1150")
    # Now it can be voided by hand.
    void = await owner_client.post(
        f"/api/v1/payments/{payment['id']}/void", json={"reason": "wrong customer"}
    )
    assert void.status_code == 200, void.text


async def test_unmatch_voids_a_rule_journal_and_refuses_a_locked_period(
    owner_client: AsyncClient,
) -> None:
    accounts = await _accounts_by_code(owner_client)
    rule = await _create_telephone_rule(owner_client, accounts)
    statement = await _upload(owner_client, TELEPHONE_CSV)
    url = f"/api/v1/bank-imports/{statement['id']}/lines/{statement['lines'][0]['id']}"
    journal_id = (
        await owner_client.post(f"{url}/apply-rule", json={"rule_id": rule["id"]})
    ).json()["matched_journal_id"]

    period = await _create_books_period(owner_client, "2026-09-01", "2026-09-30")
    lock = await owner_client.post(f"/api/v1/books-periods/{period['id']}/lock")
    assert lock.status_code == 200
    refused = await owner_client.post(f"{url}/unmatch")
    assert refused.status_code == 409
    assert "locked" in refused.json()["detail"].lower()
    still = (await owner_client.get(f"/api/v1/bank-imports/{statement['id']}")).json()
    assert still["lines"][0]["matched_journal_id"] == journal_id
    await _reopen_books_period(owner_client, period["id"])

    undone = await owner_client.post(f"{url}/unmatch")
    assert undone.status_code == 200, undone.text
    assert undone.json()["matched_journal_id"] is None
    journal = (await owner_client.get(f"/api/v1/journals/{journal_id}")).json()
    assert journal["status"] == "voided"
    balances = await _balances(owner_client)
    assert _zero(balances["1100"]) and _zero(balances["5000"])
    assert (await owner_client.post(f"{url}/unmatch")).status_code == 400


async def test_till_cannot_unmatch(async_client: AsyncClient, owner_client: AsyncClient) -> None:
    statement = await _upload(owner_client, "Date,Description,Amount\n2026-09-02,Deposit,10.00\n")
    url = f"/api/v1/bank-imports/{statement['id']}/lines/{statement['lines'][0]['id']}"
    await create_test_staff(
        owner_client, email="till-unmatch@example.com", password="till-pass", role="till"
    )
    async_client.cookies.clear()
    async_client.headers.pop("Authorization", None)
    assert (await authenticate_as(async_client, "till-unmatch@example.com")).status_code == 200
    assert (await async_client.post(f"{url}/unmatch")).status_code == 403
