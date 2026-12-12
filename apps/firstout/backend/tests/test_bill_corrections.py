"""Correcting bills: draft edits and discards, approved-bill limits."""

from __future__ import annotations

from decimal import Decimal

from httpx import AsyncClient

from tests.conftest import authenticate_as, create_test_staff


async def _supplier(client: AsyncClient, name: str) -> str:
    resp = await client.post("/api/v1/suppliers", json={"name": name, "default_currency": "ZAR"})
    assert resp.status_code == 201
    return resp.json()["id"]


async def _bill(client: AsyncClient, supplier_id: str, ref: str, **extra):
    body = {
        "supplier_id": supplier_id,
        "supplier_ref": ref,
        "issue_date": "2026-09-01",
        "currency": "ZAR",
        "lines": [{"description": "Fabric", "qty": 1, "unit_amount": "1000.00"}],
        **extra,
    }
    return await client.post("/api/v1/bills", json=body)


async def _ap(client: AsyncClient) -> Decimal:
    accounts = (await client.get("/api/v1/accounts")).json()
    return Decimal(next(a["balance_zar"] for a in accounts if a["code"] == "2100"))


async def _history_notes(client: AsyncClient, bill_id: str) -> list[str]:
    resp = await client.get(
        "/api/v1/books-events", params={"document_type": "bill", "document_id": bill_id}
    )
    assert resp.status_code == 200
    return [event["note"] for event in resp.json()]


async def test_a_draft_can_be_corrected_in_full(owner_client: AsyncClient) -> None:
    supplier = await _supplier(owner_client, "Draft Edit Supplier")
    draft = (await _bill(owner_client, supplier, "SUP-77", approval_status="draft")).json()

    patched = await owner_client.patch(
        f"/api/v1/bills/{draft['id']}",
        json={
            "supplier_ref": "SUP-78",
            "issue_date": "2026-09-03",
            "due_date": "2026-10-03",
            "currency": "usd",
            "fx_to_zar": "18.5",
            "lines": [
                {"description": "Fabric", "qty": 2, "unit_amount": "50.00"},
                {"description": "Thread", "qty": 1, "unit_amount": "0.01"},
            ],
            "notes": "Corrected",
        },
    )
    assert patched.status_code == 200, patched.text
    bill = patched.json()
    assert bill["supplier_ref"] == "SUP-78"
    assert bill["issue_date"] == "2026-09-03" and bill["due_date"] == "2026-10-03"
    assert bill["currency"] == "USD" and Decimal(bill["fx_to_zar"]) == Decimal("18.5")
    assert bill["amount_foreign"] == "100.01" and bill["amount_zar"] == "1850.19"
    assert [line["description"] for line in bill["lines"]] == ["Fabric", "Thread"]
    assert bill["notes"] == "Corrected" and bill["approval_status"] == "draft"
    assert "Draft changed" in await _history_notes(owner_client, draft["id"])
    # Still a draft: nothing reached the books.
    assert await _ap(owner_client) == 0


async def test_draft_edit_checks_dates_rate_and_reference(owner_client: AsyncClient) -> None:
    supplier = await _supplier(owner_client, "Draft Check Supplier")
    await _bill(owner_client, supplier, "TAKEN", approval_status="draft")
    draft = (await _bill(owner_client, supplier, "FREE", approval_status="draft")).json()
    url = f"/api/v1/bills/{draft['id']}"

    taken = await owner_client.patch(url, json={"supplier_ref": "taken"})
    assert taken.status_code == 409
    no_rate = await owner_client.patch(url, json={"currency": "EUR"})
    assert no_rate.status_code == 400 and "fx_to_zar" in no_rate.json()["detail"]
    late = await owner_client.patch(url, json={"issue_date": "2026-12-01"})
    assert late.status_code == 400 and "due date" in late.json()["detail"]
    empty = await owner_client.patch(url, json={"lines": None})
    assert empty.status_code == 400
    # Keeping its own reference is not a clash.
    same = await owner_client.patch(url, json={"supplier_ref": "FREE"})
    assert same.status_code == 200, same.text


async def test_an_approved_bill_refuses_changes_to_what_it_posted(
    owner_client: AsyncClient,
) -> None:
    supplier = await _supplier(owner_client, "Approved Edit Supplier")
    bill = (await _bill(owner_client, supplier, "APP-1")).json()
    url = f"/api/v1/bills/{bill['id']}"

    refused = await owner_client.patch(
        url, json={"lines": [{"description": "Fabric", "qty": 1, "unit_amount": "100.00"}]}
    )
    assert refused.status_code == 400
    assert refused.json()["detail"].startswith("An approved bill can only change its due date")
    assert (await owner_client.get(url)).json()["amount_zar"] == "1000.00"
    assert await _ap(owner_client) == Decimal("-1000.00")

    details = await owner_client.patch(url, json={"due_date": "2026-11-01", "notes": "Call them"})
    assert details.status_code == 200
    assert details.json()["due_date"] == "2026-11-01" and details.json()["notes"] == "Call them"


