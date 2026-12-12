"""Suggest and match bank lines to open invoices and bills."""

from __future__ import annotations

from dataclasses import replace
from datetime import date
from decimal import Decimal
from typing import Optional
from uuid import UUID, uuid4

import pytest
from httpx import AsyncClient
from sqlalchemy import event, select, text
from sqlalchemy.exc import IntegrityError
from sqlalchemy.ext.asyncio import AsyncSession

from app.models.account import Account
from app.models.journal import JournalDocumentType, JournalEntry, JournalLine
from app.models.payment import Payment
from app.services.bank_match_rank import OpenDocument, rank_documents, unique_auto_match


def test_exact_reference_ranks_above_a_partial_name_match() -> None:
    exact_id = uuid4()
    partial_id = uuid4()
    documents = [
        OpenDocument(
            kind="invoice",
            document_id=partial_id,
            number="INV-0002",
            contact_name="Partial Customer",
            outstanding_zar=Decimal("2000.00"),
            issue_date=date(2026, 9, 1),
            currency="ZAR",
            outstanding_foreign=Decimal("2000.00"),
            fx_to_zar=Decimal("1"),
        ),
        OpenDocument(
            kind="invoice",
            document_id=exact_id,
            number="INV-0001",
            contact_name="Exact Customer",
            outstanding_zar=Decimal("1150.00"),
            issue_date=date(2026, 9, 1),
            currency="ZAR",
            outstanding_foreign=Decimal("1150.00"),
            fx_to_zar=Decimal("1"),
        ),
    ]
    ranked = rank_documents(
        amount_zar=Decimal("1150.00"),
        transaction_date=date(2026, 9, 2),
        description="EFT from Partial Customer INV-0001",
        reference="REF",
        documents=documents,
    )
    assert [item.document.number for item in ranked] == ["INV-0001", "INV-0002"]
    assert ranked[0].exact_amount is True
    assert ranked[0].confidence > ranked[1].confidence
    assert ranked[0].auto_match is True
    assert ranked[1].auto_match is False
    assert "exact outstanding balance" in ranked[0].reason
    assert "part of the outstanding balance" in ranked[1].reason
    chosen = unique_auto_match(ranked)
    assert chosen is not None
    assert chosen.document.document_id == exact_id


def test_two_exact_references_are_not_an_automatic_match() -> None:
    documents = [
        OpenDocument(
            kind="invoice",
            document_id=uuid4(),
            number="INV-0001",
            contact_name="A",
            outstanding_zar=Decimal("100.00"),
            issue_date=date(2026, 9, 1),
            currency="ZAR",
            outstanding_foreign=Decimal("100.00"),
            fx_to_zar=Decimal("1"),
        ),
        OpenDocument(
            kind="invoice",
            document_id=uuid4(),
            number="INV-0001-OLD",
            contact_name="B",
            outstanding_zar=Decimal("100.00"),
            issue_date=date(2026, 9, 1),
            currency="ZAR",
            outstanding_foreign=Decimal("100.00"),
            fx_to_zar=Decimal("1"),
        ),
    ]
    ranked = rank_documents(
        amount_zar=Decimal("100.00"),
        transaction_date=date(2026, 9, 2),
        description="Pay INV-0001 and INV-0001-OLD",
        reference=None,
        documents=documents,
    )
    assert unique_auto_match(ranked) is None


@pytest.mark.no_db
def test_reference_must_contain_the_full_document_number() -> None:
    invoice = OpenDocument(
        kind="invoice",
        document_id=uuid4(),
        number="INV-0001",
        contact_name="Example Customer",
        outstanding_zar=Decimal("100.00"),
        issue_date=date(2026, 9, 1),
        currency="ZAR",
        outstanding_foreign=Decimal("100.00"),
        fx_to_zar=Decimal("1"),
    )
    extended = replace(invoice, document_id=uuid4(), number="INV-0001-OLD")
    ranked = rank_documents(
        amount_zar=Decimal("100.00"),
        transaction_date=date(2026, 9, 2),
        description="Bank transfer",
        reference="(inv-0001-old)",
        documents=[invoice, extended],
    )
    assert [item.document.number for item in ranked if item.auto_match] == ["INV-0001-OLD"]


async def _invoice(owner_client: AsyncClient, name: str, unit_ex_vat: str) -> dict:
    customer = await owner_client.post("/api/v1/customers", json={"name": name})
    assert customer.status_code == 201
    invoice = await owner_client.post(
        "/api/v1/invoices",
        json={
            "customer_id": customer.json()["id"],
            "issue_date": "2026-09-01",
            "lines": [{"description": "Desk", "qty": 1, "unit_ex_vat": unit_ex_vat}],
        },
    )
    assert invoice.status_code == 201
    return invoice.json()


