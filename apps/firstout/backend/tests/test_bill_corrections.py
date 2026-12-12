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


async def _inventory(client: AsyncClient) -> Decimal:
    accounts = (await client.get("/api/v1/accounts")).json()
    return Decimal(next(a["balance_zar"] for a in accounts if a["code"] == "1300"))


async def _open_bill_ids(client: AsyncClient) -> set[str]:
    resp = await client.get("/api/v1/payments/open-documents", params={"direction": "out"})
    return {item["document_id"] for item in resp.json()}


async def _pay(client: AsyncClient, bill_id: str, amount: str = "1000.00"):
    return await client.post(
        "/api/v1/payments",
        json={
            "direction": "out",
            "bill_id": bill_id,
            "amount": amount,
            "currency": "ZAR",
            "paid_on": "2026-09-05",
        },
    )


async def test_an_owing_bill_cannot_be_archived_and_void_clears_payables(
    owner_client: AsyncClient,
) -> None:
    supplier = await _supplier(owner_client, "Void Supplier")
    bill = (await _bill(owner_client, supplier, "ARC-1")).json()
    assert await _ap(owner_client) == Decimal("-1000.00")

    refused = await owner_client.post(f"/api/v1/bills/{bill['id']}/archive")
    assert refused.status_code == 400
    assert refused.json()["detail"] == "This bill still owes R 1 000.00. Void it or pay it first."
    preflight = await owner_client.post(
        "/api/v1/record-workspaces/bills/preflight",
        json={"ids": [bill["id"]], "action": "archive"},
    )
    assert preflight.json()["blocked_count"] == 1
    summary = (await owner_client.get("/api/v1/bills/summary")).json()
    assert Decimal(summary["owing_zar"]) == -(await _ap(owner_client))

    voided = await owner_client.post(f"/api/v1/bills/{bill['id']}/void")
    assert voided.status_code == 200, voided.text
    body = voided.json()
    assert body["status"] == "void" and body["is_archived"] and body["voided_at"]
    assert body["balance_zar"] == "0" and body["balance_foreign"] == "0"
    archived = await owner_client.post(
        "/api/v1/record-workspaces/bills/query", json={"lifecycle": "archived"}
    )
    row = next(item for item in archived.json()["items"] if item["id"] == bill["id"])
    assert Decimal(row["balance_zar"]) == 0 and row["status"] == "void"
    # Owing and Accounts payable agree again, and the stock value is back.
    summary = (await owner_client.get("/api/v1/bills/summary")).json()
    assert Decimal(summary["owing_zar"]) == 0 == await _ap(owner_client)
    assert await _inventory(owner_client) == 0
    assert bill["id"] not in await _open_bill_ids(owner_client)
    assert (await _pay(owner_client, bill["id"])).status_code == 400
    assert (await owner_client.post(f"/api/v1/bills/{bill['id']}/restore")).status_code == 400
    assert (await owner_client.post(f"/api/v1/bills/{bill['id']}/void")).status_code == 400
    events = await owner_client.get(
        "/api/v1/books-events", params={"document_type": "bill", "document_id": bill["id"]}
    )
    assert [event["action"] for event in events.json()][-1] == "voided"
    journals = (await owner_client.get("/api/v1/journals", params={"limit": 100})).json()
    own = [item for item in journals["items"] if item["document_id"] == bill["id"]]
    assert sorted(item["status"] for item in own) == ["posted", "voided"]
    assert all(item["entry_date"] == "2026-09-01" for item in own)


async def test_a_paid_bill_is_archived_but_a_bill_with_payments_is_not_voided(
    owner_client: AsyncClient,
) -> None:
    supplier = await _supplier(owner_client, "Paid Void Supplier")
    bill = (await _bill(owner_client, supplier, "PAID-1")).json()
    payment = await _pay(owner_client, bill["id"], "400.00")
    assert payment.status_code == 201, payment.text

    refused = await owner_client.post(f"/api/v1/bills/{bill['id']}/void")
    assert refused.status_code == 400 and "Void its payments first" in refused.json()["detail"]
    void_payment = await owner_client.post(
        f"/api/v1/payments/{payment.json()['id']}/void", json={"reason": "Wrong bill"}
    )
    assert void_payment.status_code == 200, void_payment.text
    assert (await owner_client.post(f"/api/v1/bills/{bill['id']}/void")).status_code == 200
    assert await _ap(owner_client) == 0

    paid = (await _bill(owner_client, supplier, "PAID-2")).json()
    assert (await _pay(owner_client, paid["id"])).status_code == 201
    assert (await owner_client.post(f"/api/v1/bills/{paid['id']}/archive")).status_code == 200


async def test_void_never_posts_into_a_locked_period_and_drafts_are_discarded(
    owner_client: AsyncClient,
) -> None:
    supplier = await _supplier(owner_client, "Locked Void Supplier")
    bill = (await _bill(owner_client, supplier, "LOCK-V")).json()
    draft = (await _bill(owner_client, supplier, "LOCK-D", approval_status="draft")).json()
    period = await owner_client.post(
        "/api/v1/books-periods", json={"period_from": "2026-09-01", "period_to": "2026-09-30"}
    )
    await owner_client.post(f"/api/v1/books-periods/{period.json()['id']}/lock")

    locked = await owner_client.post(f"/api/v1/bills/{bill['id']}/void")
    assert locked.status_code == 409
    assert (await owner_client.get(f"/api/v1/bills/{bill['id']}")).json()["status"] != "void"
    assert await _ap(owner_client) == Decimal("-1000.00")
    not_approved = await owner_client.post(f"/api/v1/bills/{draft['id']}/void")
    assert not_approved.status_code == 400 and "Discard the draft" in not_approved.json()["detail"]
