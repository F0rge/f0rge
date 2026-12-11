"""V2-S5 stock returns / RMA tests."""

from __future__ import annotations

import uuid
from decimal import Decimal

import pytest
from httpx import AsyncClient
from sqlalchemy.ext.asyncio import AsyncSession

from app.models.tax_invoice import InvoiceLine
from tests.catalogue_lists import ensure_categories
from tests.conftest import authenticate_as, create_test_staff
from tests.test_picks import _kit, _on_hand_or_zero, _put_bom
from tests.test_purchase_orders import (
    _location_id_by_name,
    _relogin_owner,
)
from tests.test_sku_bom import _sku
from tests.test_stock_adjustments import _account_balances
from tests.test_till import (
    _inventory_on_hand,
    _set_retail_price,
)
from tests.test_transfers import _receive_qty_at_location, complete_location_transfer


async def _login_till(client: AsyncClient, owner_client: AsyncClient) -> AsyncClient:
    await _relogin_owner(owner_client)
    await create_test_staff(
        owner_client,
        **{
            "email": "till-po@example.com",
            "password": "till-password",
            "role": "till",
        },
    )

    client.cookies.clear()
    client.headers.pop("Authorization", None)
    login_resp = await authenticate_as(client, "till-po@example.com")
    assert login_resp.status_code == 200
    return client


async def _create_till_user(async_client: AsyncClient, owner_client: AsyncClient) -> AsyncClient:
    await _relogin_owner(owner_client)
    await create_test_staff(
        owner_client,
        **{
            "email": "till-s5-rtn@example.com",
            "password": "till-password",
            "role": "till",
        },
    )

    async_client.cookies.clear()
    async_client.headers.pop("Authorization", None)
    login_resp = await authenticate_as(async_client, "till-s5-rtn@example.com")
    assert login_resp.status_code == 200
    return async_client


async def _create_buyer_user(async_client: AsyncClient, owner_client: AsyncClient) -> AsyncClient:
    await _relogin_owner(owner_client)
    await create_test_staff(
        owner_client,
        **{
            "email": "buyer-s5-rtn@example.com",
            "password": "buyer-password",
            "role": "buyer",
        },
    )

    async_client.cookies.clear()
    async_client.headers.pop("Authorization", None)
    login_resp = await authenticate_as(async_client, "buyer-s5-rtn@example.com")
    assert login_resp.status_code == 200
    return async_client


async def _till_sale(
    async_client: AsyncClient,
    owner_client: AsyncClient,
    our_ref: str,
) -> tuple[str, str, str, dict]:
    data = await _receive_qty_at_location(
        async_client,
        owner_client,
        qty=2,
        location_name="Kramerville",
        our_ref=our_ref,
    )
    sku_id = data["sku"]["id"]
    await _set_retail_price(owner_client, sku_id, "1000.00")
    bedford_id = await _transfer_to_bedfordview(async_client, owner_client, sku_id, 2)

    till = await _login_till(async_client, owner_client)
    sale = await till.post(
        "/api/v1/till/sales",
        json={
            "location_id": bedford_id,
            "lines": [{"sku_id": sku_id, "qty": 1}],
            "tender": "cash",
        },
    )
    assert sale.status_code == 201
    body = sale.json()
    await _relogin_owner(owner_client)
    return sku_id, bedford_id, body["invoice_id"], body


def _return_payload(
    invoice_id: str,
    location_id: str,
    invoice_line_id: str,
    disposition: str,
) -> dict:
    return {
        "invoice_id": invoice_id,
        "location_id": location_id,
        "reason": "damaged",
        "disposition": disposition,
        "lines": [{"invoice_line_id": invoice_line_id, "qty": 1}],
    }


async def _login_warehouse(client: AsyncClient) -> AsyncClient:
    client.cookies.clear()
    client.headers.pop("Authorization", None)
    login_resp = await authenticate_as(client, "warehouse-po@example.com")
    assert login_resp.status_code == 200
    return client


