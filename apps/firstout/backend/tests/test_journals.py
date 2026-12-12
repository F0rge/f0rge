"""B0 manual journals (#561)."""

from __future__ import annotations

import datetime
from decimal import Decimal

from tests.conftest import authenticate_as, create_test_staff
from tests.test_purchase_orders import _relogin_owner

from httpx import AsyncClient


async def _account_ids(client: AsyncClient) -> dict[str, str]:
    resp = await client.get("/api/v1/accounts")
    assert resp.status_code == 200
    return {account["code"]: account["id"] for account in resp.json()}


async def _account_balances(client: AsyncClient) -> dict[str, str]:
    resp = await client.get("/api/v1/accounts")
    assert resp.status_code == 200
    return {account["code"]: account["balance_zar"] for account in resp.json()}


def _manual_body(
    accounts: dict[str, str],
    *,
    status: str = "posted",
    debit: str = "100.00",
    credit: str = "100.00",
) -> dict:
    return {
        "entry_date": "2026-09-01",
        "memo": "Rent",
        "source": "manual",
        "status": status,
        "lines": [
            {"account_id": accounts["5000"], "debit_zar": debit, "credit_zar": "0.00"},
            {"account_id": accounts["1100"], "debit_zar": "0.00", "credit_zar": credit},
        ],
    }


async def test_unauthenticated_create_journal_returns_401(async_client: AsyncClient) -> None:
    resp = await async_client.post(
        "/api/v1/journals",
        json={
            "entry_date": "2026-09-01",
            "status": "posted",
            "lines": [
                {
                    "account_id": "00000000-0000-0000-0000-000000000001",
                    "debit_zar": "100.00",
                    "credit_zar": "0.00",
                },
                {
                    "account_id": "00000000-0000-0000-0000-000000000002",
                    "debit_zar": "0.00",
                    "credit_zar": "100.00",
                },
            ],
        },
    )
    assert resp.status_code == 401


async def test_till_cannot_create_journal(
    async_client: AsyncClient,
    owner_client: AsyncClient,
) -> None:
    accounts = await _account_ids(owner_client)
    await create_test_staff(
        owner_client,
        **{
            "email": "till-journals@example.com",
            "password": "till-password",
            "role": "till",
        },
    )

    async_client.cookies.clear()
    async_client.headers.pop("Authorization", None)
    login_resp = await authenticate_as(async_client, "till-journals@example.com")
    assert login_resp.status_code == 200

    resp = await async_client.post("/api/v1/journals", json=_manual_body(accounts))
    assert resp.status_code == 403


async def test_owner_posts_balanced_journal_moves_coa_and_pnl(
    owner_client: AsyncClient,
) -> None:
    accounts = await _account_ids(owner_client)
    resp = await owner_client.post("/api/v1/journals", json=_manual_body(accounts))
    assert resp.status_code == 201
    body = resp.json()
    assert body["journal_number"] == "JE-0001"
    assert body["status"] == "posted"
    assert body["document_type"] == "manual"
    assert body["source"] == "manual"
    assert body["debit_total_zar"] == "100.00"
    assert body["credit_total_zar"] == "100.00"

    balances = await _account_balances(owner_client)
    assert balances["5000"] == "100.00"
    assert balances["1100"] == "-100.00"

    pnl = await owner_client.get(
        "/api/v1/reports/profit-loss",
        params={"from": "2026-09-01", "to": "2026-09-30"},
    )
    assert pnl.status_code == 200
    expenses = {line["code"]: line["amount_zar"] for line in pnl.json()["expenses"]}
    assert expenses["5000"] == "100.00"


async def test_unbalanced_journal_rejected(owner_client: AsyncClient) -> None:
    accounts = await _account_ids(owner_client)
    resp = await owner_client.post(
        "/api/v1/journals",
        json=_manual_body(accounts, debit="100.00", credit="50.00"),
    )
    assert resp.status_code == 400


async def test_draft_excluded_from_balances_until_posted(owner_client: AsyncClient) -> None:
    accounts = await _account_ids(owner_client)
    before = await _account_balances(owner_client)
    created = await owner_client.post(
        "/api/v1/journals",
        json=_manual_body(accounts, status="draft"),
    )
    assert created.status_code == 201
    assert created.json()["status"] == "draft"
    assert created.json()["journal_number"] == "JE-0001"

    after_draft = await _account_balances(owner_client)
    assert after_draft["5000"] == before["5000"]
    assert after_draft["1100"] == before["1100"]

    posted = await owner_client.post(f"/api/v1/journals/{created.json()['id']}/post")
    assert posted.status_code == 200
    assert posted.json()["status"] == "posted"

    after_post = await _account_balances(owner_client)
    assert after_post["5000"] == "100.00"
    assert after_post["1100"] == "-100.00"


