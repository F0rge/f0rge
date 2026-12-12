from __future__ import annotations

import datetime
import uuid
from decimal import Decimal

from httpx import AsyncClient
from sqlalchemy.ext.asyncio import AsyncSession

from app.crud.account import AccountCRUD
from app.models.account import Account, AccountType
from app.models.bank_import import BankImport, BankImportLine
from app.models.team import Team
from tests.conftest import authenticate_as, create_test_staff
from tests.test_journals import _account_ids
from tests.test_ledger_invoices import _create_customer

SEPT = {"from": "2026-09-01", "to": "2026-09-30"}


async def _journal(
    client: AsyncClient,
    ids: dict[str, str],
    debit: str,
    credit: str,
    amount: str,
    date: str,
    memo: str = "Entry",
    status: str = "posted",
) -> dict:
    resp = await client.post(
        "/api/v1/journals",
        json={
            "entry_date": date,
            "memo": memo,
            "status": status,
            "lines": [
                {"account_id": ids[debit], "debit_zar": amount, "credit_zar": "0"},
                {"account_id": ids[credit], "debit_zar": "0", "credit_zar": amount},
            ],
        },
    )
    assert resp.status_code == 201, resp.text
    return resp.json()


def _ledger(client: AsyncClient, account_id: str, **params):
    return client.get(f"/api/v1/accounts/{account_id}/ledger", params={**SEPT, **params})


async def test_account_ledger_runs_balance_across_pages_and_matches_balances(
    owner_client: AsyncClient, async_db: AsyncSession
) -> None:
    ids = await _account_ids(owner_client)
    await _journal(owner_client, ids, "1100", "3000", "1000.00", "2026-08-15", "Opening cash")
    await _journal(owner_client, ids, "1100", "4000", "200.00", "2026-09-02", "Cash sale")
    rent = await _journal(owner_client, ids, "5000", "1100", "50.00", "2026-09-05", "Rent")
    await _journal(owner_client, ids, "5000", "1100", "30.00", "2026-09-10", "Wages")
    await _journal(owner_client, ids, "5000", "1100", "999.00", "2026-09-11", status="draft")
    await _journal(owner_client, ids, "1100", "4000", "7.00", "2026-10-01", "Next month")
    voided = await owner_client.post(f"/api/v1/journals/{rent['id']}/void")
    assert voided.status_code == 200

    first = (await _ledger(owner_client, ids["1100"], limit=2)).json()
    second = (await _ledger(owner_client, ids["1100"], limit=2, offset=2)).json()
    assert first["total"] == second["total"] == 4  # draft and October left out
    assert Decimal(first["opening_zar"]) == 1000
    rows = first["items"] + second["items"]
    assert [r["memo"] for r in rows] == [
        "Cash sale",
        "Rent",
        "Void of " + rent["journal_number"],
        "Wages",
    ]
    assert [Decimal(r["balance_zar"]) for r in rows] == [1200, 1150, 1200, 1170]
    assert [r["status"] for r in rows][1:3] == ["voided", "posted"]
    assert rows[0]["reconciled"] is False  # a bank account says whether it is reconciled
    assert Decimal(first["closing_zar"]) == 1170

    crud = AccountCRUD(async_db)
    bank = uuid.UUID(ids["1100"])
    end = datetime.date(2026, 9, 30)
    closing = (await crud.get_balances(bank, as_of=end))[bank]
    movement = (await crud.get_balances(bank, from_date=datetime.date(2026, 9, 1), as_of=end))[bank]
    assert Decimal(first["closing_zar"]) == closing
    assert Decimal(first["closing_zar"]) - Decimal(first["opening_zar"]) == movement
    assert Decimal(first["debit_zar"]) - Decimal(first["credit_zar"]) == movement

    # Filters narrow the rows; the balance stays the account's balance after each posting.
    wages = (await _ledger(owner_client, ids["1100"], q="wages")).json()
    assert [(r["memo"], Decimal(r["balance_zar"])) for r in wages["items"]] == [("Wages", 1170)]
    sales = (await _ledger(owner_client, ids["4000"])).json()
    assert sales["items"][0]["reconciled"] is None
    assert (await _ledger(owner_client, ids["1100"], source="invoice")).json()["total"] == 0


async def test_account_ledger_names_source_document_and_reconciliation(
    owner_client: AsyncClient, async_db: AsyncSession
) -> None:
    ids = await _account_ids(owner_client)
    customer = await _create_customer(owner_client)
    invoice = await owner_client.post(
        "/api/v1/invoices",
        json={
            "customer_id": customer,
            "issue_date": "2026-09-03",
            "lines": [{"description": "Table", "qty": 1, "unit_ex_vat": "100.00"}],
        },
    )
    assert invoice.status_code == 201, invoice.text
    rows = (await _ledger(owner_client, ids["1200"], source="invoice")).json()["items"]
    assert len(rows) == 1
    assert rows[0]["document_number"] == invoice.json()["invoice_number"]
    assert rows[0]["document_id"] == invoice.json()["id"]
    assert rows[0]["party"] == invoice.json()["customer_name"]
    assert (await _ledger(owner_client, ids["1200"], q=rows[0]["party"])).json()["total"] == 1

    cash = await _journal(owner_client, ids, "1100", "4000", "40.00", "2026-09-04", "Banked")
    statement = BankImport(filename="s.csv", line_count=1, account_id=uuid.UUID(ids["1100"]))
    async_db.add(statement)
    await async_db.flush()
    async_db.add(
        BankImportLine(
            import_id=statement.id,
            transaction_date=datetime.date(2026, 9, 4),
            description="Deposit",
            amount_zar=Decimal("40.00"),
            matched_journal_id=uuid.UUID(cash["id"]),
        )
    )
    await async_db.flush()
    (row,) = (await _ledger(owner_client, ids["1100"], q="Banked")).json()["items"]
    assert row["reconciled"] is True


async def test_account_ledger_follows_cost_access_and_tenancy(
    owner_client: AsyncClient, async_db: AsyncSession
) -> None:
    ids = await _account_ids(owner_client)
    await _journal(owner_client, ids, "1300", "1100", "60.00", "2026-09-02", "Stock bought")
    await _journal(owner_client, ids, "5000", "1100", "10.00", "2026-09-03", "Rent")
    other = Team(name="Other", slug="account-ledger-other")
    async_db.add(other)
    await async_db.flush()
    stranger = Account(team_id=other.id, code="9900", type=AccountType.ASSET, name="Theirs")
    async_db.add(stranger)
    await async_db.flush()
    assert (await _ledger(owner_client, str(stranger.id))).status_code == 404
    assert (await _ledger(owner_client, ids["1100"])).json()["total"] == 2

    role = await owner_client.post(
        "/api/v1/roles", json={"name": "Ledger clerk", "permissions": ["books.mutate"]}
    )
    email = "ledger-nocost@example.com"
    await create_test_staff(owner_client, email=email, role=role.json()["slug"])
    owner_client.headers.pop("Authorization", None)
    assert (await authenticate_as(owner_client, email)).status_code == 200
    bank = (await _ledger(owner_client, ids["1100"])).json()
    assert [r["memo"] for r in bank["items"]] == ["Rent"]
    assert Decimal(bank["closing_zar"]) == -10
    assert (await _ledger(owner_client, ids["1300"])).status_code == 404


async def test_account_ledger_requires_staff(async_client: AsyncClient) -> None:
    resp = await async_client.get(f"/api/v1/accounts/{uuid.uuid4()}/ledger", params=SEPT)
    assert resp.status_code == 401
