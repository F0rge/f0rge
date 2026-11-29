"""A credit note reduces what is left to collect on its invoice, for every reader."""

from __future__ import annotations

from decimal import Decimal

from httpx import AsyncClient

from types import SimpleNamespace
from uuid import UUID

from sqlalchemy import select
from sqlalchemy.ext.asyncio import AsyncSession

from app.models.tax_invoice import TaxInvoice
from app.services.mcp_action_types import FindRecords
from app.services.mcp_domains import READ_ACTIONS
from tests.test_picks import _kit
from tests.test_purchase_orders import _location_id_by_name
from tests.test_sales_orders import _open_held_order

AGED_AR = "/api/v1/reports/aged-ar"


async def _customer(owner_client: AsyncClient, name: str, **fields) -> str:
    resp = await owner_client.post("/api/v1/customers", json={"name": name})
    assert resp.status_code == 201, resp.text
    if fields:
        patched = await owner_client.patch(f"/api/v1/customers/{resp.json()['id']}", json=fields)
        assert patched.status_code == 200, patched.text
    return resp.json()["id"]


async def _invoice(
    owner_client: AsyncClient, customer_id: str, unit_ex_vat: str = "100.00", qty: int = 1
) -> dict:
    resp = await owner_client.post(
        "/api/v1/invoices",
        json={
            "customer_id": customer_id,
            "issue_date": "2026-09-01",
            "lines": [{"description": "Table", "qty": qty, "unit_ex_vat": unit_ex_vat}],
        },
    )
    assert resp.status_code == 201, resp.text
    return resp.json()


async def _pay(owner_client: AsyncClient, invoice_id: str, amount: str):
    return await owner_client.post(
        "/api/v1/payments",
        json={
            "direction": "in",
            "invoice_id": invoice_id,
            "amount": amount,
            "currency": "ZAR",
            "paid_on": "2026-09-02",
        },
    )


async def _credit(owner_client: AsyncClient, invoice_id: str) -> dict:
    resp = await owner_client.post("/api/v1/credit-notes", json={"invoice_id": invoice_id})
    assert resp.status_code == 201, resp.text
    return resp.json()


async def _partial_return(owner_client: AsyncClient, invoice: dict, qty: int) -> None:
    location_id = await _location_id_by_name(owner_client, "Bedfordview")
    created = await owner_client.post(
        "/api/v1/returns",
        json={
            "invoice_id": invoice["id"],
            "location_id": location_id,
            "reason": "damaged",
            "disposition": "write_off",
            "lines": [{"invoice_line_id": invoice["lines"][0]["id"], "qty": qty}],
        },
    )
    assert created.status_code == 201, created.text
    completed = await owner_client.post(f"/api/v1/returns/{created.json()['id']}/complete")
    assert completed.status_code == 200, completed.text


async def _detail(owner_client: AsyncClient, invoice_id: str) -> dict:
    resp = await owner_client.get(f"/api/v1/invoices/{invoice_id}")
    assert resp.status_code == 200
    return resp.json()


async def _aged_lines(owner_client: AsyncClient) -> tuple[Decimal, dict[str, str]]:
    resp = await owner_client.get(AGED_AR, params={"as_of": "2026-09-10"})
    assert resp.status_code == 200
    body = resp.json()
    return Decimal(body["total_zar"]), {
        line["document_number"]: line["balance_zar"] for line in body["lines"]
    }


async def _account_1200(owner_client: AsyncClient) -> Decimal:
    resp = await owner_client.get("/api/v1/accounts")
    assert resp.status_code == 200
    return Decimal(next(a for a in resp.json() if a["code"] == "1200")["balance_zar"])


