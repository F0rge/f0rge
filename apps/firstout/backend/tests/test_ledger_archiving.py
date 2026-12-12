"""Archive guards and historical reporting for the chart of accounts."""

from __future__ import annotations

import uuid
from decimal import Decimal

import pytest
from sqlalchemy.ext.asyncio import AsyncSession

from app.models.account import Account
from tests.conftest import ClerkTestClient


async def _account(client: ClerkTestClient, code: str, kind: str) -> dict:
    response = await client.post(
        "/api/v1/accounts", json={"code": code, "name": f"B4 {kind}", "type": kind}
    )
    assert response.status_code == 201
    return response.json()


async def _accounts(client: ClerkTestClient) -> dict[str, dict]:
    response = await client.get("/api/v1/accounts")
    assert response.status_code == 200
    return {account["code"]: account for account in response.json()}


def _journal(debit: dict, credit: dict, date: str = "2026-09-10", status: str = "posted") -> dict:
    return {
        "entry_date": date,
        "status": status,
        "lines": [
            {"account_id": debit["id"], "debit_zar": "75.00", "credit_zar": "0.00"},
            {"account_id": credit["id"], "debit_zar": "0.00", "credit_zar": "75.00"},
        ],
    }


async def _archive(client: ClerkTestClient, account: dict, archived: bool = True):
    return await client.patch(f"/api/v1/accounts/{account['id']}", json={"is_archived": archived})


async def test_system_account_cannot_be_archived_even_at_zero(
    owner_client: ClerkTestClient,
) -> None:
    # Keep the fixture's Clerk linkage when the rejected write rolls back its savepoint.
    await owner_client.test_db.commit()
    sales = (await _accounts(owner_client))["4000"]
    assert sales["is_system"] and Decimal(sales["balance_zar"]) == 0
    response = await _archive(owner_client, sales)
    assert response.status_code == 409
    assert "System posting accounts are protected" == response.json()["detail"]
    assert not (await _accounts(owner_client))["4000"]["is_archived"]


async def test_nonzero_debit_and_credit_block_archive(owner_client: ClerkTestClient) -> None:
    asset = await _account(owner_client, "9901", "asset")
    income = await _account(owner_client, "9902", "income")
    posted = await owner_client.post("/api/v1/journals", json=_journal(asset, income))
    assert posted.status_code == 201

    for account in (asset, income):
        response = await _archive(owner_client, account)
        assert response.status_code == 409
        assert response.json()["detail"] == "Clear the account balance before archiving it"

    rows = await _accounts(owner_client)
    assert Decimal(rows["9901"]["balance_zar"]) == Decimal("75.00")
    assert Decimal(rows["9902"]["balance_zar"]) == Decimal("-75.00")
    assert not rows["9901"]["is_archived"]
    assert not rows["9902"]["is_archived"]


async def test_ledger_workspace_explains_blocked_archive(owner_client: ClerkTestClient) -> None:
    asset = await _account(owner_client, "9901", "asset")
    bank = (await _accounts(owner_client))["1100"]
    posted = await owner_client.post("/api/v1/journals", json=_journal(asset, bank))
    assert posted.status_code == 201
    prepared = await owner_client.post(
        "/api/v1/record-workspaces/accounts/preflight",
        json={"ids": [asset["id"]], "action": "archive"},
    )
    assert prepared.status_code == 200
    workspace = await owner_client.post(
        "/api/v1/record-workspaces/accounts/query",
        json={"lifecycle": "active", "q": "9901"},
    )
    assert workspace.status_code == 200
    assert [row["id"] for row in workspace.json()["items"]] == [asset["id"]]
    assert prepared.json()["eligible_count"] == 0
    assert (
        prepared.json()["blocked"][0]["reason"] == "Clear the account balance before archiving it"
    )


