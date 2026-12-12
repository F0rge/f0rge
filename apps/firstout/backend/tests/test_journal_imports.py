"""B7 SimplePay journal CSV import (#568)."""

from __future__ import annotations

from io import BytesIO

from httpx import AsyncClient

BALANCED_CSV = (
    "Date,Narration,Account,Debit,Credit\n"
    "2026-09-01,SimplePay salaries,5000,100.00,\n"
    "2026-09-01,SimplePay salaries,1100,,100.00\n"
)

UNBALANCED_CSV = (
    "Date,Narration,Account,Debit,Credit\n"
    "2026-09-01,SimplePay salaries,5000,100.00,\n"
    "2026-09-01,SimplePay salaries,1100,,50.00\n"
)


def _files(body: str) -> dict:
    return {"file": ("simplepay.csv", BytesIO(body.encode("utf-8")), "text/csv")}


async def _account_balances(client: AsyncClient) -> dict[str, str]:
    resp = await client.get("/api/v1/accounts")
    assert resp.status_code == 200
    return {account["code"]: account["balance_zar"] for account in resp.json()}


async def test_commit_balanced_csv_posts_journal_and_moves_pnl(
    owner_client: AsyncClient,
) -> None:
    resp = await owner_client.post(
        "/api/v1/journal-imports/commit",
        files=_files(BALANCED_CSV),
    )
    assert resp.status_code == 201
    (body,) = resp.json()
    assert body["journal_number"].startswith("JE-")
    assert body["source"] == "import:simplepay"
    assert body["status"] == "posted"
    assert body["memo"] == "SimplePay salaries"
    assert body["entry_date"] == "2026-09-01"
    assert body["debit_total_zar"] == "100.00"
    assert body["credit_total_zar"] == "100.00"

    listed = await owner_client.get("/api/v1/journals")
    assert listed.status_code == 200
    assert any(item["id"] == body["id"] for item in listed.json()["items"])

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


async def test_commit_unbalanced_csv_returns_400(owner_client: AsyncClient) -> None:
    resp = await owner_client.post(
        "/api/v1/journal-imports/commit",
        files=_files(UNBALANCED_CSV),
    )
    assert resp.status_code == 400
    detail = resp.json()["detail"].lower()
    assert "balance" in detail or "line" in detail


async def test_second_commit_same_month_returns_409(owner_client: AsyncClient) -> None:
    first = await owner_client.post(
        "/api/v1/journal-imports/commit",
        files=_files(BALANCED_CSV),
    )
    assert first.status_code == 201

    second = await owner_client.post(
        "/api/v1/journal-imports/commit",
        files=_files(BALANCED_CSV),
    )
    assert second.status_code == 409
    assert second.json()["detail"] == "SimplePay import already exists for this month"


async def test_preview_unbalanced_returns_200_with_errors(
    owner_client: AsyncClient,
) -> None:
    resp = await owner_client.post(
        "/api/v1/journal-imports/preview",
        files=_files(UNBALANCED_CSV),
    )
    assert resp.status_code == 200
    body = resp.json()
    assert body["balanced"] is False
    assert body["errors"]
    assert any("balance" in item["message"].lower() for item in body["errors"])
    assert body["debit_total"] == "100.00"
    assert body["credit_total"] == "50.00"


MULTI_DATE_CSV = (
    "Date,Narration,Account,Debit,Credit\n"
    "2026-09-01,Sept salaries,5000,100.00,\n"
    "2026-09-01,Sept salaries,1100,,100.00\n"
    "2026-10-31,Oct salaries,5000,200.00,\n"
    "2026-10-31,Oct salaries,1100,,200.00\n"
)


async def test_several_dates_post_one_journal_per_date(owner_client: AsyncClient) -> None:
    preview = await owner_client.post(
        "/api/v1/journal-imports/preview", files=_files(MULTI_DATE_CSV)
    )
    assert preview.status_code == 200
    assert [
        (j["entry_date"], j["narration"], j["line_count"], j["debit_total"])
        for j in preview.json()["journals"]
    ] == [("2026-09-01", "Sept salaries", 2, "100.00"), ("2026-10-31", "Oct salaries", 2, "200.00")]

    resp = await owner_client.post("/api/v1/journal-imports/commit", files=_files(MULTI_DATE_CSV))
    assert resp.status_code == 201, resp.text
    assert [(j["entry_date"], j["memo"], j["debit_total_zar"]) for j in resp.json()] == [
        ("2026-09-01", "Sept salaries", "100.00"),
        ("2026-10-31", "Oct salaries", "200.00"),
    ]
    pnl = await owner_client.get(
        "/api/v1/reports/profit-loss", params={"from": "2026-10-01", "to": "2026-10-31"}
    )
    assert {line["code"]: line["amount_zar"] for line in pnl.json()["expenses"]}["5000"] == "200.00"

    # The October import is now a duplicate too, not only the first row's month.
    october = (
        "Date,Narration,Account,Debit,Credit\n"
        "2026-10-25,Oct bonus,5000,5.00,\n"
        "2026-10-25,Oct bonus,1100,,5.00\n"
    )
    again = await owner_client.post("/api/v1/journal-imports/commit", files=_files(october))
    assert again.status_code == 409


async def test_several_dates_with_one_unbalanced_date_import_nothing(
    owner_client: AsyncClient,
) -> None:
    body = MULTI_DATE_CSV.replace("1100,,200.00", "1100,,150.00")
    preview = (
        await owner_client.post("/api/v1/journal-imports/preview", files=_files(body))
    ).json()
    assert preview["balanced"] is False
    assert [e["message"] for e in preview["errors"]] == ["Rows dated 31 Oct 2026 do not balance"]
    resp = await owner_client.post("/api/v1/journal-imports/commit", files=_files(body))
    assert (resp.status_code, resp.json()["detail"]) == (
        400,
        "Rows dated 31 Oct 2026 do not balance",
    )
    assert (await _account_balances(owner_client)).get("5000") in (None, "0", "0.00")


async def test_several_dates_with_one_locked_date_import_nothing(owner_client: AsyncClient) -> None:
    period = await owner_client.post(
        "/api/v1/books-periods", json={"period_from": "2026-10-01", "period_to": "2026-10-31"}
    )
    assert (
        await owner_client.post(f"/api/v1/books-periods/{period.json()['id']}/lock")
    ).status_code == 200
    resp = await owner_client.post("/api/v1/journal-imports/commit", files=_files(MULTI_DATE_CSV))
    assert resp.status_code == 409
    assert resp.json()["detail"] == "Books period is locked for 31 Oct 2026. Nothing was imported."
    listed = (await owner_client.get("/api/v1/journals")).json()
    assert not any(item["source"] == "import:simplepay" for item in listed["items"])