async def test_full_credit_on_unpaid_invoice_leaves_nothing_owing(
    owner_client: AsyncClient,
) -> None:
    customer_id = await _customer(owner_client, "Fully Credited Co", credit_limit="200.00")
    invoice = await _invoice(owner_client, customer_id)
    assert invoice["balance"] == "115.00"
    credit_note = await _credit(owner_client, invoice["id"])

    detail = await _detail(owner_client, invoice["id"])
    assert detail["amount_credited"] == "115.00"
    assert detail["balance"] == "0.00"
    assert detail["payment_status"] == "credited"
    assert detail["status"] == "credited"

    listed = await owner_client.get("/api/v1/invoices")
    item = next(i for i in listed.json()["items"] if i["id"] == invoice["id"])
    assert (item["amount_credited"], item["balance"], item["status"]) == (
        "115.00",
        "0.00",
        "credited",
    )

    summary = (await owner_client.get("/api/v1/invoices/summary")).json()
    assert summary["outstanding_count"] == 0
    assert summary["on_statement_count"] == 0

    refused = await _pay(owner_client, invoice["id"], "115.00")
    assert refused.status_code == 400
    assert refused.json()["detail"] == (
        f"{invoice['invoice_number']} has nothing left to pay: "
        f"it was credited by {credit_note['credit_note_number']}."
    )

    total, lines = await _aged_lines(owner_client)
    assert invoice["invoice_number"] not in lines
    assert total == Decimal("0")

    customer = (await owner_client.get(f"/api/v1/customers/{customer_id}")).json()
    assert customer["open_invoices_count"] == 0
    assert Decimal(customer["open_invoices_zar"]) == 0

    # R115 credited no longer counts against the R200 limit, so a second R115 invoice fits.
    second = await owner_client.post(
        "/api/v1/invoices",
        json={
            "customer_id": customer_id,
            "issue_date": "2026-09-01",
            "lines": [{"description": "Chair", "qty": 1, "unit_ex_vat": "100.00"}],
        },
    )
    assert second.status_code == 201, second.text


async def test_partial_credit_by_return_leaves_the_remainder_to_pay(
    owner_client: AsyncClient,
) -> None:
    customer_id = await _customer(owner_client, "Partial Return Co")
    invoice = await _invoice(owner_client, customer_id, qty=3)
    assert invoice["balance"] == "345.00"
    await _partial_return(owner_client, invoice, qty=1)

    detail = await _detail(owner_client, invoice["id"])
    assert detail["amount_credited"] == "115.00"
    assert detail["balance"] == "230.00"
    assert detail["payment_status"] == "unpaid"

    total, lines = await _aged_lines(owner_client)
    assert lines[invoice["invoice_number"]] == "230.00"
    customer = (await owner_client.get(f"/api/v1/customers/{customer_id}")).json()
    assert Decimal(customer["open_invoices_zar"]) == Decimal("230.00")

    over = await _pay(owner_client, invoice["id"], "230.01")
    assert over.status_code == 400
    assert over.json()["detail"] == (
        f"Payment is more than the R 230.00 still owing on {invoice['invoice_number']}."
    )
    exact = await _pay(owner_client, invoice["id"], "230.00")
    assert exact.status_code == 201, exact.text

    settled = await _detail(owner_client, invoice["id"])
    assert (settled["balance"], settled["payment_status"], settled["status"]) == (
        "0.00",
        "paid",
        "paid",
    )
    assert total == Decimal("230.00")
    assert await _account_1200(owner_client) == Decimal("0.00")

    # Nothing left to collect and something was sold: it can be delivered.
    location_id = await _location_id_by_name(owner_client, "Bedfordview")
    delivery = await owner_client.post(
        "/api/v1/deliveries",
        json={"source_type": "invoice", "invoice_id": invoice["id"], "location_id": location_id},
    )
    assert delivery.status_code == 201, delivery.text
    # Only what was not returned goes out: 3 invoiced, 1 back on a completed return.
    assert [line["qty"] for line in delivery.json()["lines"]] == [2]

    # Payments, not the credit note, cleared it: no credit-note wording.
    again = await _pay(owner_client, invoice["id"], "1.00")
    assert again.status_code == 400
    assert again.json()["detail"] == "Invoice is already fully paid"