async def test_void_keeps_history_and_nets_to_zero(owner_client: AsyncClient) -> None:
    accounts = await _account_ids(owner_client)
    created = await owner_client.post("/api/v1/journals", json=_manual_body(accounts))
    assert created.status_code == 201
    original_id = created.json()["id"]

    voided = await owner_client.post(f"/api/v1/journals/{original_id}/void")
    assert voided.status_code == 200
    assert voided.json()["status"] == "voided"
    assert voided.json()["id"] == original_id
    reversing_id = voided.json()["voided_by_id"]
    assert reversing_id is not None

    original_get = await owner_client.get(f"/api/v1/journals/{original_id}")
    assert original_get.status_code == 200
    assert original_get.json()["status"] == "voided"

    reversing = await owner_client.get(f"/api/v1/journals/{reversing_id}")
    assert reversing.status_code == 200
    assert reversing.json()["status"] == "posted"
    assert reversing.json()["memo"] == "Void of JE-0001"
    assert reversing.json()["source"] == "void"
    assert reversing.json()["journal_number"] == "JE-0002"

    listed = await owner_client.get("/api/v1/journals")
    assert listed.status_code == 200
    ids = {row["id"] for row in listed.json()["items"]}
    assert original_id in ids
    assert reversing_id in ids

    balances = await _account_balances(owner_client)
    assert balances["5000"] in ("0", "0.00")
    assert balances["1100"] in ("0", "0.00")


async def test_invoice_still_posts_after_journals(owner_client: AsyncClient) -> None:
    customer_resp = await owner_client.post(
        "/api/v1/customers",
        json={"name": "Journal Smoke Customer"},
    )
    assert customer_resp.status_code == 201
    resp = await owner_client.post(
        "/api/v1/invoices",
        json={
            "customer_id": customer_resp.json()["id"],
            "issue_date": "2026-09-01",
            "lines": [{"description": "Table", "qty": 1, "unit_ex_vat": "1000.00"}],
        },
    )
    assert resp.status_code == 201
    balances = await _account_balances(owner_client)
    assert balances["1200"] == "1150.00"


async def test_journals_with_stock_cost_need_cost_access_to_post_or_void(
    owner_client: AsyncClient,
) -> None:
    """A Books role without stock.cost.view cannot reach a journal on Inventory by id, so it
    cannot post or void one either; other journals work as before."""
    accounts = await _account_ids(owner_client)

    async def journal(status: str, debit_code: str) -> str:
        body = _manual_body(accounts, status=status)
        body["lines"][0]["account_id"] = accounts[debit_code]
        resp = await owner_client.post("/api/v1/journals", json=body)
        assert resp.status_code == 201, resp.text
        return resp.json()["id"]

    stock_draft, stock_posted = await journal("draft", "1300"), await journal("posted", "1300")
    rent_draft = await journal("draft", "5000")
    role = await owner_client.post(
        "/api/v1/roles", json={"name": "Journal clerk", "permissions": ["books.mutate"]}
    )
    assert role.status_code == 201, role.text
    email = "journal-clerk@example.com"
    await create_test_staff(owner_client, email=email, role=role.json()["slug"])

    owner_client.headers.pop("Authorization", None)
    assert (await authenticate_as(owner_client, email)).status_code == 200
    for request in (
        owner_client.get(f"/api/v1/journals/{stock_draft}"),
        owner_client.post(f"/api/v1/journals/{stock_draft}/post"),
        owner_client.post(f"/api/v1/journals/{stock_posted}/void"),
    ):
        resp = await request
        assert (resp.status_code, resp.json()["detail"]) == (404, "Journal not found")
    assert (await owner_client.post(f"/api/v1/journals/{rent_draft}/post")).status_code == 200

    await _relogin_owner(owner_client)
    posted = await owner_client.post(f"/api/v1/journals/{stock_draft}/post")
    voided = await owner_client.post(f"/api/v1/journals/{stock_posted}/void")
    assert (posted.status_code, posted.json()["status"]) == (200, "posted")
    assert (voided.status_code, voided.json()["status"]) == (200, "voided")


async def test_reversal_of_a_voided_journal_cannot_be_voided(owner_client: AsyncClient) -> None:
    """Voiding the reversal would put the voided journal's money back while it reads Voided."""
    accounts = await _account_ids(owner_client)
    original = (await owner_client.post("/api/v1/journals", json=_manual_body(accounts))).json()
    voided = await owner_client.post(f"/api/v1/journals/{original['id']}/void")
    assert voided.status_code == 200, voided.text
    reversal_id = voided.json()["voided_by_id"]
    reversal = (await owner_client.get(f"/api/v1/journals/{reversal_id}")).json()
    assert (reversal["reverses_id"], reversal["reverses_number"]) == (
        original["id"],
        original["journal_number"],
    )

    again = await owner_client.post(f"/api/v1/journals/{reversal_id}/void")
    assert again.status_code == 400
    assert again.json()["detail"] == (
        f"{reversal['journal_number']} reverses {original['journal_number']} and cannot be "
        f"reversed. To bring {original['journal_number']} back, copy it to a new journal."
    )
    balances = await _account_balances(owner_client)
    assert Decimal(balances["5000"]) == 0
    assert (await owner_client.get(f"/api/v1/journals/{reversal_id}")).json()["status"] == "posted"
    assert (await owner_client.get(f"/api/v1/journals/{original['id']}")).json()[
        "reverses_id"
    ] is None


