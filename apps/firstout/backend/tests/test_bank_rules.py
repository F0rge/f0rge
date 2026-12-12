"""B5 bank rules: suggest on unmatched CSV lines, apply journal, recode (#566)."""

from __future__ import annotations

from httpx import AsyncClient


TELEPHONE_CSV = """Date,Description,Reference,Amount
2026-09-10,TELKOM TELEPHONE 082,TEL001,-450.00
"""


async def _accounts_by_code(client: AsyncClient) -> dict[str, dict]:
    resp = await client.get("/api/v1/accounts")
    assert resp.status_code == 200
    return {account["code"]: account for account in resp.json()}


async def _create_telephone_rule(client: AsyncClient, accounts: dict[str, dict]) -> dict:
    resp = await client.post(
        "/api/v1/bank-rules",
        json={
            "bank_account_id": accounts["1100"]["id"],
            "pattern": "TELEPHONE",
            "target_account_id": accounts["5000"]["id"],
        },
    )
    assert resp.status_code == 201
    return resp.json()


async def test_apply_telephone_rule_posts_journal_and_drops_unmatched(
    owner_client: AsyncClient,
) -> None:
    accounts = await _accounts_by_code(owner_client)
    rule = await _create_telephone_rule(owner_client, accounts)

    upload = await owner_client.post(
        "/api/v1/bank-imports",
        files={"file": ("tel.csv", TELEPHONE_CSV.encode(), "text/csv")},
    )
    assert upload.status_code == 201
    body = upload.json()
    line = body["lines"][0]
    assert line["suggested_rule_id"] == rule["id"]
    assert line["suggested_rule_pattern"] == "TELEPHONE"
    assert line["suggested_account_code"] == "5000"
    assert line["matched_journal_id"] is None

    counts_before = await owner_client.get("/api/v1/bank-imports/unmatched-counts")
    assert counts_before.status_code == 200
    before = {row["account_code"]: row["unmatched_count"] for row in counts_before.json()}
    assert before["1100"] == 1

    applied = await owner_client.post(
        f"/api/v1/bank-imports/{body['id']}/lines/{line['id']}/apply-rule",
        json={"rule_id": rule["id"]},
    )
    assert applied.status_code == 200
    applied_body = applied.json()
    assert applied_body["matched_journal_id"] is not None
    assert applied_body["suggested_rule_id"] is None

    counts_after = await owner_client.get("/api/v1/bank-imports/unmatched-counts")
    after = {row["account_code"]: row["unmatched_count"] for row in counts_after.json()}
    assert after["1100"] == 0

    journal = await owner_client.get(f"/api/v1/journals/{applied_body['matched_journal_id']}")
    assert journal.status_code == 200
    posted = journal.json()
    assert posted["status"] == "posted"
    assert posted["document_type"] == "manual"
    assert posted["source"] == "bank-rule"
    assert posted["journal_number"].startswith("JE-")
    by_code = {row["account_code"]: row for row in posted["lines"]}
    assert by_code["5000"]["debit_zar"] == "450.00"
    assert by_code["5000"]["credit_zar"] == "0.00"
    assert by_code["1100"]["debit_zar"] == "0.00"
    assert by_code["1100"]["credit_zar"] == "450.00"


