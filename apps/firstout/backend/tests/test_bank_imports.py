"""S7 bank import and reconciliation tests."""

from __future__ import annotations

import datetime
import uuid
from decimal import Decimal

from httpx import AsyncClient, Response
from sqlalchemy import select
from sqlalchemy.ext.asyncio import AsyncSession

from app.models.account import Account, AccountType
from app.models.bank_import import BankImport, BankImportLine
from app.models.journal import JournalDocumentType, JournalEntry
from app.models.payment import Payment, PaymentDirection
from app.models.team import Team
from tests.conftest import authenticate_as, create_test_staff


SAMPLE_CSV = """Date,Description,Reference,Amount
2026-09-02,Customer payment INV-0001,REF001,1150.00
2026-09-03,Supplier payment BILL-0001,REF002,-1800.00
2026-09-04,Unmatched deposit,REF003,500.00
"""


def _payments_and_journals(candidates: dict) -> dict:
    """Open invoices and bills are listed too (BR6); these tests are about the other two."""
    return {key: candidates[key] for key in ("payments", "journals")}


async def _create_customer_invoice(owner_client: AsyncClient) -> dict:
    customer_resp = await owner_client.post(
        "/api/v1/customers",
        json={"name": "Bank Customer"},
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


async def _create_usd_bill(owner_client: AsyncClient) -> dict:
    supplier_resp = await owner_client.post(
        "/api/v1/suppliers",
        json={"name": "Bank Supplier", "default_currency": "USD"},
    )
    assert supplier_resp.status_code == 201
    resp = await owner_client.post(
        "/api/v1/bills",
        json={
            "supplier_id": supplier_resp.json()["id"],
            "supplier_ref": "BANK-1",
            "issue_date": "2026-09-01",
            "currency": "USD",
            "fx_to_zar": "18.00",
            "lines": [{"description": "Factory invoice", "qty": 1, "unit_amount": "100.00"}],
        },
    )
    assert resp.status_code == 201
    return resp.json()


async def test_unauthenticated_bank_import_returns_401(async_client: AsyncClient) -> None:
    files = {"file": ("bank.csv", SAMPLE_CSV.encode(), "text/csv")}
    resp = await async_client.post("/api/v1/bank-imports", files=files)
    assert resp.status_code == 401


async def test_upload_bank_csv_creates_three_lines(owner_client: AsyncClient) -> None:
    files = {"file": ("bank.csv", SAMPLE_CSV.encode(), "text/csv")}
    resp = await owner_client.post("/api/v1/bank-imports", files=files)
    assert resp.status_code == 201
    body = resp.json()
    assert body["filename"] == "bank.csv"
    assert body["line_count"] == 3
    assert len(body["lines"]) == 3
    assert body["lines"][0]["amount_zar"] == "1150.00"
    assert body["lines"][2]["matched_payment_id"] is None


async def test_match_marks_payment_reconciled(owner_client: AsyncClient) -> None:
    invoice = await _create_customer_invoice(owner_client)
    payment_resp = await owner_client.post(
        "/api/v1/payments",
        json={
            "direction": "in",
            "invoice_id": invoice["id"],
            "amount": "1150.00",
            "currency": "ZAR",
            "paid_on": "2026-09-02",
        },
    )
    assert payment_resp.status_code == 201
    payment = payment_resp.json()
    assert payment["is_reconciled"] is False

    files = {"file": ("bank.csv", SAMPLE_CSV.encode(), "text/csv")}
    accounts = await owner_client.get("/api/v1/accounts")
    assert accounts.status_code == 200
    petty_cash = next(account for account in accounts.json() if account["code"] == "1120")
    wrong_import = await owner_client.post(
        "/api/v1/bank-imports", files=files, data={"account_id": petty_cash["id"]}
    )
    assert wrong_import.status_code == 201
    wrong_statement = wrong_import.json()
    wrong_url = f"/api/v1/bank-imports/{wrong_statement['id']}"
    wrong_line_id = wrong_statement["lines"][0]["id"]
    rejected = await owner_client.post(
        f"{wrong_url}/lines/{wrong_line_id}/match", json={"payment_id": payment["id"]}
    )
    assert rejected.status_code == 400
    assert rejected.json()["detail"] == "Payment is not posted to this bank account"
    detail = await owner_client.get(wrong_url)
    assert detail.status_code == 200
    assert detail.json()["lines"][0]["matched_payment_id"] is None
    payments = await owner_client.get("/api/v1/payments")
    assert payments.status_code == 200
    assert payments.json()["items"][0]["is_reconciled"] is False

    import_resp = await owner_client.post("/api/v1/bank-imports", files=files)
    assert import_resp.status_code == 201
    import_body = import_resp.json()
    line_id = import_body["lines"][0]["id"]
    import_id = import_body["id"]

    match_resp = await owner_client.post(
        f"/api/v1/bank-imports/{import_id}/lines/{line_id}/match",
        json={"payment_id": payment["id"]},
    )
    assert match_resp.status_code == 200
    assert match_resp.json()["matched_payment_id"] == payment["id"]

    payments_resp = await owner_client.get("/api/v1/payments")
    assert payments_resp.status_code == 200
    matched = next(p for p in payments_resp.json()["items"] if p["id"] == payment["id"])
    assert matched["is_reconciled"] is True
    assert matched["reconciled_at"] is not None

    # A matched payment cannot be voided under the line: unmatch first (BR3).
    void = await owner_client.post(
        f"/api/v1/payments/{payment['id']}/void", json={"reason": "wrong customer"}
    )
    assert void.status_code == 400
    assert void.json()["detail"] == "A reconciled payment cannot be voided"
    still = (await owner_client.get(f"/api/v1/bank-imports/{import_id}")).json()
    assert still["lines"][0]["matched_payment_id"] == payment["id"]


async def test_books_can_upload_bank_csv(
    async_client: AsyncClient,
    owner_client: AsyncClient,
) -> None:
    await create_test_staff(
        owner_client,
        **{
            "email": "books-bank@example.com",
            "password": "books-password",
            "role": "books",
        },
    )

    async_client.cookies.clear()
    async_client.headers.pop("Authorization", None)
    login_resp = await authenticate_as(async_client, "books-bank@example.com")
    assert login_resp.status_code == 200

    files = {"file": ("bank.csv", SAMPLE_CSV.encode(), "text/csv")}
    resp = await async_client.post("/api/v1/bank-imports", files=files)
    assert resp.status_code == 201


async def test_till_cannot_upload_bank_csv(
    async_client: AsyncClient,
    owner_client: AsyncClient,
) -> None:
    await create_test_staff(
        owner_client,
        **{
            "email": "till-bank@example.com",
            "password": "till-password",
            "role": "till",
        },
    )

    async_client.cookies.clear()
    async_client.headers.pop("Authorization", None)
    login_resp = await authenticate_as(async_client, "till-bank@example.com")
    assert login_resp.status_code == 200

    files = {"file": ("bank.csv", SAMPLE_CSV.encode(), "text/csv")}
    resp = await async_client.post("/api/v1/bank-imports", files=files)
    assert resp.status_code == 403


async def test_debit_credit_csv_format(owner_client: AsyncClient) -> None:
    csv_content = """Transaction Date,Description,Debit,Credit
2026-09-05,Test debit,100.00,
2026-09-06,Test credit,,200.00
"""
    files = {"file": ("debit-credit.csv", csv_content.encode(), "text/csv")}
    resp = await owner_client.post("/api/v1/bank-imports", files=files)
    assert resp.status_code == 201
    lines = resp.json()["lines"]
    assert lines[0]["amount_zar"] == "-100.00"
    assert lines[1]["amount_zar"] == "200.00"


async def test_manual_match_candidates_find_entries_older_than_the_list_page(
    owner_client: AsyncClient, async_db: AsyncSession
) -> None:
    invoice_id = uuid.UUID((await _create_customer_invoice(owner_client))["id"])
    old_payment_response = await owner_client.post(
        "/api/v1/payments",
        json={
            "direction": "in",
            "invoice_id": str(invoice_id),
            "amount": "1150.00",
            "paid_on": "2026-09-01",
            "currency": "ZAR",
        },
    )
    assert old_payment_response.status_code == 201
    old_payment = old_payment_response.json()

    accounts = {
        row["code"]: row["id"] for row in (await owner_client.get("/api/v1/accounts")).json()
    }

    async def create_journal(amount: str, bank_code: str, status: str = "posted") -> dict:
        response = await owner_client.post(
            "/api/v1/journals",
            json={
                "entry_date": "2026-09-01",
                "status": status,
                "lines": [
                    {"account_id": accounts[bank_code], "debit_zar": amount},
                    {"account_id": accounts["4000"], "credit_zar": amount},
                ],
            },
        )
        assert response.status_code == 201
        return response.json()

    old_journal = await create_journal("1150.00", "1100")
    # Some deposits post a payment-type journal without a Payment record.
    deposit = await async_db.get(JournalEntry, uuid.UUID(old_journal["id"]))
    assert deposit is not None
    deposit.document_type = JournalDocumentType.PAYMENT
    deposit.document_id = uuid.uuid4()
    await create_journal("1149.99", "1100")
    await create_journal("1150.00", "1110")
    await create_journal("1150.00", "1100", "draft")

    async_db.add_all(
        [
            Payment(
                payment_number=f"NEWER-{i:03d}",
                direction=PaymentDirection.IN,
                invoice_id=invoice_id,
                amount=Decimal("1"),
                currency="ZAR",
                amount_zar=Decimal("1"),
                paid_on=datetime.date(2026, 9, 29),
            )
            for i in range(101)
        ]
        + [
            JournalEntry(
                document_type=JournalDocumentType.INVOICE,
                document_id=uuid.uuid4(),
                entry_date=datetime.date(2026, 9, 29),
            )
            for _ in range(101)
        ]
    )
    await async_db.flush()
    for resource, older in [("payments", old_payment), ("journals", old_journal)]:
        page = await owner_client.get(f"/api/v1/{resource}?limit=100")
        assert page.status_code == 200
        assert older["id"] not in {row["id"] for row in page.json()["items"]}

    upload = await owner_client.post(
        "/api/v1/bank-imports",
        files={
            "file": (
                "month-end.csv",
                "Date,Description,Amount\n2026-09-30,Settlement,1150.00"
                "\n2026-09-30,Other settlement,1150.00"
                "\n2026-09-30,Outgoing,-1150.00",
                "text/csv",
            )
        },
    )
    assert upload.status_code == 201
    bank_import = upload.json()
    paths = {
        line["description"]: f"/api/v1/bank-imports/{bank_import['id']}/lines/{line['id']}"
        for line in bank_import["lines"]
    }
    settlement = next(line for line in bank_import["lines"] if line["description"] == "Settlement")
    assert settlement["suggested_payment_id"] is None

    response = await owner_client.get(f"{paths['Settlement']}/match-candidates")
    assert response.status_code == 200, response.text
    candidates = response.json()
    assert [row["id"] for row in candidates["payments"]] == [old_payment["id"]]
    assert [row["id"] for row in candidates["journals"]] == [old_journal["id"]]
    outgoing = (await owner_client.get(f"{paths['Outgoing']}/match-candidates")).json()
    assert _payments_and_journals(outgoing) == {"payments": [], "journals": []}

    other = paths["Other settlement"]
    payment_journal_id = await async_db.scalar(
        select(JournalEntry.id).where(
            JournalEntry.document_type == JournalDocumentType.PAYMENT,
            JournalEntry.document_id == uuid.UUID(old_payment["id"]),
        )
    )
    assert payment_journal_id is not None
    payment_match = await owner_client.post(
        f"{paths['Settlement']}/match", json={"journal_id": str(payment_journal_id)}
    )
    assert payment_match.status_code == 200
    assert payment_match.json()["matched_payment_id"] == old_payment["id"]
    assert payment_match.json()["matched_journal_id"] is None
    duplicate = await owner_client.post(f"{other}/match", json={"payment_id": old_payment["id"]})
    assert duplicate.status_code == 400
    candidates = (await owner_client.get(f"{other}/match-candidates")).json()
    assert candidates["payments"] == []
    assert [row["id"] for row in candidates["journals"]] == [old_journal["id"]]
    journal_match = await owner_client.post(
        f"{other}/match", json={"journal_id": old_journal["id"]}
    )
    assert journal_match.status_code == 200
    assert journal_match.json()["matched_journal_number"] == old_journal["journal_number"]
    matched_candidates = await owner_client.get(f"{other}/match-candidates")
    assert matched_candidates.status_code == 400


async def test_manual_match_candidates_use_posted_bank_account_and_zar_value(
    owner_client: AsyncClient, async_client: AsyncClient
) -> None:
    bill = await _create_usd_bill(owner_client)
    payment_response = await owner_client.post(
        "/api/v1/payments",
        json={
            "direction": "out",
            "bill_id": bill["id"],
            "amount": "40.00",
            "currency": "USD",
            "fx_to_zar": "19.00",
            "paid_on": "2026-09-10",
        },
    )
    assert payment_response.status_code == 201
    payment = payment_response.json()
    accounts = {
        row["code"]: row["id"] for row in (await owner_client.get("/api/v1/accounts")).json()
    }

    async def upload(bank_code: str, amount: str) -> str:
        response = await owner_client.post(
            "/api/v1/bank-imports",
            files={
                "file": (
                    "fx.csv",
                    f"Date,Description,Amount\n2026-09-30,FX settlement,{amount}",
                    "text/csv",
                )
            },
            data={"account_id": accounts[bank_code]},
        )
        assert response.status_code == 201
        statement = response.json()
        return f"/api/v1/bank-imports/{statement['id']}/lines/{statement['lines'][0]['id']}"

    bank = await upload("1100", "-760.00")
    card = await upload("1110", "-760.00")
    foreign_amount = await upload("1100", "-40.00")
    reversal_amount = await upload("1100", "760.00")

    response = await owner_client.get(f"{bank}/match-candidates")
    assert response.status_code == 200
    assert [row["id"] for row in response.json()["payments"]] == [payment["id"]]
    assert response.json()["payments"][0]["amount_zar"] == "-760.00"
    assert response.json()["journals"] == []
    for path in (card, foreign_amount, reversal_amount):
        response = await owner_client.get(f"{path}/match-candidates")
        assert response.status_code == 200
        assert _payments_and_journals(response.json()) == {"payments": [], "journals": []}

    wrong_import_line = card.split("/lines/")[0] + "/lines/" + bank.split("/lines/")[1]
    assert (await owner_client.get(f"{wrong_import_line}/match-candidates")).status_code == 404

    void = await owner_client.post(
        f"/api/v1/payments/{payment['id']}/void", json={"reason": "Synthetic duplicate"}
    )
    assert void.status_code == 200
    for path in (bank, reversal_amount):
        response = await owner_client.get(f"{path}/match-candidates")
        assert response.status_code == 200
        assert _payments_and_journals(response.json()) == {"payments": [], "journals": []}

    await create_test_staff(
        owner_client,
        email="till-bank-candidates@example.com",
        password="till-password",
        role="till",
    )
    async_client.headers.pop("Authorization", None)
    assert (await async_client.get(f"{bank}/match-candidates")).status_code == 401
    login = await authenticate_as(async_client, "till-bank-candidates@example.com")
    assert login.status_code == 200
    assert (await async_client.get(f"{bank}/match-candidates")).status_code == 403


async def test_manual_match_candidates_cannot_read_another_tenants_import(
    owner_client: AsyncClient, async_db: AsyncSession
) -> None:
    other_team = Team(id=uuid.uuid4(), slug="other-banks", name="Other Bank Company")
    other_bank = Account(
        team_id=other_team.id, code="1100", name="Other Bank", type=AccountType.ASSET, is_bank=True
    )
    async_db.add(other_team)
    await async_db.flush()
    async_db.add(other_bank)
    await async_db.flush()
    line = BankImportLine(
        team_id=other_team.id,
        transaction_date=datetime.date(2026, 9, 30),
        description="Other company's settlement",
        amount_zar=Decimal("1150.00"),
    )
    statement = BankImport(
        team_id=other_team.id,
        account_id=other_bank.id,
        filename="other-bank.csv",
        line_count=1,
        lines=[line],
    )
    async_db.add(statement)
    await async_db.flush()

    response = await owner_client.get(
        f"/api/v1/bank-imports/{statement.id}/lines/{line.id}/match-candidates"
    )
    assert response.status_code == 404


async def test_payment_candidate_cannot_reuse_a_legacy_journal_match(
    owner_client: AsyncClient, async_db: AsyncSession
) -> None:
    invoice = await _create_customer_invoice(owner_client)
    response = await owner_client.post(
        "/api/v1/payments",
        json={
            "direction": "in",
            "invoice_id": invoice["id"],
            "amount": "1150.00",
            "currency": "ZAR",
            "paid_on": "2026-09-02",
        },
    )
    assert response.status_code == 201
    payment_id = response.json()["id"]
    journal_id = await async_db.scalar(
        select(JournalEntry.id).where(
            JournalEntry.document_type == JournalDocumentType.PAYMENT,
            JournalEntry.document_id == uuid.UUID(payment_id),
        )
    )
    assert journal_id is not None
    upload = await owner_client.post(
        "/api/v1/bank-imports",
        files={
            "file": (
                "older-matches.csv",
                "Date,Description,Amount\n2026-09-02,Legacy match,1150.00"
                "\n2026-09-03,Duplicate line,1150.00",
                "text/csv",
            )
        },
    )
    assert upload.status_code == 201
    statement = upload.json()
    legacy_line, new_line = statement["lines"]
    legacy = await async_db.get(BankImportLine, uuid.UUID(legacy_line["id"]))
    assert legacy is not None
    legacy.matched_journal_id = journal_id
    await async_db.flush()

    path = f"/api/v1/bank-imports/{statement['id']}/lines/{new_line['id']}"
    candidates = await owner_client.get(f"{path}/match-candidates")
    assert candidates.status_code == 200
    assert _payments_and_journals(candidates.json()) == {"payments": [], "journals": []}
    assert (
        await owner_client.post(f"{path}/match", json={"payment_id": payment_id})
    ).status_code == 400


async def test_csv_import_reads_decimal_comma_and_reports_invalid_row(
    owner_client: AsyncClient,
) -> None:
    valid = 'Date,Description,Amount\n2026-09-04,Deposit,"1 000,50"\n'
    for invalid in ['2026-09-05,Deposit,"1,00,50"\n', "2026-09-05,Deposit,1000,50\n"]:
        response = await owner_client.post(
            "/api/v1/bank-imports",
            files={"file": ("bank.csv", (valid + invalid).encode(), "text/csv")},
        )
        assert response.status_code == 400
        assert response.json()["detail"].startswith("Row 3:")
        assert "50" in response.json()["detail"]
    assert (await owner_client.get("/api/v1/bank-imports")).json() == []

    response = await owner_client.post(
        "/api/v1/bank-imports",
        files={"file": ("bank.csv", valid.encode(), "text/csv")},
    )
    assert response.status_code == 201
    assert response.json()["lines"][0]["amount_zar"] == "1000.50"


async def _upload_transactions(owner_client: AsyncClient, *lines: str) -> Response:
    csv = "\n".join(("Date,Description,Reference,Amount", *lines))
    return await owner_client.post(
        "/api/v1/bank-imports",
        files={"file": ("bank.csv", csv.encode(), "text/csv")},
    )


async def test_cannot_import_same_statement_twice(owner_client: AsyncClient) -> None:
    line = "2026-09-04,Deposit,REF3,500.00"
    assert (await _upload_transactions(owner_client, line)).status_code == 201
    repeat = await _upload_transactions(owner_client, line)
    assert repeat.status_code == 400
    assert repeat.json()["detail"] == "This statement is already imported."
    assert len((await owner_client.get("/api/v1/bank-imports/unmatched-lines")).json()) == 1


async def test_overlapping_statement_skips_only_equal_lines(owner_client: AsyncClient) -> None:
    first = await _upload_transactions(
        owner_client, "2026-09-04,Deposit,,500.00", "2026-09-04,Deposit,REF3,500.00"
    )
    assert first.status_code == 201
    overlap = await _upload_transactions(
        owner_client,
        "2026-09-04,Deposit,,500",
        "2026-09-04,Deposit,REF3,500",
        "2026-09-04,Deposit,REF4,500.00",
        "2026-09-04,Deposit,REF3,500.01",
        "2026-09-04,Transfer,REF3,500.00",
        "2026-09-05,Deposit,REF3,500.00",
    )
    assert overlap.status_code == 201
    assert overlap.json()["skipped_duplicate_count"] == 2
    assert overlap.json()["line_count"] == 4


async def test_duplicate_rows_in_one_file_preserve_multiplicity(owner_client: AsyncClient) -> None:
    line = "2026-09-04,Card purchase,REF3,-500.00"
    first = await _upload_transactions(owner_client, line, line)
    assert first.status_code == 201
    assert len(first.json()["lines"]) == 2
    assert (await _upload_transactions(owner_client, line, line)).status_code == 400
    third = await _upload_transactions(owner_client, line, line, line)
    assert third.status_code == 201
    assert third.json()["skipped_duplicate_count"] == 2
    assert len(third.json()["lines"]) == 1


async def test_exclude_and_restore_bank_line(owner_client: AsyncClient) -> None:
    uploaded = await _upload_transactions(owner_client, "2026-09-04,Wrong account,REF3,500.00")
    statement = uploaded.json()
    url = f"/api/v1/bank-imports/{statement['id']}"
    line_id = statement["lines"][0]["id"]
    line_url = f"{url}/lines/{line_id}"

    assert (
        await owner_client.patch(f"{line_url}/exclusion", json={"excluded": True})
    ).status_code == 204
    assert (await owner_client.get("/api/v1/bank-imports/unmatched-lines")).json() == []
    counts = (await owner_client.get("/api/v1/bank-imports/unmatched-counts")).json()
    assert next(row for row in counts if row["account_code"] == "1100")["unmatched_count"] == 0
    detail = (await owner_client.get(url)).json()
    assert detail["lines"][0]["excluded_at"]
    summary = (await owner_client.get("/api/v1/bank-imports")).json()[0]
    assert (summary["matched_count"], summary["unmatched_count"], summary["excluded_count"]) == (
        0,
        0,
        1,
    )
    denied = await owner_client.post(f"{line_url}/match", json={"journal_id": str(uuid.uuid4())})
    assert denied.json()["detail"] == "Restore the excluded line before matching it."

    # The month-end summary must not report an excluded line as still unmatched.
    pre_lock = "/api/v1/reports/pre-lock?from=2026-09-01&to=2026-09-30"
    bank = next(
        b for b in (await owner_client.get(pre_lock)).json()["banks"] if b["code"] == "1100"
    )
    assert (bank["first_unmatched"], bank["matched_through"]) == (None, "2026-09-04")

    restored = await owner_client.patch(f"{line_url}/exclusion", json={"excluded": False})
    assert restored.status_code == 204
    queue = (await owner_client.get("/api/v1/bank-imports/unmatched-lines")).json()
    assert [row["id"] for row in queue] == [line_id]
    bank = next(
        b for b in (await owner_client.get(pre_lock)).json()["banks"] if b["code"] == "1100"
    )
    assert (bank["first_unmatched"], bank["matched_through"]) == ("2026-09-04", None)
    events = await owner_client.get(
        "/api/v1/books-events",
        params={"document_type": "bank_import", "document_id": statement["id"]},
    )
    assert {row["note"] for row in events.json()} == {
        f"Excluded bank line {line_id}. Not a transaction of this account.",
        f"Restored bank line {line_id}.",
    }
    assert all(row["actor_user_id"] and row["created_at"] for row in events.json())


async def test_delete_unmatched_import_records_actor_and_allows_reupload(
    owner_client: AsyncClient,
) -> None:
    line = "2026-09-04,Wrong account,REF3,500.00"
    uploaded = await _upload_transactions(owner_client, line)
    import_id = uploaded.json()["id"]
    url = f"/api/v1/bank-imports/{import_id}"
    deleted = await owner_client.delete(url)
    assert deleted.status_code == 204
    assert (await owner_client.get(url)).status_code == 404
    assert (await owner_client.get("/api/v1/bank-imports/unmatched-lines")).json() == []
    events = await owner_client.get(
        "/api/v1/books-events", params={"document_type": "bank_import", "document_id": import_id}
    )
    event = events.json()[0]
    assert event["note"] == "Deleted bank import bank.csv (1 line)."
    assert event["actor_user_id"] and event["created_at"]
    assert (await _upload_transactions(owner_client, line)).status_code == 201


async def test_delete_and_exclude_are_refused_after_matching(owner_client: AsyncClient) -> None:
    invoice = await _create_customer_invoice(owner_client)
    uploaded = await _upload_transactions(owner_client, "2026-09-04,Customer payment,REF3,1150.00")
    statement = uploaded.json()
    url = f"/api/v1/bank-imports/{statement['id']}"
    line_url = f"{url}/lines/{statement['lines'][0]['id']}"
    matched = await owner_client.post(
        f"{line_url}/match-document", json={"invoice_id": invoice["id"]}
    )
    assert matched.status_code == 200
    excluded = await owner_client.patch(f"{line_url}/exclusion", json={"excluded": True})
    assert excluded.status_code == 400
    deleted = await owner_client.delete(url)
    assert deleted.status_code == 400
    assert deleted.json()["detail"] == "Cannot delete this import. 1 line is matched."
    assert (await owner_client.get(url)).json()["lines"][0]["matched_payment_id"]


async def test_statement_balance_uses_ledger_through_closing_date(
    owner_client: AsyncClient,
) -> None:
    accounts = {
        row["code"]: row["id"] for row in (await owner_client.get("/api/v1/accounts")).json()
    }
    balance_url = "/api/v1/bank-imports/statement-balance"
    params = {"account_id": accounts["1100"]}
    assert (await owner_client.get(balance_url, params=params)).json() is None

    for date, amount, status in (
        ("2026-09-01", "1000.00", "posted"),
        ("2026-09-05", "500.00", "posted"),
        ("2026-09-06", "200.00", "posted"),
        ("2026-09-05", "700.00", "draft"),
    ):
        posted = await owner_client.post(
            "/api/v1/journals",
            json={
                "entry_date": date,
                "status": status,
                "lines": [
                    {"account_id": accounts["1100"], "debit_zar": amount},
                    {"account_id": accounts["3000"], "credit_zar": amount},
                ],
            },
        )
        assert posted.status_code == 201, posted.text

    upload = await owner_client.post(
        "/api/v1/bank-imports",
        files={"file": ("bank.csv", SAMPLE_CSV.encode(), "text/csv")},
        data={"closing_date": "2026-09-05", "closing_balance_zar": "250.00"},
    )
    assert upload.status_code == 201, upload.text
    statement = upload.json()
    assert statement["closing_date"] == "2026-09-05"
    assert (await owner_client.get(balance_url, params=params)).json() == {
        "closing_date": "2026-09-05",
        "closing_balance_zar": "250.00",
        "books_balance_zar": "1500.00",
        "difference_zar": "1250.00",
    }
    assert (
        await owner_client.get(balance_url, params={"account_id": accounts["1110"]})
    ).json() is None

    closing_url = f"/api/v1/bank-imports/{statement['id']}/statement-closing"
    incomplete = await owner_client.patch(
        closing_url, json={"closing_date": None, "closing_balance_zar": "10.00"}
    )
    assert incomplete.status_code == 400
    updated = await owner_client.patch(
        closing_url, json={"closing_date": "2026-09-06", "closing_balance_zar": "1700.00"}
    )
    assert updated.status_code == 204
    comparison = (await owner_client.get(balance_url, params=params)).json()
    assert comparison["difference_zar"] == "0.00"
    removed = await owner_client.patch(
        closing_url, json={"closing_date": None, "closing_balance_zar": None}
    )
    assert removed.status_code == 204
    assert (await owner_client.get(balance_url, params=params)).json() is None