async def _zar_bill(
    owner_client: AsyncClient, name: str, unit_amount: str, *, approval_status: str = "approved"
) -> dict:
    supplier = await owner_client.post(
        "/api/v1/suppliers",
        json={"name": name, "default_currency": "ZAR"},
    )
    assert supplier.status_code == 201
    bill = await owner_client.post(
        "/api/v1/bills",
        json={
            "supplier_id": supplier.json()["id"],
            "supplier_ref": "LOCAL",
            "issue_date": "2026-09-01",
            "currency": "ZAR",
            "approval_status": approval_status,
            "lines": [{"description": "Timber", "qty": 1, "unit_amount": unit_amount}],
        },
    )
    assert bill.status_code == 201
    return bill.json()


async def _upload(
    owner_client: AsyncClient, csv_text: str, *, account_code: Optional[str] = None
) -> dict:
    form = {}
    if account_code is not None:
        accounts = await owner_client.get("/api/v1/accounts")
        assert accounts.status_code == 200
        form["account_id"] = next(a["id"] for a in accounts.json() if a["code"] == account_code)
    resp = await owner_client.post(
        "/api/v1/bank-imports",
        data=form,
        files={"file": ("bank.csv", csv_text.encode(), "text/csv")},
    )
    assert resp.status_code == 201
    return resp.json()


def _line(bank_import: dict, amount: str) -> dict:
    return next(line for line in bank_import["lines"] if line["amount_zar"] == amount)


async def _balances(owner_client: AsyncClient) -> dict[str, str]:
    resp = await owner_client.get("/api/v1/accounts")
    assert resp.status_code == 200
    return {account["code"]: account["balance_zar"] for account in resp.json()}


async def _payment_lines(async_db: AsyncSession, payment_id: str) -> list[tuple[str, str, str]]:
    rows = (
        await async_db.execute(
            select(Account.code, JournalLine.debit_zar, JournalLine.credit_zar)
            .join(JournalLine, JournalLine.account_id == Account.id)
            .join(JournalEntry, JournalEntry.id == JournalLine.entry_id)
            .where(
                JournalEntry.document_type == JournalDocumentType.PAYMENT,
                JournalEntry.document_id == UUID(payment_id),
            )
        )
    ).all()
    return sorted((code, f"{debit:.2f}", f"{credit:.2f}") for code, debit, credit in rows)


async def test_suggestions_rank_exact_invoice_and_bill(
    owner_client: AsyncClient,
) -> None:
    exact = await _invoice(owner_client, "Exact Rank Customer", "1000.00")
    await _invoice(owner_client, "Partial Rank Customer", "2000.00")
    bill = await _zar_bill(owner_client, "Rank Supplier", "100.00")
    uploaded = await _upload(
        owner_client,
        "\n".join(
            [
                "Date,Description,Reference,Amount",
                f"2026-09-02,EFT {exact['invoice_number']},REF1,{exact['total_inc_vat']}",
                f"2026-09-03,Pay {bill['bill_number']},REF2,-{bill['amount_zar']}",
                "2026-09-04,Partial Rank Customer deposit,REF3,400.00",
            ]
        ),
    )
    money_in = _line(uploaded, exact["total_inc_vat"])
    assert money_in["document_suggestions"][0]["document_number"] == exact["invoice_number"]
    assert money_in["document_suggestions"][0]["auto_match"] is True
    assert (
        money_in["document_suggestions"][0]["confidence"]
        > money_in["document_suggestions"][1]["confidence"]
    )
    assert "exact outstanding balance" in money_in["document_suggestions"][0]["reason"]

    money_out = _line(uploaded, f"-{bill['amount_zar']}")
    assert money_out["document_suggestions"][0]["kind"] == "bill"
    assert money_out["document_suggestions"][0]["document_number"] == bill["bill_number"]
    assert money_out["document_suggestions"][0]["auto_match"] is True

    partial = _line(uploaded, "400.00")
    assert partial["document_suggestions"][0]["auto_match"] is False
    assert "part of the outstanding balance" in partial["document_suggestions"][0]["reason"]