async def _transfer_to_bedfordview(
    async_client: AsyncClient,
    owner_client: AsyncClient,
    sku_id: str,
    qty: int,
) -> str:
    kramerville_id = await _location_id_by_name(owner_client, "Kramerville")
    bedford_id = await _location_id_by_name(owner_client, "Bedfordview")
    warehouse = await _login_warehouse(async_client)
    await _relogin_owner(owner_client)
    transfer = await complete_location_transfer(
        warehouse,
        kramerville_id,
        bedford_id,
        sku_id,
        qty,
    )
    assert transfer["status"] == "received"
    return bedford_id


async def test_till_restock_return_restores_on_hand_and_creates_cn(
    async_client: AsyncClient,
    owner_client: AsyncClient,
) -> None:
    sku_id, bedford_id, invoice_id, sale = await _till_sale(
        async_client,
        owner_client,
        "RTN-RESTOCK",
    )
    invoice_line_id = sale["lines"][0]["id"]

    before = await _inventory_on_hand(owner_client, sku_id, bedford_id)
    assert before == 1

    created = await owner_client.post(
        "/api/v1/returns",
        json=_return_payload(invoice_id, bedford_id, invoice_line_id, "restock"),
    )
    assert created.status_code == 201
    return_id = created.json()["id"]
    assert created.json()["status"] == "draft"

    completed = await owner_client.post(f"/api/v1/returns/{return_id}/complete")
    assert completed.status_code == 200
    body = completed.json()
    assert body["status"] == "completed"
    assert body["credit_note_id"] is not None

    after = await _inventory_on_hand(owner_client, sku_id, bedford_id)
    assert after == 2

    credit_notes = await owner_client.get("/api/v1/credit-notes")
    assert credit_notes.status_code == 200
    assert any(cn["id"] == body["credit_note_id"] for cn in credit_notes.json()["items"])


@pytest.mark.parametrize("linked_pick", [False, True])
async def test_legacy_kit_restock_fails_before_draft_and_can_be_written_off(
    owner_client: AsyncClient,
    async_db: AsyncSession,
    linked_pick: bool,
) -> None:
    location_id = await _location_id_by_name(owner_client, "Bedfordview")
    stock_location_id = (
        await _location_id_by_name(owner_client, "Kramerville") if linked_pick else location_id
    )
    kit = await _kit(
        owner_client,
        "RTN-LEGACY-KIT",
        table_location_id=stock_location_id,
        chair_location_id=stock_location_id,
    )
    parent_id = kit["parent"]["id"]
    sale_payload = {
        "location_id": location_id,
        "lines": [{"sku_id": parent_id, "qty": 1}],
        "tender": "cash",
    }
    if linked_pick:
        pick = await owner_client.post("/api/v1/picks", json={"sku_id": parent_id, "qty": 1})
        assert pick.status_code == 201, pick.text
        pick_id = pick.json()["id"]
        confirmed = await owner_client.post(f"/api/v1/picks/{pick_id}/confirm", json={})
        assert confirmed.status_code == 200, confirmed.text
        sale_payload["pick_id"] = pick_id
    sale = await owner_client.post(
        "/api/v1/till/sales",
        json=sale_payload,
    )
    assert sale.status_code == 201, sale.text
    invoice = sale.json()
    # A sale written before snapshot capture had the same invoice line with a NULL history.
    line = await async_db.get(InvoiceLine, uuid.UUID(invoice["lines"][0]["id"]))
    assert line is not None
    line.kit_fulfillment = None
    await async_db.flush()
    if linked_pick:
        # A linked kit pick still identifies the historical kit after its recipe is removed.
        await _put_bom(owner_client, parent_id, [])
    payload = _return_payload(
        invoice["invoice_id"], location_id, invoice["lines"][0]["id"], "restock"
    )

    refused = await owner_client.post("/api/v1/returns", json=payload)
    assert refused.status_code == 400, refused.text
    assert refused.json()["detail"] == (
        "This kit's original stock movements are unavailable. Select Write off to credit it."
    )

    created = await owner_client.post(
        "/api/v1/returns", json={**payload, "disposition": "write_off"}
    )
    assert created.status_code == 201, created.text
    completed = await owner_client.post(f"/api/v1/returns/{created.json()['id']}/complete")
    assert completed.status_code == 200, completed.text
    assert completed.json()["credit_note_id"]
    for item in kit.values():
        assert await _on_hand_or_zero(owner_client, item["id"], location_id) == 0
        assert await _on_hand_or_zero(owner_client, item["id"], stock_location_id) == 0