async def test_recode_journal_matched_line_to_other_expense(owner_client: AsyncClient) -> None:
    accounts = await _accounts_by_code(owner_client)
    rule = await _create_telephone_rule(owner_client, accounts)
    upload = await owner_client.post(
        "/api/v1/bank-imports",
        files={"file": ("tel.csv", TELEPHONE_CSV.encode(), "text/csv")},
    )
    assert upload.status_code == 201
    body = upload.json()
    line_id = body["lines"][0]["id"]
    applied = await owner_client.post(
        f"/api/v1/bank-imports/{body['id']}/lines/{line_id}/apply-rule",
        json={"rule_id": rule["id"]},
    )
    assert applied.status_code == 200
    journal_id = applied.json()["matched_journal_id"]

    # A rejected target leaves the original posting available for a valid recode.
    archived = await owner_client.post(
        "/api/v1/accounts", json={"code": "9930", "name": "Former expense", "type": "expense"}
    )
    assert archived.status_code == 201
    archived_id = archived.json()["id"]
    assert (
        await owner_client.patch(f"/api/v1/accounts/{archived_id}", json={"is_archived": True})
    ).status_code == 200
    rejected = await owner_client.post(
        f"/api/v1/bank-imports/{body['id']}/lines/{line_id}/recode",
        json={"account_id": archived_id},
    )
    assert rejected.status_code == 409
    unchanged = await owner_client.get(f"/api/v1/journals/{journal_id}")
    assert {line["account_code"] for line in unchanged.json()["lines"]} == {"1100", "5000"}

    recode = await owner_client.post(
        f"/api/v1/bank-imports/{body['id']}/lines/{line_id}/recode",
        json={"account_id": accounts["5010"]["id"]},
    )
    assert recode.status_code == 200

    journal = await owner_client.get(f"/api/v1/journals/{journal_id}")
    assert journal.status_code == 200
    by_code = {row["account_code"]: row for row in journal.json()["lines"]}
    assert "5010" in by_code
    assert by_code["5010"]["debit_zar"] == "450.00"
    assert by_code["1100"]["credit_zar"] == "450.00"
    assert "5000" not in by_code


async def test_recode_reloads_current_source_before_checking_postability(
    owner_client: AsyncClient,
    async_db,
) -> None:
    from uuid import UUID

    from sqlalchemy import update

    from app.crud.journal import JournalCRUD
    from app.models.journal import JournalLine
    from tests.test_ledger_archiving import _account, _archive

    accounts = await _accounts_by_code(owner_client)
    rule = await _create_telephone_rule(owner_client, accounts)
    statement = await owner_client.post(
        "/api/v1/bank-imports",
        files={"file": ("tel.csv", TELEPHONE_CSV.encode(), "text/csv")},
    )
    assert statement.status_code == 201
    body = statement.json()
    endpoint = f"/api/v1/bank-imports/{body['id']}/lines/{body['lines'][0]['id']}"
    posted = await owner_client.post(f"{endpoint}/apply-rule", json={"rule_id": rule["id"]})
    assert posted.status_code == 200
    current = await _account(owner_client, "9931", "expense")
    assert (await _archive(owner_client, current)).status_code == 200

    journal = await JournalCRUD(async_db).get_entry_by_id(UUID(posted.json()["matched_journal_id"]))
    assert journal is not None
    cached = next(line for line in journal.lines if str(line.account_id) == accounts["5000"]["id"])
    # Model an earlier recode becoming visible after this request loaded its identity map.
    await async_db.execute(
        update(JournalLine)
        .where(JournalLine.id == cached.id)
        .values(account_id=UUID(current["id"]))
        .execution_options(synchronize_session=False)
    )
    assert str(cached.account_id) == accounts["5000"]["id"]
    response = await owner_client.post(
        f"{endpoint}/recode", json={"account_id": accounts["5010"]["id"]}
    )
    assert response.status_code == 409
    assert response.json()["detail"] == "Account 9931 is archived"


async def test_recode_refuses_a_journal_in_a_locked_books_period(owner_client: AsyncClient) -> None:
    from tests.test_books_periods import _create_books_period

    accounts = await _accounts_by_code(owner_client)
    rule = await _create_telephone_rule(owner_client, accounts)
    upload = await owner_client.post(
        "/api/v1/bank-imports",
        files={"file": ("tel.csv", TELEPHONE_CSV.encode(), "text/csv")},
    )
    assert upload.status_code == 201
    body = upload.json()
    line_id = body["lines"][0]["id"]
    applied = await owner_client.post(
        f"/api/v1/bank-imports/{body['id']}/lines/{line_id}/apply-rule",
        json={"rule_id": rule["id"]},
    )
    assert applied.status_code == 200
    journal_id = applied.json()["matched_journal_id"]
    period = await _create_books_period(owner_client, "2026-09-01", "2026-09-30")
    assert (
        await owner_client.post(f"/api/v1/books-periods/{period['id']}/lock")
    ).status_code == 200

    recode = await owner_client.post(
        f"/api/v1/bank-imports/{body['id']}/lines/{line_id}/recode",
        json={"account_id": accounts["5010"]["id"]},
    )
    assert recode.status_code == 409
    assert recode.json()["detail"] == "Books period is locked for this date"
    journal = await owner_client.get(f"/api/v1/journals/{journal_id}")
    codes = {row["account_code"] for row in journal.json()["lines"]}
    assert codes == {"5000", "1100"}