@pytest.mark.parametrize("account_code", ["1100", "1120"])
async def test_match_document_posts_a_partial_payment(
    owner_client: AsyncClient, async_db: AsyncSession, account_code: str
) -> None:
    invoice = await _invoice(owner_client, "Partial Match Customer", "1000.00")
    uploaded = await _upload(
        owner_client,
        "Date,Description,Reference,Amount\n2026-09-02,Part payment,REF,400.00\n",
        account_code=account_code,
    )
    line = uploaded["lines"][0]
    matched = await owner_client.post(
        f"/api/v1/bank-imports/{uploaded['id']}/lines/{line['id']}/match-document",
        json={"invoice_id": invoice["id"]},
    )
    assert matched.status_code == 200
    body = matched.json()
    assert body["matched_payment_id"] is not None
    assert body["allocations"][0]["document_number"] == invoice["invoice_number"]
    assert body["allocations"][0]["amount_zar"] == "400.00"

    detail = await owner_client.get(f"/api/v1/invoices/{invoice['id']}")
    assert detail.json()["payment_status"] == "partially_paid"
    assert detail.json()["balance"] == "750.00"
    balances = await _balances(owner_client)
    assert balances[account_code] == "400.00"
    assert Decimal(balances["1120" if account_code == "1100" else "1100"]) == 0
    assert balances["1200"] == "750.00"
    assert await _payment_lines(async_db, body["matched_payment_id"]) == [
        (account_code, "400.00", "0.00"),
        ("1200", "0.00", "400.00"),
    ]


async def test_match_bill_credits_the_statement_account(owner_client: AsyncClient) -> None:
    bill = await _zar_bill(owner_client, "Card Supplier", "100.00")
    uploaded = await _upload(
        owner_client,
        f"Date,Description,Reference,Amount\n2026-09-02,Supplier payment,REF,-{bill['amount_zar']}\n",
        account_code="1110",
    )
    line = uploaded["lines"][0]
    matched = await owner_client.post(
        f"/api/v1/bank-imports/{uploaded['id']}/lines/{line['id']}/match-document",
        json={"bill_id": bill["id"]},
    )
    assert matched.status_code == 200, matched.text
    assert matched.json()["matched_payment_id"] is not None
    balances = await _balances(owner_client)
    assert balances["1110"] == f"-{bill['amount_zar']}"
    assert Decimal(balances["1100"]) == 0
    assert Decimal(balances["2100"]) == 0


@pytest.mark.parametrize("auto_match", [False, True], ids=["manual", "auto"])
@pytest.mark.parametrize(
    ("bill_rate", "statement_amount", "expected_status"),
    # BR8: the statement amount is what the foreign remainder cost, so a final match settles
    # at the statement's rate even when the bill's own rate rounds to another cent.
    [("18.35", "1833.16", 200), ("18.30", "1828.17", 200)],
    ids=["rate-rounds-differently", "cash-exact"],
)
async def test_final_foreign_bill_match_requires_actual_statement_cents(
    owner_client: AsyncClient,
    async_db: AsyncSession,
    auto_match: bool,
    bill_rate: str,
    statement_amount: str,
    expected_status: int,
) -> None:
    supplier = await owner_client.post(
        "/api/v1/suppliers", json={"name": "FX Supplier", "default_currency": "USD"}
    )
    assert supplier.status_code == 201
    created = await owner_client.post(
        "/api/v1/bills",
        json={
            "supplier_id": supplier.json()["id"],
            "supplier_ref": "FX-FINAL",
            "currency": "USD",
            "fx_to_zar": bill_rate,
            "issue_date": "2026-09-01",
            "lines": [{"description": "Timber", "qty": 1, "unit_amount": "100.00"}],
        },
    )
    assert created.status_code == 201, created.text
    bill = created.json()
    bill_url = f"/api/v1/bills/{bill['id']}"
    partial = await owner_client.post(
        "/api/v1/payments",
        json={
            "direction": "out",
            "bill_id": bill["id"],
            "amount": "0.10",
            "currency": "USD",
            "fx_to_zar": "19.00",
            "paid_on": "2026-09-01",
        },
    )
    assert partial.status_code == 201, partial.text
    assert Decimal(partial.json()["fx_gain_loss_zar"]) < 0
    before = (await owner_client.get(bill_url)).json()
    assert before["balance_zar"] == statement_amount
    uploaded = await _upload(
        owner_client,
        "Date,Description,Reference,Amount\n"
        f"2026-09-02,Final settlement,{bill['bill_number']},-{statement_amount}\n",
        account_code="1110",
    )
    line_id = uploaded["lines"][0]["id"]
    import_url = f"/api/v1/bank-imports/{uploaded['id']}"
    if auto_match:
        preview = await owner_client.post("/api/v1/bank-imports/auto-match/preview")
        assert preview.status_code == 200
        targets = [row for row in preview.json()["matches"] if row["line_id"] == line_id]
        assert len(targets) == 1 and targets[0]["document_id"] == bill["id"]
        matched = await owner_client.post(
            "/api/v1/bank-imports/auto-match/confirm", json=_confirm_payload(targets)
        )
    else:
        matched = await owner_client.post(
            f"{import_url}/lines/{line_id}/match-document", json={"bill_id": bill["id"]}
        )
    assert matched.status_code == expected_status, matched.text
    line = (await owner_client.get(import_url)).json()["lines"][0]
    detail = (await owner_client.get(bill_url)).json()
    balances = await _balances(owner_client)
    payments = (await owner_client.get(f"/api/v1/payments?bill_id={bill['id']}")).json()["items"]
    assert balances["1100"] == "-1.90"

    if expected_status == 400:
        assert "R 1 833.17" in matched.json()["detail"]
        assert line["matched_payment_id"] is None and line["allocations"] == []
        assert detail["balance_foreign"] == "99.90"
        assert detail["balance_zar"] == statement_amount
        assert Decimal(balances["1110"]) == 0
        assert [payment["id"] for payment in payments] == [partial.json()["id"]]
        return

    final = next(payment for payment in payments if payment["id"] == line["matched_payment_id"])
    assert line["allocations"][0]["amount_zar"] == statement_amount
    assert final["is_reconciled"] is True
    assert final["fx_gain_loss_zar"] == "0.00"
    assert detail["balance_foreign"] == detail["balance_zar"] == "0.00"
    assert balances["1110"] == f"-{statement_amount}"
    assert await _payment_lines(async_db, final["id"]) == [
        ("1110", "0.00", statement_amount),
        ("2100", statement_amount, "0.00"),
    ]