@pytest.mark.parametrize(("returned_kits", "chairs_sold"), [(1, 8), (2, 8), (2, 1)])
async def test_kit_restock_uses_sold_components_cost_and_cogs_after_catalogue_edit(
    owner_client: AsyncClient,
    async_db: AsyncSession,
    returned_kits: int,
    chairs_sold: int,
) -> None:
    showroom_id = await _location_id_by_name(owner_client, "Bedfordview")
    return_location_id = await _location_id_by_name(owner_client, "Kramerville")
    kit = await _kit(
        owner_client,
        "RTN-SNAPSHOT",
        table_location_id=showroom_id,
        table_qty=2,
        chair_location_id=showroom_id,
        chair_qty=chairs_sold,
    )
    parent_id = kit["parent"]["id"]
    if chairs_sold == 1:
        recipe = await owner_client.put(
            f"/api/v1/skus/{parent_id}/bom",
            json={
                "lines": [
                    {"component_sku_id": kit["table"]["id"], "qty": 1},
                    {"component_sku_id": kit["chairs"]["id"], "qty": "0.5"},
                ]
            },
        )
        assert recipe.status_code == 200, recipe.text
    sale = await owner_client.post(
        "/api/v1/till/sales",
        json={
            "location_id": showroom_id,
            "lines": [{"sku_id": parent_id, "qty": 2}],
            "tender": "cash",
        },
    )
    assert sale.status_code == 201, sale.text
    invoice = sale.json()
    before = await _account_balances(owner_client)
    assert Decimal(before["5000"]) == Decimal(1600 + 100 * chairs_sold)

    # Neither the parent recipe nor its posting category should decide what is returned.
    await _put_bom(owner_client, parent_id, [(kit["chairs"]["id"], 2)])
    await ensure_categories(async_db, "Seating")
    edited = await owner_client.patch(f"/api/v1/skus/{parent_id}", json={"category": "Seating"})
    assert edited.status_code == 200, edited.text
    payload = _return_payload(
        invoice["invoice_id"], return_location_id, invoice["lines"][0]["id"], "restock"
    )
    if chairs_sold == 1:
        refused = await owner_client.post("/api/v1/returns", json=payload)
        assert refused.status_code == 400, refused.text
        assert "would return part of a component" in refused.json()["detail"]
    payload["lines"][0]["qty"] = returned_kits

    created = await owner_client.post("/api/v1/returns", json=payload)
    assert created.status_code == 201, created.text
    second_draft = await owner_client.post("/api/v1/returns", json=payload)
    assert second_draft.status_code == 409, second_draft.text
    complete_path = f"/api/v1/returns/{created.json()['id']}/complete"
    completed = await owner_client.post(complete_path)
    assert completed.status_code == 200, completed.text
    repeated = await owner_client.post(complete_path)
    assert repeated.status_code == 409, repeated.text

    cn_id = completed.json()["credit_note_id"]
    credit = await owner_client.get(f"/api/v1/credit-notes/{cn_id}")
    assert credit.status_code == 200, credit.text
    assert Decimal(credit.json()["total_inc_vat"]) == Decimal("5750.00") * returned_kits

    inventory = await owner_client.get("/api/v1/inventory")
    assert inventory.status_code == 200, inventory.text
    at_destination = {
        row["sku_id"]: (Decimal(loc["on_hand"]), Decimal(loc["unit_cost_zar"]))
        for row in inventory.json()
        for loc in row["locations"]
        if loc["location_id"] == return_location_id
    }
    assert at_destination[kit["table"]["id"]] == (returned_kits, Decimal("800.00"))
    returned_chairs = chairs_sold * returned_kits // 2
    assert at_destination[kit["chairs"]["id"]] == (returned_chairs, Decimal("100.00"))
    assert parent_id not in at_destination
    after = await _account_balances(owner_client)
    reversal = Decimal(800 * returned_kits + 100 * returned_chairs)
    assert Decimal(after["1300"]) - Decimal(before["1300"]) == reversal
    assert Decimal(before["5000"]) - Decimal(after["5000"]) == reversal
    assert after["5010"] == before["5010"]