async def test_inactive_rule_does_not_suggest(owner_client: AsyncClient) -> None:
    accounts = await _accounts_by_code(owner_client)
    rule = await _create_telephone_rule(owner_client, accounts)
    patched = await owner_client.patch(
        f"/api/v1/bank-rules/{rule['id']}",
        json={"is_active": False},
    )
    assert patched.status_code == 200
    assert patched.json()["is_active"] is False

    upload = await owner_client.post(
        "/api/v1/bank-imports",
        files={"file": ("tel.csv", TELEPHONE_CSV.encode(), "text/csv")},
    )
    assert upload.status_code == 201
    line = upload.json()["lines"][0]
    assert line["suggested_rule_id"] is None
    assert line["suggested_rule_pattern"] is None
    assert line["suggested_account_code"] is None


async def test_bank_coding_refuses_control_accounts(owner_client: AsyncClient, async_db) -> None:
    """BR10: rules and recode never post straight to receivables, payables or VAT."""
    from uuid import UUID

    from sqlalchemy import update

    from app.models.bank_rule import BankRule

    accounts = await _accounts_by_code(owner_client)
    for code in ("1200", "2100", "2200"):
        refused = await owner_client.post(
            "/api/v1/bank-rules",
            json={
                "bank_account_id": accounts["1100"]["id"],
                "pattern": f"SUPPLIER {code}",
                "target_account_id": accounts[code]["id"],
            },
        )
        assert refused.status_code == 400, refused.text
        assert refused.json()["detail"].endswith("Use Match to settle an invoice or bill.")

    rule = await _create_telephone_rule(owner_client, accounts)
    edit = await owner_client.patch(
        f"/api/v1/bank-rules/{rule['id']}", json={"target_account_id": accounts["2100"]["id"]}
    )
    assert edit.status_code == 400
    assert edit.json()["detail"] == (
        "2100 Accounts payable is a control account. Use Match to settle an invoice or bill."
    )

    # A rule saved before the check: it stays, but stops posting and the line says why.
    await async_db.execute(
        update(BankRule)
        .where(BankRule.id == UUID(rule["id"]))
        .values(target_account_id=UUID(accounts["2100"]["id"]))
    )
    await async_db.commit()
    upload = await owner_client.post(
        "/api/v1/bank-imports",
        files={"file": ("tel.csv", TELEPHONE_CSV.encode(), "text/csv")},
    )
    body = upload.json()
    line = body["lines"][0]
    assert line["suggested_rule_id"] == rule["id"]
    assert line["suggested_rule_blocked"].startswith("2100 Accounts payable is a control account")
    applied = await owner_client.post(
        f"/api/v1/bank-imports/{body['id']}/lines/{line['id']}/apply-rule",
        json={"rule_id": rule["id"]},
    )
    assert applied.status_code == 400
    assert "Use Match" in applied.json()["detail"]
    after = (await owner_client.get(f"/api/v1/bank-imports/{body['id']}")).json()
    assert after["lines"][0]["matched_journal_id"] is None
    assert (await _accounts_by_code(owner_client))["2100"]["balance_zar"] in ("0", "0.00")
    assert (await owner_client.get("/api/v1/bank-rules")).json()[0]["id"] == rule["id"]


async def test_recode_refuses_control_accounts(owner_client: AsyncClient) -> None:
    accounts = await _accounts_by_code(owner_client)
    rule = await _create_telephone_rule(owner_client, accounts)
    body = (
        await owner_client.post(
            "/api/v1/bank-imports",
            files={"file": ("tel.csv", TELEPHONE_CSV.encode(), "text/csv")},
        )
    ).json()
    endpoint = f"/api/v1/bank-imports/{body['id']}/lines/{body['lines'][0]['id']}"
    journal_id = (
        await owner_client.post(f"{endpoint}/apply-rule", json={"rule_id": rule["id"]})
    ).json()["matched_journal_id"]
    refused = await owner_client.post(
        f"{endpoint}/recode", json={"account_id": accounts["1200"]["id"]}
    )
    assert refused.status_code == 400
    assert refused.json()["detail"].startswith("1200 Accounts receivable is a control account")
    journal = (await owner_client.get(f"/api/v1/journals/{journal_id}")).json()
    assert {line["account_code"] for line in journal["lines"]} == {"1100", "5000"}