async def test_split_one_bank_line_across_two_invoices(
    owner_client: AsyncClient, async_db: AsyncSession
) -> None:
    first = await _invoice(owner_client, "Split One", "400.00")
    second = await _invoice(owner_client, "Split Two", "600.00")
    total = Decimal(first["total_inc_vat"]) + Decimal(second["total_inc_vat"])
    uploaded = await _upload(
        owner_client,
        f"Date,Description,Reference,Amount\n2026-09-02,Combined receipt,REF,{total:.2f}\n",
        account_code="1120",
    )
    line = uploaded["lines"][0]
    matched = await owner_client.post(
        f"/api/v1/bank-imports/{uploaded['id']}/lines/{line['id']}/split",
        json={
            "allocations": [
                {"invoice_id": first["id"], "amount": first["total_inc_vat"]},
                {"invoice_id": second["id"], "amount": second["total_inc_vat"]},
            ]
        },
    )
    assert matched.status_code == 200
    body = matched.json()
    assert body["matched_payment_id"] is not None
    assert sorted(item["amount_zar"] for item in body["allocations"]) == sorted(
        [first["total_inc_vat"], second["total_inc_vat"]]
    )
    for invoice in (first, second):
        detail = await owner_client.get(f"/api/v1/invoices/{invoice['id']}")
        assert detail.json()["payment_status"] == "paid"
        assert detail.json()["balance"] == "0.00"
    balances = await _balances(owner_client)
    assert balances["1120"] == f"{total:.2f}"
    assert Decimal(balances["1100"]) == 0
    assert balances["1200"] == "0.00"
    for allocation in body["allocations"]:
        lines = await _payment_lines(async_db, allocation["payment_id"])
        debit = next(row for row in lines if row[0] == "1120")
        credit = next(row for row in lines if row[0] == "1200")
        assert debit[1] == allocation["amount_zar"]
        assert credit[2] == allocation["amount_zar"]