async def test_pick_needs_only_the_kits_not_returned(owner_client: AsyncClient) -> None:
    kit = await _kit(owner_client, "CRD-PICK")
    customer_id = await _customer(owner_client, "Kit Return Co")
    created = await owner_client.post(
        "/api/v1/invoices",
        json={
            "customer_id": customer_id,
            "issue_date": "2026-09-01",
            "lines": [{"description": "Dining set", "qty": 3, "sku_id": kit["parent"]["id"]}],
        },
    )
    assert created.status_code == 201, created.text
    invoice = created.json()
    await _partial_return(owner_client, invoice, qty=1)
    remainder = (await _detail(owner_client, invoice["id"]))["balance"]
    assert (await _pay(owner_client, invoice["id"], remainder)).status_code == 201

    pick = await owner_client.post("/api/v1/picks", json={"invoice_id": invoice["id"]})
    assert pick.status_code == 201, pick.text
    assert pick.json()["kit_qty"] == 2
    needs = {line["sku_id"]: line["qty_needed"] for line in pick.json()["lines"]}
    assert needs == {kit["table"]["id"]: 2, kit["chairs"]["id"]: 8}


async def test_credit_on_one_invoice_is_not_netted_against_another(
    owner_client: AsyncClient,
) -> None:
    customer_id = await _customer(owner_client, "Credit And Owing Co", credit_limit="150.00")
    in_credit = await _invoice(owner_client, customer_id)
    assert (await _pay(owner_client, in_credit["id"], "115.00")).status_code == 201
    await _credit(owner_client, in_credit["id"])
    owing = await _invoice(owner_client, customer_id)

    total, lines = await _aged_lines(owner_client)
    assert lines == {in_credit["invoice_number"]: "-115.00", owing["invoice_number"]: "115.00"}
    assert total == Decimal("0.00") == await _account_1200(owner_client)

    customer = (await owner_client.get(f"/api/v1/customers/{customer_id}")).json()
    assert customer["open_invoices_count"] == 1
    assert Decimal(customer["open_invoices_zar"]) == Decimal("115.00")

    # 115 owing + 115 new > 150: the R115 credit on the other invoice does not offset it.
    blocked = await owner_client.post(
        "/api/v1/invoices",
        json={
            "customer_id": customer_id,
            "issue_date": "2026-09-01",
            "lines": [{"description": "Chair", "qty": 1, "unit_ex_vat": "100.00"}],
        },
    )
    assert blocked.status_code == 409
    assert blocked.json()["detail"]["code"] == "customer_credit_blocked"


async def test_mcp_invoice_lookup_matches_the_api(
    owner_client: AsyncClient, async_db: AsyncSession
) -> None:
    customer_id = await _customer(owner_client, "Mcp Credit Co")
    credited = await _invoice(owner_client, customer_id)
    await _credit(owner_client, credited["id"])
    partial = await _invoice(owner_client, customer_id, qty=3)
    await _partial_return(owner_client, partial, qty=1)
    plain = await _invoice(owner_client, customer_id)

    action = next(a for a in READ_ACTIONS if a.name == "invoices_find")
    team_id = await async_db.scalar(
        select(TaxInvoice.team_id).where(TaxInvoice.id == UUID(credited["id"]))
    )
    found = await action.handler(
        async_db, SimpleNamespace(team_id=team_id), FindRecords(query="INV-", limit=25)
    )
    by_number = {row["invoice_number"]: row for row in found["items"]}
    for invoice in (credited, partial, plain):
        api = await _detail(owner_client, invoice["id"])
        row = by_number[invoice["invoice_number"]]
        assert (row["payment_status"], Decimal(row["balance"])) == (
            api["payment_status"],
            Decimal(api["balance"]),
        )
    assert by_number[credited["invoice_number"]]["payment_status"] == "credited"