async def test_recode_records_who_and_which_accounts(owner_client: AsyncClient) -> None:
    """BR9: a recode edits the posted journal in place, so it leaves a history entry."""
    accounts = await _accounts_by_code(owner_client)
    rule = await _create_telephone_rule(owner_client, accounts)
    body = (
        await owner_client.post(
            "/api/v1/bank-imports",
            files={"file": ("tel.csv", TELEPHONE_CSV.encode(), "text/csv")},
        )
    ).json()
    endpoint = f"/api/v1/bank-imports/{body['id']}/lines/{body['lines'][0]['id']}"
    journal_id = (
        await owner_client.post(f"{endpoint}/apply-rule", json={"rule_id": rule["id"]})
    ).json()["matched_journal_id"]
    journal_number = (await owner_client.get(f"/api/v1/journals/{journal_id}")).json()[
        "journal_number"
    ]

    recoded = await owner_client.post(
        f"{endpoint}/recode", json={"account_id": accounts["5010"]["id"]}
    )
    assert recoded.status_code == 200, recoded.text

    note = (
        f"Recoded bank line TELKOM TELEPHONE 082 (R -450.00) on {journal_number} "
        "from 5000 Cost of goods sold to 5010 COGS – Seating."
    )
    for document_type, document_id in (("journal", journal_id), ("bank_import", body["id"])):
        events = (
            await owner_client.get(
                "/api/v1/books-events",
                params={"document_type": document_type, "document_id": document_id},
            )
        ).json()
        recode = [event for event in events if event["action"] == "updated"]
        assert [event["note"] for event in recode] == [note]
        assert recode[0]["actor_email"] is not None
    history = (await owner_client.get("/api/v1/audit/events", params={"source": "books"})).json()[
        "items"
    ]
    assert note in {item["summary"] for item in history}

    same = await owner_client.post(
        f"{endpoint}/recode", json={"account_id": accounts["5010"]["id"]}
    )
    assert same.status_code == 400


async def test_voiding_a_matched_journal_returns_the_line_to_the_queue(
    owner_client: AsyncClient,
) -> None:
    """BR3: the voided journal no longer explains the bank line, so it is unmatched again."""
    accounts = await _accounts_by_code(owner_client)
    rule = await _create_telephone_rule(owner_client, accounts)
    body = (
        await owner_client.post(
            "/api/v1/bank-imports",
            files={"file": ("tel.csv", TELEPHONE_CSV.encode(), "text/csv")},
        )
    ).json()
    line_id = body["lines"][0]["id"]
    journal_id = (
        await owner_client.post(
            f"/api/v1/bank-imports/{body['id']}/lines/{line_id}/apply-rule",
            json={"rule_id": rule["id"]},
        )
    ).json()["matched_journal_id"]

    voided = await owner_client.post(f"/api/v1/journals/{journal_id}/void")
    assert voided.status_code == 200, voided.text

    line = (await owner_client.get(f"/api/v1/bank-imports/{body['id']}")).json()["lines"][0]
    assert line["matched_journal_id"] is None
    assert line["suggested_rule_id"] == rule["id"]
    queue = (await owner_client.get("/api/v1/bank-imports/unmatched-lines")).json()
    assert [row["id"] for row in queue] == [line_id]
    counts = (await owner_client.get("/api/v1/bank-imports/unmatched-counts")).json()
    assert {row["account_code"]: row["unmatched_count"] for row in counts}["1100"] == 1
    # The line can be coded again.
    again = await owner_client.post(
        f"/api/v1/bank-imports/{body['id']}/lines/{line_id}/apply-rule",
        json={"rule_id": rule["id"]},
    )
    assert again.status_code == 200
    assert again.json()["matched_journal_id"] not in (None, journal_id)