async def test_auto_match_preview_does_not_post_until_confirm(
    owner_client: AsyncClient,
) -> None:
    invoice = await _invoice(owner_client, "Auto Match Customer", "1000.00")
    await _invoice(owner_client, "Not Auto Customer", "1000.00")
    uploaded = await _upload(
        owner_client,
        "\n".join(
            [
                "Date,Description,Reference,Amount",
                f"2026-09-02,Thanks {invoice['invoice_number']},REF,{invoice['total_inc_vat']}",
                "2026-09-04,Loose deposit,REF2,400.00",
            ]
        ),
        account_code="1140",
    )
    before = await owner_client.get("/api/v1/payments")
    assert before.status_code == 200
    preview = await owner_client.post("/api/v1/bank-imports/auto-match/preview")
    assert preview.status_code == 200
    matches = preview.json()["matches"]
    assert len(matches) == 1
    assert matches[0]["document_number"] == invoice["invoice_number"]
    assert matches[0]["line_id"] == _line(uploaded, invoice["total_inc_vat"])["id"]
    after_preview = await owner_client.get("/api/v1/payments")
    assert after_preview.json()["items"] == before.json()["items"]

    confirmed = await owner_client.post(
        "/api/v1/bank-imports/auto-match/confirm",
        json=_confirm_payload(matches),
    )
    assert confirmed.status_code == 200
    assert len(confirmed.json()["applied"]) == 1
    assert confirmed.json()["skipped"] == []
    detail = await owner_client.get(f"/api/v1/invoices/{invoice['id']}")
    assert detail.json()["payment_status"] == "paid"
    balances = await _balances(owner_client)
    assert balances["1140"] == invoice["total_inc_vat"]
    assert Decimal(balances["1100"]) == 0
    assert balances["1200"] == invoice["total_inc_vat"]

    again = await owner_client.post(
        "/api/v1/bank-imports/auto-match/confirm",
        json=_confirm_payload(matches),
    )
    assert again.status_code == 200
    assert again.json()["applied"] == []
    assert again.json()["skipped"]


async def test_refused_bill_split_leaves_no_payments_and_can_retry(
    owner_client: AsyncClient,
) -> None:
    first = await _zar_bill(owner_client, "Approved Split Supplier", "100.00")
    second = await _zar_bill(
        owner_client, "Draft Split Supplier", "200.00", approval_status="draft"
    )
    uploaded = await _upload(
        owner_client,
        "Date,Description,Reference,Amount\n2026-09-02,Combined payment,REF,-300.00\n",
    )
    url = f"/api/v1/bank-imports/{uploaded['id']}"
    split_url = f"{url}/lines/{uploaded['lines'][0]['id']}/split"
    request = {
        "allocations": [
            {"bill_id": first["id"], "amount": "100.00"},
            {"bill_id": second["id"], "amount": "200.00"},
        ]
    }
    balances_before = await _balances(owner_client)
    refused = await owner_client.post(split_url, json=request)
    assert refused.status_code == 400, refused.text
    assert "Approve this bill" in refused.json()["detail"]
    assert (await owner_client.get("/api/v1/payments")).json()["items"] == []
    assert (await owner_client.get(f"/api/v1/bills/{first['id']}")).json()[
        "amount_paid_zar"
    ] == "0.00"
    assert await _balances(owner_client) == balances_before
    line = (await owner_client.get(url)).json()["lines"][0]
    assert line["matched_payment_id"] is None
    assert line["allocations"] == []

    approved = await owner_client.post(f"/api/v1/bills/{second['id']}/approve")
    assert approved.status_code == 200, approved.text
    retried = await owner_client.post(split_url, json=request)
    assert retried.status_code == 200, retried.text
    allocations = retried.json()["allocations"]
    assert {item["document_number"] for item in allocations} == {
        first["bill_number"],
        second["bill_number"],
    }
    payments = (await owner_client.get("/api/v1/payments")).json()["items"]
    assert len(payments) == 2
    assert all(payment["is_reconciled"] for payment in payments)


async def test_auto_match_confirm_leaves_batch_unmatched_when_a_later_date_is_locked(
    owner_client: AsyncClient,
) -> None:
    first = await _invoice(owner_client, "Open Period Customer", "100.00")
    second = await _invoice(owner_client, "Locked Period Customer", "200.00")
    uploaded = await _upload(
        owner_client,
        "Date,Description,Reference,Amount\n"
        f"2026-09-02,Receipt {first['invoice_number']},REF1,115.00\n"
        f"2026-09-03,Receipt {second['invoice_number']},REF2,230.00\n",
    )
    period = await owner_client.post(
        "/api/v1/books-periods",
        json={"period_from": "2026-09-03", "period_to": "2026-09-03"},
    )
    assert period.status_code == 201, period.text
    period_url = f"/api/v1/books-periods/{period.json()['id']}"
    locked = await owner_client.post(f"{period_url}/lock")
    assert locked.status_code == 200, locked.text
    confirm_url = "/api/v1/bank-imports/auto-match/confirm"
    line_ids = [line["id"] for line in uploaded["lines"]]
    preview = (await owner_client.post("/api/v1/bank-imports/auto-match/preview")).json()["matches"]
    payload = _confirm_payload(preview)
    payload["line_ids"] = line_ids
    balances_before = await _balances(owner_client)

    refused = await owner_client.post(confirm_url, json=payload)
    assert refused.status_code == 409, refused.text
    assert "Books period is locked" in refused.json()["detail"]
    assert (await owner_client.get("/api/v1/payments")).json()["items"] == []
    assert await _balances(owner_client) == balances_before
    for invoice in (first, second):
        detail = await owner_client.get(f"/api/v1/invoices/{invoice['id']}")
        assert detail.json()["balance"] == invoice["total_inc_vat"]
    bank_import = await owner_client.get(f"/api/v1/bank-imports/{uploaded['id']}")
    for line in bank_import.json()["lines"]:
        assert line["matched_payment_id"] is None
        assert line["allocations"] == []

    reopened = await owner_client.post(f"{period_url}/reopen", json={"reason": "Test retry"})
    assert reopened.status_code == 200, reopened.text
    retried = await owner_client.post(confirm_url, json=payload)
    assert retried.status_code == 200, retried.text
    assert [item["line_id"] for item in retried.json()["applied"]] == line_ids
    assert retried.json()["skipped"] == []
    payments = (await owner_client.get("/api/v1/payments")).json()["items"]
    assert len(payments) == 2
    assert all(payment["is_reconciled"] for payment in payments)