async def test_an_archived_draft_frees_its_supplier_reference(owner_client: AsyncClient) -> None:
    supplier = await _supplier(owner_client, "Recapture Supplier")
    draft = (await _bill(owner_client, supplier, "SUP-77", approval_status="draft")).json()
    assert (await owner_client.post(f"/api/v1/bills/{draft['id']}/archive")).status_code == 200

    again = await _bill(owner_client, supplier, "sup-77", approval_status="draft")
    assert again.status_code == 201, again.text
    # The old draft cannot come back while its reference is on the new bill.
    restore = await owner_client.post(f"/api/v1/bills/{draft['id']}/restore")
    assert restore.status_code == 409

    # An archived approved bill keeps its reference: it is in the books.
    approved = (await _bill(owner_client, supplier, "SUP-90")).json()
    await owner_client.patch(f"/api/v1/bills/{approved['id']}", json={"notes": "x"})
    assert (await _bill(owner_client, supplier, "SUP-90")).status_code == 409


async def test_a_draft_can_be_discarded_but_an_approved_bill_cannot(
    owner_client: AsyncClient,
) -> None:
    supplier = await _supplier(owner_client, "Discard Supplier")
    draft = (await _bill(owner_client, supplier, "DIS-1", approval_status="draft")).json()
    approved = (await _bill(owner_client, supplier, "DIS-2")).json()

    assert (await owner_client.delete(f"/api/v1/bills/{draft['id']}")).status_code == 204
    assert (await owner_client.get(f"/api/v1/bills/{draft['id']}")).status_code == 404
    assert "Draft BILL-" in (await _history_notes(owner_client, draft["id"]))[-1]
    # Its reference is free again.
    assert (await _bill(owner_client, supplier, "DIS-1")).status_code == 201

    refused = await owner_client.delete(f"/api/v1/bills/{approved['id']}")
    assert refused.status_code == 400 and "can't be discarded" in refused.json()["detail"]
    assert (await owner_client.get(f"/api/v1/bills/{approved['id']}")).status_code == 200


async def test_draft_corrections_need_books_permission(
    async_client: AsyncClient, owner_client: AsyncClient
) -> None:
    supplier = await _supplier(owner_client, "Perm Draft Supplier")
    draft = (await _bill(owner_client, supplier, "PERM-9", approval_status="draft")).json()
    await create_test_staff(owner_client, email="till-drafts@example.com", role="till")
    async_client.headers.pop("Authorization", None)
    assert (await authenticate_as(async_client, "till-drafts@example.com")).status_code == 200
    assert (await async_client.delete(f"/api/v1/bills/{draft['id']}")).status_code == 403
    patched = await async_client.patch(f"/api/v1/bills/{draft['id']}", json={"notes": "x"})
    assert patched.status_code == 403


async def test_a_draft_in_a_locked_month_says_so_and_approves_after_a_date_change(
    owner_client: AsyncClient,
) -> None:
    supplier = await _supplier(owner_client, "Late Supplier")
    draft = (await _bill(owner_client, supplier, "LATE-1", approval_status="draft")).json()
    period = await owner_client.post(
        "/api/v1/books-periods", json={"period_from": "2026-09-01", "period_to": "2026-09-30"}
    )
    assert period.status_code == 201, period.text
    lock = await owner_client.post(f"/api/v1/books-periods/{period.json()['id']}/lock")
    assert lock.status_code == 200

    refused = await owner_client.post(f"/api/v1/bills/{draft['id']}/approve")
    assert refused.status_code == 409
    assert refused.json()["detail"] == (
        "The books from 1 Sep 2026 to 30 Sep 2026 are locked, so this bill can't be posted on "
        "its issue date, 1 Sep 2026. Edit the bill and change its issue date to an open "
        "period, then approve it."
    )
    assert await _ap(owner_client) == 0

    moved = await owner_client.patch(
        f"/api/v1/bills/{draft['id']}", json={"issue_date": "2026-10-01"}
    )
    assert moved.status_code == 200 and moved.json()["issue_date"] == "2026-10-01"
    approved = await owner_client.post(f"/api/v1/bills/{draft['id']}/approve")
    assert approved.status_code == 200, approved.text
    assert await _ap(owner_client) == Decimal("-1000.00")
    journals = (await owner_client.get("/api/v1/journals", params={"limit": 100})).json()
    entry = next(item for item in journals["items"] if item["document_id"] == draft["id"])
    assert entry["entry_date"] == "2026-10-01"