async def test_partial_kit_return_prorates_posted_cents(owner_client: AsyncClient) -> None:
    location_id = await _location_id_by_name(owner_client, "Bedfordview")
    component = await _sku(
        owner_client,
        "RTN-PENNIES-PART",
        opening_location_id=location_id,
        opening_qty=3,
        opening_cost="0.0017",
    )
    kit = await _sku(owner_client, "RTN-PENNIES-KIT", retail_ex_vat="20.00")
    await _put_bom(owner_client, kit["id"], [(component["id"], 1)])
    sale = await owner_client.post(
        "/api/v1/till/sales",
        json={
            "location_id": location_id,
            "lines": [{"sku_id": kit["id"], "qty": 3}],
            "tender": "cash",
        },
    )
    assert sale.status_code == 201, sale.text
    before = await _account_balances(owner_client)
    assert before["5000"] == "0.01"
    invoice = sale.json()
    payload = _return_payload(
        invoice["invoice_id"], location_id, invoice["lines"][0]["id"], "restock"
    )
    payload["lines"][0]["qty"] = 2

    created = await owner_client.post("/api/v1/returns", json=payload)
    assert created.status_code == 201, created.text
    completed = await owner_client.post(f"/api/v1/returns/{created.json()['id']}/complete")
    assert completed.status_code == 200, completed.text

    assert await _on_hand_or_zero(owner_client, component["id"], location_id) == 2
    after = await _account_balances(owner_client)
    # Two thirds of the posted cent rounds to one cent. Recomputing from raw cost gives zero.
    assert after["5000"] == "0.00"
    assert Decimal(after["1300"]) - Decimal(before["1300"]) == Decimal("0.01")


async def test_till_write_off_keeps_stock_decremented_but_creates_cn(
    async_client: AsyncClient,
    owner_client: AsyncClient,
) -> None:
    sku_id, bedford_id, invoice_id, sale = await _till_sale(
        async_client,
        owner_client,
        "RTN-WRITEOFF",
    )
    invoice_line_id = sale["lines"][0]["id"]

    before = await _inventory_on_hand(owner_client, sku_id, bedford_id)
    assert before == 1

    created = await owner_client.post(
        "/api/v1/returns",
        json=_return_payload(invoice_id, bedford_id, invoice_line_id, "write_off"),
    )
    assert created.status_code == 201
    return_id = created.json()["id"]

    completed = await owner_client.post(f"/api/v1/returns/{return_id}/complete")
    assert completed.status_code == 200
    assert completed.json()["credit_note_id"] is not None

    after = await _inventory_on_hand(owner_client, sku_id, bedford_id)
    assert after == 1


async def test_second_return_for_same_invoice_conflicts(
    async_client: AsyncClient,
    owner_client: AsyncClient,
) -> None:
    _, bedford_id, invoice_id, sale = await _till_sale(
        async_client,
        owner_client,
        "RTN-DUP",
    )
    invoice_line_id = sale["lines"][0]["id"]
    payload = _return_payload(invoice_id, bedford_id, invoice_line_id, "write_off")

    first = await owner_client.post("/api/v1/returns", json=payload)
    assert first.status_code == 201

    second = await owner_client.post("/api/v1/returns", json=payload)
    assert second.status_code == 409
    assert second.json()["detail"] == "This invoice already has a return"


async def test_return_after_full_credit_note_conflicts(
    async_client: AsyncClient,
    owner_client: AsyncClient,
) -> None:
    _, bedford_id, invoice_id, sale = await _till_sale(
        async_client,
        owner_client,
        "RTN-CN",
    )
    invoice_line_id = sale["lines"][0]["id"]

    cn = await owner_client.post(
        "/api/v1/credit-notes",
        json={"invoice_id": invoice_id},
    )
    assert cn.status_code == 201

    created = await owner_client.post(
        "/api/v1/returns",
        json=_return_payload(invoice_id, bedford_id, invoice_line_id, "write_off"),
    )
    assert created.status_code == 409
    assert created.json()["detail"] == "This invoice has already been credited"