async def test_draft_journal_can_be_edited_then_posted(owner_client: AsyncClient) -> None:
    accounts = await _account_ids(owner_client)
    draft = (
        await owner_client.post("/api/v1/journals", json=_manual_body(accounts, status="draft"))
    ).json()
    edit = {
        "entry_date": "2026-09-15",
        "memo": "Rent, corrected",
        "lines": [
            {"account_id": accounts["5000"], "debit_zar": "120.00", "credit_zar": "0"},
            {"account_id": accounts["2100"], "debit_zar": "0", "credit_zar": "120.00"},
        ],
    }
    resp = await owner_client.patch(f"/api/v1/journals/{draft['id']}", json=edit)
    assert resp.status_code == 200, resp.text
    body = resp.json()
    assert (body["journal_number"], body["status"], body["entry_date"], body["memo"]) == (
        draft["journal_number"],
        "draft",
        "2026-09-15",
        "Rent, corrected",
    )
    assert sorted(
        (line["account_code"], line["debit_zar"], line["credit_zar"]) for line in body["lines"]
    ) == [
        ("2100", "0.00", "120.00"),
        ("5000", "120.00", "0.00"),
    ]
    unbalanced = {**edit, "lines": [{**edit["lines"][0], "debit_zar": "1.00"}, edit["lines"][1]]}
    assert (
        await owner_client.patch(f"/api/v1/journals/{draft['id']}", json=unbalanced)
    ).status_code == 400

    posted = await owner_client.post(f"/api/v1/journals/{draft['id']}/post")
    assert posted.status_code == 200
    balances = await _account_balances(owner_client)
    assert (Decimal(balances["5000"]), Decimal(balances["2100"]), Decimal(balances["1100"])) == (
        120,
        -120,
        0,
    )

    for request in (
        owner_client.patch(f"/api/v1/journals/{draft['id']}", json=edit),
        owner_client.delete(f"/api/v1/journals/{draft['id']}"),
    ):
        resp = await request
        assert resp.status_code == 400
    voided = await owner_client.post(f"/api/v1/journals/{draft['id']}/void")
    assert voided.status_code == 200
    assert (await owner_client.delete(f"/api/v1/journals/{draft['id']}")).status_code == 400
    assert (
        await owner_client.patch(f"/api/v1/journals/{draft['id']}", json=edit)
    ).status_code == 400


async def test_draft_journal_can_be_deleted(owner_client: AsyncClient, async_db) -> None:
    accounts = await _account_ids(owner_client)
    draft = (
        await owner_client.post("/api/v1/journals", json=_manual_body(accounts, status="draft"))
    ).json()
    assert (await owner_client.delete(f"/api/v1/journals/{draft['id']}")).status_code == 204
    assert (await owner_client.get(f"/api/v1/journals/{draft['id']}")).status_code == 404
    listed = (await owner_client.get("/api/v1/journals")).json()["items"]
    assert draft["id"] not in [item["id"] for item in listed]
    # The number is not reused: the next journal leaves a gap.
    following = (
        await owner_client.post("/api/v1/journals", json=_manual_body(accounts, status="draft"))
    ).json()
    assert following["journal_number"] != draft["journal_number"]

    from app.models.team import Team
    from app.models.journal import JournalDocumentType, JournalEntry, JournalStatus
    import uuid as _uuid

    other = Team(name="Other", slug="journal-draft-other")
    async_db.add(other)
    await async_db.flush()
    stranger_id = _uuid.uuid4()
    async_db.add(
        JournalEntry(
            id=stranger_id,
            team_id=other.id,
            document_type=JournalDocumentType.MANUAL,
            document_id=stranger_id,
            status=JournalStatus.DRAFT,
            entry_date=datetime.date(2026, 9, 1),
            journal_number="JE-OTHER-1",
        )
    )
    await async_db.flush()
    assert (await owner_client.delete(f"/api/v1/journals/{stranger_id}")).status_code == 404
    edit = {"entry_date": "2026-09-01", "lines": _manual_body(accounts)["lines"]}
    assert (
        await owner_client.patch(f"/api/v1/journals/{stranger_id}", json=edit)
    ).status_code == 404
    assert await async_db.get(JournalEntry, stranger_id) is not None


async def test_editing_or_deleting_a_draft_needs_books_mutate(owner_client: AsyncClient) -> None:
    accounts = await _account_ids(owner_client)
    draft = (
        await owner_client.post("/api/v1/journals", json=_manual_body(accounts, status="draft"))
    ).json()
    email = "till-drafts@example.com"
    await create_test_staff(owner_client, email=email, role="till")
    owner_client.headers.pop("Authorization", None)
    assert (await authenticate_as(owner_client, email)).status_code == 200
    assert (await owner_client.delete(f"/api/v1/journals/{draft['id']}")).status_code == 403
    edit = {"entry_date": "2026-09-01", "lines": _manual_body(accounts)["lines"]}
    assert (
        await owner_client.patch(f"/api/v1/journals/{draft['id']}", json=edit)
    ).status_code == 403