async def test_paid_then_credited_invoice_is_a_negative_aged_ar_line(
    owner_client: AsyncClient,
) -> None:
    customer_id = await _customer(owner_client, "In Credit Co")
    invoice = await _invoice(owner_client, customer_id)
    assert (await _pay(owner_client, invoice["id"], "115.00")).status_code == 201
    await _credit(owner_client, invoice["id"])

    detail = await _detail(owner_client, invoice["id"])
    assert detail["balance"] == "-115.00"
    assert detail["payment_status"] == "credited"

    total, lines = await _aged_lines(owner_client)
    assert lines[invoice["invoice_number"]] == "-115.00"
    assert total == Decimal("-115.00") == await _account_1200(owner_client)

    customer = (await owner_client.get(f"/api/v1/customers/{customer_id}")).json()
    assert customer["open_invoices_count"] == 0
    assert Decimal(customer["open_invoices_zar"]) == 0

    # The paid list filter matches status "paid", so a credited invoice is not in it.
    paid = await owner_client.get("/api/v1/invoices")
    statuses = {i["id"]: i["status"] for i in paid.json()["items"]}
    assert statuses[invoice["id"]] == "credited"


async def test_aged_ar_total_equals_receivables_account(owner_client: AsyncClient) -> None:
    customer_id = await _customer(owner_client, "Reconcile Co")
    full = await _invoice(owner_client, customer_id)
    partial = await _invoice(owner_client, customer_id, qty=3)
    paid = await _invoice(owner_client, customer_id, unit_ex_vat="200.00")
    open_part_paid = await _invoice(owner_client, customer_id, unit_ex_vat="300.00")

    await _credit(owner_client, full["id"])
    await _partial_return(owner_client, partial, qty=1)
    assert (await _pay(owner_client, paid["id"], "230.00")).status_code == 201
    await _credit(owner_client, paid["id"])
    assert (await _pay(owner_client, open_part_paid["id"], "45.00")).status_code == 201

    total, lines = await _aged_lines(owner_client)
    assert lines == {
        partial["invoice_number"]: "230.00",
        paid["invoice_number"]: "-230.00",
        open_part_paid["invoice_number"]: "300.00",
    }
    assert total == Decimal("300.00")
    assert total == await _account_1200(owner_client)


async def test_fully_credited_invoice_cannot_be_delivered_or_picked(
    owner_client: AsyncClient,
) -> None:
    customer_id = await _customer(owner_client, "Credited Delivery Co")
    invoice = await _invoice(owner_client, customer_id)
    await _credit(owner_client, invoice["id"])
    location_id = await _location_id_by_name(owner_client, "Bedfordview")
    message = f"{invoice['invoice_number']} was credited in full, so there is nothing to fulfil."

    delivery = await owner_client.post(
        "/api/v1/deliveries",
        json={"source_type": "invoice", "invoice_id": invoice["id"], "location_id": location_id},
    )
    assert delivery.status_code == 400
    assert delivery.json()["detail"] == message

    pick = await owner_client.post("/api/v1/picks", json={"invoice_id": invoice["id"]})
    assert pick.status_code == 400
    assert pick.json()["detail"] == message