async def test_auto_match_binds_referenced_payment_without_posting_again(
    owner_client: AsyncClient,
) -> None:
    invoice = await _invoice(owner_client, "Existing Receipt", "1000.00")
    competing = await _invoice(owner_client, "Competing Invoice", "1000.00")
    payments = "/api/v1/payments"
    for paid_on in ("2026-09-11", "2026-09-01"):
        created = await owner_client.post(
            payments,
            json={
                "direction": "in",
                "invoice_id": invoice["id"],
                "amount": "575.00",
                "currency": "ZAR",
                "paid_on": paid_on,
            },
        )
        assert created.status_code == 201, created.text
    payment = created.json()
    # Make the competing invoice an exact amount as well as an exact number hit.
    exact = await _invoice(owner_client, "Exact Competing Invoice", "500.00")
    number = payment["payment_number"]
    uploaded = await _upload(
        owner_client,
        "Date,Description,Reference,Amount\n"
        f"2026-09-11,Receipt {exact['invoice_number']},({number.lower()}),575.00\n"
        f"2026-09-12,Duplicate line {exact['invoice_number']},{number},575.00\n"
        f"2026-09-13,Adjustment {exact['invoice_number']},{number},576.00\n"
        f"2026-09-14,Unrelated deposit,{number}0,400.00\n",
    )
    receipt, duplicate, adjustment, unrelated = uploaded["lines"]
    assert receipt["suggested_payment_id"] == payment["id"]
    assert receipt["suggested_payment_exact"] is True
    assert receipt["document_suggestions"][0]["auto_match"] is False
    assert adjustment["suggested_payment_id"] is None
    assert unrelated["suggested_payment_id"] is None
    assert unrelated["document_suggestions"]
    assert all(not suggestion["auto_match"] for suggestion in unrelated["document_suggestions"])

    preview = await owner_client.post("/api/v1/bank-imports/auto-match/preview")
    assert preview.status_code == 200
    matches = preview.json()["matches"]
    assert {match["line_id"] for match in matches} == {receipt["id"], duplicate["id"]}
    assert all(
        match["kind"] == "payment" and match["document_id"] == payment["id"] for match in matches
    )
    before = await _balances(owner_client)
    assert (await owner_client.get(payments)).json()["total"] == 2

    payload = _confirm_payload(matches)
    payload["line_ids"] = [receipt["id"], duplicate["id"], adjustment["id"], unrelated["id"]]
    confirmed = await owner_client.post(
        "/api/v1/bank-imports/auto-match/confirm",
        json=payload,
    )
    assert confirmed.status_code == 200
    assert [match["line_id"] for match in confirmed.json()["applied"]] == [receipt["id"]]
    assert len(confirmed.json()["skipped"]) == 3
    details = (await owner_client.get(f"/api/v1/bank-imports/{uploaded['id']}")).json()
    assert details["lines"][0]["matched_payment_id"] == payment["id"]
    assert all(line["matched_payment_id"] is None for line in details["lines"][1:])
    assert (await owner_client.get(payments)).json()["total"] == 2
    assert await _balances(owner_client) == before
    for target in (competing, exact):
        detail = await owner_client.get(f"/api/v1/invoices/{target['id']}")
        assert detail.json()["amount_paid"] == "0.00"