@pytest.mark.parametrize(
    ("report", "params", "section", "code", "amount_key"),
    [
        ("trial-balance", {"as_of": "2026-09-30"}, "lines", "9901", "debit_zar"),
        ("balance-sheet", {"as_of": "2026-09-30"}, "assets", "9901", "balance_zar"),
        ("profit-loss", {"from": "2026-09-01", "to": "2026-09-30"}, "income", "9902", "amount_zar"),
    ],
)
async def test_historical_reports_include_accounts_archived_after_they_net_to_zero(
    owner_client: ClerkTestClient,
    report: str,
    params: dict,
    section: str,
    code: str,
    amount_key: str,
) -> None:
    asset = await _account(owner_client, "9901", "asset")
    income = await _account(owner_client, "9902", "income")
    first = await owner_client.post("/api/v1/journals", json=_journal(asset, income))
    assert first.status_code == 201
    later = await owner_client.post(
        "/api/v1/journals", json=_journal(income, asset, date="2026-10-10")
    )
    assert later.status_code == 201
    for account in (asset, income):
        archived = await _archive(owner_client, account)
        assert archived.status_code == 200
        assert archived.json()["is_archived"]

    response = await owner_client.get(f"/api/v1/reports/{report}", params=params)
    assert response.status_code == 200
    body = response.json()
    by_code = {line["code"]: line for line in body[section]}
    assert Decimal(by_code[code][amount_key]) == Decimal("75.00")
    if report == "trial-balance":
        assert Decimal(by_code["9902"]["credit_zar"]) == Decimal("75.00")
        assert (
            Decimal(body["total_debit_zar"])
            == Decimal(body["total_credit_zar"])
            == Decimal("75.00")
        )
        current = await owner_client.get(
            "/api/v1/reports/trial-balance", params={"as_of": "2026-10-31"}
        )
        assert current.status_code == 200
        assert {line["code"] for line in current.json()["lines"]} == {"9901", "9902"}
        assert Decimal(current.json()["total_debit_zar"]) == 0
        assert Decimal(current.json()["total_credit_zar"]) == 0
    if report == "balance-sheet":
        assert Decimal(body["total_assets_zar"]) == Decimal(body["equity_zar"]) == Decimal("75.00")
        assert Decimal(body["total_liabilities_zar"]) == 0


@pytest.mark.parametrize("existing_draft", [False, True])
async def test_archived_account_cannot_receive_new_postings(
    owner_client: ClerkTestClient, existing_draft: bool
) -> None:
    asset = await _account(owner_client, "9901", "asset")
    bank = (await _accounts(owner_client))["1100"]
    if existing_draft:
        draft = await owner_client.post(
            "/api/v1/journals", json=_journal(asset, bank, status="draft")
        )
        assert draft.status_code == 201
        draft_url = f"/api/v1/journals/{draft.json()['id']}"

    assert (await _archive(owner_client, asset)).status_code == 200
    if existing_draft:
        denied = await owner_client.post(f"{draft_url}/post")
    else:
        denied = await owner_client.post("/api/v1/journals", json=_journal(asset, bank))
    assert denied.status_code == 409
    assert denied.json()["detail"] == "Account 9901 is archived"
    trial = await owner_client.get("/api/v1/reports/trial-balance", params={"as_of": "2026-09-30"})
    assert trial.status_code == 200 and trial.json()["lines"] == []
    if existing_draft:
        current = await owner_client.get(draft_url)
        assert current.status_code == 200 and current.json()["status"] == "draft"
        assert (await _archive(owner_client, asset, archived=False)).status_code == 200
        assert (await owner_client.post(f"{draft_url}/post")).status_code == 200


async def test_cash_summary_retains_activity_on_archived_bank_account(
    owner_client: ClerkTestClient,
) -> None:
    asset = await _account(owner_client, "9901", "asset")
    bank = (await _accounts(owner_client))["1100"]
    flagged = await owner_client.patch(f"/api/v1/accounts/{asset['id']}", json={"is_bank": True})
    assert flagged.status_code == 200
    for debit, credit in ((asset, bank), (bank, asset)):
        posted = await owner_client.post("/api/v1/journals", json=_journal(debit, credit))
        assert posted.status_code == 201
    assert (await _archive(owner_client, asset)).status_code == 200

    params = {"from": "2026-09-01", "to": "2026-09-30"}
    for selected_account in ({}, {"account_id": asset["id"]}):
        cash = await owner_client.get(
            "/api/v1/reports/cash-summary", params=params | selected_account
        )
        assert cash.status_code == 200
        by_code = {row["code"]: row for row in cash.json()["accounts"]}
        assert Decimal(by_code["9901"]["cash_in_zar"]) == Decimal("75.00")
        assert Decimal(by_code["9901"]["cash_out_zar"]) == Decimal("75.00")


async def test_invoice_posts_only_after_legacy_archived_sales_is_restored(
    owner_client: ClerkTestClient, async_db: AsyncSession
) -> None:
    sales = (await _accounts(owner_client))["4000"]
    legacy = await async_db.get(Account, uuid.UUID(sales["id"]))
    assert legacy is not None
    legacy.is_archived = True
    await async_db.flush()

    customer = await owner_client.post("/api/v1/customers", json={"name": "B4 Customer"})
    assert customer.status_code == 201
    body = {
        "customer_id": customer.json()["id"],
        "issue_date": "2026-09-10",
        "lines": [{"description": "Desk", "qty": 1, "unit_ex_vat": "100.00"}],
    }
    denied = await owner_client.post("/api/v1/invoices", json=body)
    assert denied.status_code == 409
    assert denied.json()["detail"] == "Account 4000 is archived"
    invoices = await owner_client.get("/api/v1/invoices")
    assert invoices.status_code == 200 and invoices.json()["items"] == []
    assert (await _archive(owner_client, sales, archived=False)).status_code == 200
    assert (await owner_client.post("/api/v1/invoices", json=body)).status_code == 201