async def test_bank_split_is_limited_to_the_balance_after_credit(
    owner_client: AsyncClient,
) -> None:
    customer_id = await _customer(owner_client, "Bank Split Credit Co")
    credited = await _invoice(owner_client, customer_id)
    credit_note = await _credit(owner_client, credited["id"])
    partial = await _invoice(owner_client, customer_id, qty=3)
    await _partial_return(owner_client, partial, qty=1)

    upload = await owner_client.post(
        "/api/v1/bank-imports",
        files={
            "file": (
                "bank.csv",
                b"Date,Description,Reference,Amount\n"
                b"2026-09-02,Receipt,REF,230.00\n2026-09-03,Receipt,REF2,345.00\n",
                "text/csv",
            )
        },
    )
    assert upload.status_code == 201, upload.text
    bank_import = upload.json()
    line = next(item for item in bank_import["lines"] if item["amount_zar"] == "230.00")
    big = next(item for item in bank_import["lines"] if item["amount_zar"] == "345.00")
    suggested = {s["document_number"]: s["outstanding_zar"] for s in line["document_suggestions"]}
    assert credited["invoice_number"] not in suggested
    assert suggested[partial["invoice_number"]] == "230.00"

    lines_url = f"/api/v1/bank-imports/{bank_import['id']}/lines"
    to_credited = await owner_client.post(
        f"{lines_url}/{line['id']}/split",
        json={
            "allocations": [
                {"invoice_id": credited["id"], "amount": "115.00"},
                {"invoice_id": partial["id"], "amount": "115.00"},
            ]
        },
    )
    assert to_credited.status_code == 400
    assert to_credited.json()["detail"] == (
        f"{credited['invoice_number']} has nothing left to pay: "
        f"it was credited by {credit_note['credit_note_number']}."
    )
    too_much = await owner_client.post(
        f"{lines_url}/{big['id']}/match-document", json={"invoice_id": partial["id"]}
    )
    assert too_much.status_code == 400
    assert too_much.json()["detail"] == (
        f"Payment is more than the R 230.00 still owing on {partial['invoice_number']}."
    )
    exact = await owner_client.post(
        f"{lines_url}/{line['id']}/match-document", json={"invoice_id": partial["id"]}
    )
    assert exact.status_code == 200, exact.text
    assert (await _detail(owner_client, partial["id"]))["balance"] == "0.00"


async def test_voiding_a_payment_on_a_part_credited_invoice_reopens_the_remainder(
    owner_client: AsyncClient,
) -> None:
    customer_id = await _customer(owner_client, "Void After Credit Co")
    invoice = await _invoice(owner_client, customer_id, qty=3)
    await _partial_return(owner_client, invoice, qty=1)
    payment = await _pay(owner_client, invoice["id"], "230.00")
    assert payment.status_code == 201
    voided = await owner_client.post(
        f"/api/v1/payments/{payment.json()['id']}/void", json={"reason": "bounced"}
    )
    assert voided.status_code == 200, voided.text
    detail = await _detail(owner_client, invoice["id"])
    assert (detail["balance"], detail["payment_status"]) == ("230.00", "unpaid")


async def test_quote_and_sales_order_carry_their_links(
    async_client: AsyncClient, owner_client: AsyncClient
) -> None:
    order = await _open_held_order(async_client, owner_client, "SO-LINKS", deposit=None)
    quote_id = order["quote_id"]
    assert order["invoice_number"] is None
    assert order["storefront_handoff_status"] is None

    quote = (await owner_client.get(f"/api/v1/quotes/{quote_id}")).json()
    assert (quote["sales_order_id"], quote["so_number"]) == (order["id"], order["so_number"])
    listed = await owner_client.get("/api/v1/quotes")
    item = next(q for q in listed.json()["items"] if q["id"] == quote_id)
    assert (item["sales_order_id"], item["so_number"]) == (order["id"], order["so_number"])

    invoiced = await owner_client.post(f"/api/v1/orders/{order['id']}/invoice")
    assert invoiced.status_code == 200, invoiced.text
    invoice = await _detail(owner_client, invoiced.json()["invoice_id"])
    assert invoiced.json()["invoice_number"] == invoice["invoice_number"]

    other = await owner_client.post(
        "/api/v1/quotes",
        json={
            "customer_id": order["customer_id"],
            "lines": [{"sku_id": order["_sku_id"], "qty": 1}],
        },
    )
    assert other.status_code == 201
    assert (other.json()["sales_order_id"], other.json()["so_number"]) == (None, None)