async def _record_receipt(owner_client: AsyncClient, invoice: dict, *, paid_on: str) -> dict:
    response = await owner_client.post(
        "/api/v1/payments",
        json={
            "direction": "in",
            "invoice_id": invoice["id"],
            "amount": "115.00",
            "currency": "ZAR",
            "paid_on": paid_on,
        },
    )
    assert response.status_code == 201, response.text
    return response.json()


async def test_payment_suggestions_do_not_load_voided_or_reconciled_payments(
    owner_client: AsyncClient,
) -> None:
    void_invoice = await _invoice(owner_client, "Voided receipt", "100.00")
    voided = await _record_receipt(owner_client, void_invoice, paid_on="2026-09-10")
    response = await owner_client.post(
        f"/api/v1/payments/{voided['id']}/void", json={"reason": "Entered twice"}
    )
    assert response.status_code == 200, response.text

    matched_invoice = await _invoice(owner_client, "Matched receipt", "100.00")
    reconciled = await _record_receipt(owner_client, matched_invoice, paid_on="2026-09-10")
    original = await _upload(
        owner_client, "Date,Description,Amount\n2026-09-10,Original receipt,115.00\n"
    )
    response = await owner_client.post(
        f"/api/v1/bank-imports/{original['id']}/lines/{original['lines'][0]['id']}/match",
        json={"payment_id": reconciled["id"]},
    )
    assert response.status_code == 200, response.text

    eligible_invoice = await _invoice(owner_client, "Eligible receipt", "100.00")
    eligible = await _record_receipt(owner_client, eligible_invoice, paid_on="2026-09-01")
    open_invoice = await _invoice(owner_client, "Open invoice", "100.00")
    invoice_number = open_invoice["invoice_number"]

    loaded = set()

    def track_load(payment: Payment, _context) -> None:
        loaded.add(str(payment.id))

    event.listen(Payment, "load", track_load)
    try:
        statement = await _upload(
            owner_client,
            "Date,Description,Reference,Amount\n"
            f"2026-09-10,Receipt {invoice_number},{voided['payment_number']},115.00\n"
            f"2026-09-11,Receipt {invoice_number},{reconciled['payment_number']},115.00\n"
            f"2026-09-12,Receipt {invoice_number},{eligible['payment_number']},115.00\n",
        )
    finally:
        event.remove(Payment, "load", track_load)

    void_line, reconciled_line, eligible_line = statement["lines"]
    assert loaded == {eligible["id"]}
    for line in (void_line, reconciled_line):
        assert line["suggested_payment_id"] is None
        assert line["document_suggestions"]
        assert all(not suggestion["auto_match"] for suggestion in line["document_suggestions"])
    assert eligible_line["suggested_payment_id"] == eligible["id"]
    assert eligible_line["suggested_payment_exact"] is True


async def test_auto_match_skips_when_previewed_invoice_changes_to_payment(
    owner_client: AsyncClient,
) -> None:
    invoice = await _invoice(owner_client, "Previewed invoice", "100.00")
    second = await _invoice(owner_client, "Unchanged target", "200.00")
    paid_invoice = await _invoice(owner_client, "Actual receipt", "100.00")
    payment_number = "PAY-0001"
    imported = await _upload(
        owner_client,
        "Date,Description,Reference,Amount\n"
        f"2026-09-11,Receipt {invoice['invoice_number']},{payment_number},115.00\n"
        f"2026-09-12,Receipt {second['invoice_number']},,230.00\n",
    )
    changed, unchanged = imported["lines"]
    preview_url = "/api/v1/bank-imports/auto-match/preview"
    confirm_url = "/api/v1/bank-imports/auto-match/confirm"
    preview = (await owner_client.post(preview_url)).json()["matches"]
    assert {item["document_id"] for item in preview} == {invoice["id"], second["id"]}
    payment = await _record_receipt(owner_client, paid_invoice, paid_on="2026-09-01")
    assert payment["payment_number"] == payment_number
    updated = (await owner_client.post(preview_url)).json()["matches"]
    assert next(item for item in updated if item["line_id"] == changed["id"])["kind"] == "payment"

    payload = _confirm_payload(preview)
    confirmed = await owner_client.post(confirm_url, json=payload)
    assert confirmed.status_code == 200, confirmed.text
    assert [item["line_id"] for item in confirmed.json()["applied"]] == [unchanged["id"]]
    assert len(confirmed.json()["skipped"]) == 1
    assert "target changed" in confirmed.json()["skipped"][0]

    legacy = await owner_client.post(confirm_url, json={"line_ids": [changed["id"]]})
    assert legacy.status_code == 200
    assert legacy.json()["applied"] == []
    assert "A previewed target is required" in legacy.json()["skipped"][0]
    detail = await owner_client.get(f"/api/v1/bank-imports/{imported['id']}")
    assert detail.json()["lines"][0]["matched_payment_id"] is None
    recorded = (await owner_client.get("/api/v1/payments")).json()["items"]
    assert len(recorded) == 2
    assert not next(item for item in recorded if item["id"] == payment["id"])["is_reconciled"]