async def test_books_invoice_restock_rejected_write_off_allowed(
    owner_client: AsyncClient,
) -> None:
    customer_resp = await owner_client.post(
        "/api/v1/customers",
        json={"name": "Books Return Customer"},
    )
    assert customer_resp.status_code == 201
    invoice_resp = await owner_client.post(
        "/api/v1/invoices",
        json={
            "customer_id": customer_resp.json()["id"],
            "issue_date": "2026-09-01",
            "lines": [{"description": "Consulting", "qty": 1, "unit_ex_vat": "500.00"}],
        },
    )
    assert invoice_resp.status_code == 201
    invoice = invoice_resp.json()
    invoice_line_id = invoice["lines"][0]["id"]
    bedford_id = await _location_id_by_name(owner_client, "Bedfordview")

    restock = await owner_client.post(
        "/api/v1/returns",
        json=_return_payload(invoice["id"], bedford_id, invoice_line_id, "restock"),
    )
    assert restock.status_code == 400
    assert restock.json()["detail"] == "Restock is only available for till sales"

    created = await owner_client.post(
        "/api/v1/returns",
        json=_return_payload(invoice["id"], bedford_id, invoice_line_id, "write_off"),
    )
    assert created.status_code == 201
    return_id = created.json()["id"]

    completed = await owner_client.post(f"/api/v1/returns/{return_id}/complete")
    assert completed.status_code == 200
    assert completed.json()["credit_note_id"] is not None


async def test_buyer_cannot_create_return_till_can(
    async_client: AsyncClient,
    owner_client: AsyncClient,
) -> None:
    _, bedford_id, invoice_id, sale = await _till_sale(
        async_client,
        owner_client,
        "RTN-ROLE",
    )
    invoice_line_id = sale["lines"][0]["id"]
    payload = _return_payload(invoice_id, bedford_id, invoice_line_id, "write_off")

    buyer = await _create_buyer_user(async_client, owner_client)
    forbidden = await buyer.post("/api/v1/returns", json=payload)
    assert forbidden.status_code == 403

    till = await _create_till_user(async_client, owner_client)
    allowed = await till.post("/api/v1/returns", json=payload)
    assert allowed.status_code == 201


async def test_restock_complete_blocked_during_stocktake(
    async_client: AsyncClient,
    owner_client: AsyncClient,
) -> None:
    sku_id, bedford_id, invoice_id, sale = await _till_sale(
        async_client,
        owner_client,
        "RTN-LOCK",
    )
    invoice_line_id = sale["lines"][0]["id"]

    started = await owner_client.post("/api/v1/stocktakes", json={"location_id": bedford_id})
    assert started.status_code == 201

    created = await owner_client.post(
        "/api/v1/returns",
        json=_return_payload(invoice_id, bedford_id, invoice_line_id, "restock"),
    )
    assert created.status_code == 201
    return_id = created.json()["id"]

    completed = await owner_client.post(f"/api/v1/returns/{return_id}/complete")
    assert completed.status_code == 409
    assert completed.json()["detail"] == "Location is locked for stocktake"


async def test_cancel_draft_allows_new_return(
    async_client: AsyncClient,
    owner_client: AsyncClient,
) -> None:
    _, bedford_id, invoice_id, sale = await _till_sale(
        async_client,
        owner_client,
        "RTN-CANCEL",
    )
    invoice_line_id = sale["lines"][0]["id"]
    payload = _return_payload(invoice_id, bedford_id, invoice_line_id, "write_off")

    created = await owner_client.post("/api/v1/returns", json=payload)
    assert created.status_code == 201
    return_id = created.json()["id"]

    cancelled = await owner_client.post(f"/api/v1/returns/{return_id}/cancel")
    assert cancelled.status_code == 200
    assert cancelled.json()["status"] == "cancelled"
    assert cancelled.json()["credit_note_id"] is None

    again = await owner_client.post("/api/v1/returns", json=payload)
    assert again.status_code == 201