@pytest.mark.parametrize("payment_count", [1, 2])
async def test_exact_invoice_with_nearby_payments_requires_manual_review(
    owner_client: AsyncClient, payment_count: int
) -> None:
    invoice = await _invoice(owner_client, "Exact invoice", "100.00")
    imported = await _upload(
        owner_client,
        "Date,Description,Reference,Amount\n"
        f"2026-09-11,Receipt {invoice['invoice_number']},,115.00\n",
    )
    preview_url = "/api/v1/bank-imports/auto-match/preview"
    preview = (await owner_client.post(preview_url)).json()["matches"]
    assert len(preview) == 1
    for index in range(payment_count):
        paid_invoice = await _invoice(owner_client, f"Possible receipt {index}", "100.00")
        await _record_receipt(owner_client, paid_invoice, paid_on="2026-09-10")

    assert (await owner_client.post(preview_url)).json()["matches"] == []
    detail = await owner_client.get(f"/api/v1/bank-imports/{imported['id']}")
    line = detail.json()["lines"][0]
    assert line["document_suggestions"][0]["auto_match"] is False
    assert line["needs_payment_review"] is True
    assert bool(line["suggested_payment_id"]) == (payment_count == 1)
    balances = await _balances(owner_client)
    confirmed = await owner_client.post(
        "/api/v1/bank-imports/auto-match/confirm", json=_confirm_payload(preview)
    )
    assert confirmed.status_code == 200, confirmed.text
    assert confirmed.json()["applied"] == []
    assert "review the nearby payments" in confirmed.json()["skipped"][0]
    assert (await owner_client.get("/api/v1/payments")).json()["total"] == payment_count
    assert await _balances(owner_client) == balances


def _confirm_payload(preview: list[dict]) -> dict:
    return {
        "line_ids": [item["line_id"] for item in preview],
        "expected_targets": {
            item["line_id"]: {"kind": item["kind"], "document_id": item["document_id"]}
            for item in preview
        },
    }


async def test_split_rolls_back_after_database_rejects_later_allocation(
    owner_client: AsyncClient, async_db: AsyncSession
) -> None:
    first = await _invoice(owner_client, "First Staged Customer", "100.00")
    second = await _invoice(owner_client, "Second Staged Customer", "200.00")
    uploaded = await _upload(
        owner_client,
        "Date,Description,Reference,Amount\n2026-09-02,Combined receipt,REF,345.00\n",
    )
    import_url = f"/api/v1/bank-imports/{uploaded['id']}"
    split_url = f"{import_url}/lines/{uploaded['lines'][0]['id']}/split"
    request = {
        "allocations": [
            {"invoice_id": first["id"], "amount": "115.00"},
            {"invoice_id": second["id"], "amount": "230.00"},
        ]
    }
    balances_before = await _balances(owner_client)

    # The second allocation is inserted only after its payment and journal were flushed.
    await async_db.execute(
        text(
            "ALTER TABLE bank_import_line_allocations ADD CONSTRAINT test_reject_second_allocation "
            "CHECK (amount_zar <> 230.00)"
        )
    )
    await async_db.commit()
    with pytest.raises(IntegrityError, match="test_reject_second_allocation"):
        await owner_client.post(split_url, json=request)

    assert (await owner_client.get("/api/v1/payments")).json()["items"] == []
    assert await _balances(owner_client) == balances_before
    for invoice in (first, second):
        detail = await owner_client.get(f"/api/v1/invoices/{invoice['id']}")
        assert detail.json()["balance"] == invoice["total_inc_vat"]
    line = (await owner_client.get(import_url)).json()["lines"][0]
    assert line["matched_payment_id"] is None
    assert line["allocations"] == []

    await async_db.execute(
        text(
            "ALTER TABLE bank_import_line_allocations DROP CONSTRAINT test_reject_second_allocation"
        )
    )
    await async_db.commit()
    retried = await owner_client.post(split_url, json=request)
    assert retried.status_code == 200, retried.text
    assert len(retried.json()["allocations"]) == 2
    payments = (await owner_client.get("/api/v1/payments")).json()["items"]
    assert len(payments) == 2
    assert all(payment["is_reconciled"] for payment in payments)
