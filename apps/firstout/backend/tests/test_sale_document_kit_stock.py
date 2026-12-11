"""A kit remains one invoice line while its component stock changes hands."""

from __future__ import annotations

from decimal import Decimal
from uuid import UUID

import pytest
from httpx import AsyncClient
from sqlalchemy import select
from sqlalchemy.ext.asyncio import AsyncSession

from app.models.tax_invoice import InvoiceLine
from tests.test_laybys import _layby_payload
from tests.test_ledger_accounts import _account_balance
from tests.test_picks import _kit, _on_hand_or_zero, _put_bom
from tests.test_purchase_orders import _location_id_by_name
from tests.test_quotes import _named_customer


async def _open_sale(
    client: AsyncClient, kind: str, parent: str, location: str, *, held: bool
) -> tuple[str, str, dict]:
    customer = await _named_customer(client, "Synthetic kit buyer")
    if kind == "layby":
        response = await client.post(
            "/api/v1/laybys",
            json=_layby_payload(customer, location, parent, hold_stock=held, deposit="5750.00"),
        )
        assert response.status_code == 201, response.text
        sale = response.json()
        assert sale["status"] == "ready"
        return f"/api/v1/laybys/{sale['id']}", "complete", sale

    quote = await client.post(
        "/api/v1/quotes",
        json={"customer_id": customer, "lines": [{"sku_id": parent, "qty": 1}]},
    )
    assert quote.status_code == 201, quote.text
    response = await client.post(
        f"/api/v1/quotes/{quote.json()['id']}/accept",
        json={
            "location_id": location,
            "hold_stock": held,
            "deposit": {"amount": "5750.00", "tender": "eft"},
        },
    )
    assert response.status_code == 200, response.text
    sale = response.json()
    return f"/api/v1/orders/{sale['id']}", "invoice", sale


async def _balances(client: AsyncClient, kit: dict, location: str) -> tuple[int, ...]:
    return tuple(
        [
            await _on_hand_or_zero(client, kit[key]["id"], location)
            for key in ("parent", "table", "chairs")
        ]
    )


@pytest.mark.parametrize("kind", ["layby", "order"])
@pytest.mark.parametrize("held", [False, True])
async def test_kit_sale_issues_component_stock_and_preserves_cost(
    owner_client: AsyncClient, async_db: AsyncSession, kind: str, held: bool
) -> None:
    showroom = "Bedfordview" if kind == "layby" else "Kramerville"
    location = await _location_id_by_name(owner_client, showroom)
    kit = await _kit(
        owner_client, "KIT-SALE", table_location_id=location, chair_location_id=location
    )
    parent = kit["parent"]["id"]
    deposits_before = Decimal(await _account_balance(owner_client, "2300"))
    inventory_before = Decimal(await _account_balance(owner_client, "1300"))

    url, action, sale = await _open_sale(owner_client, kind, parent, location, held=held)
    assert sale["hold_stock"] is held
    assert await _balances(owner_client, kit, location) == ((0, 0, 0) if held else (0, 1, 4))
    assert Decimal(await _account_balance(owner_client, "1300")) == inventory_before
    if held:
        # The saved hold describes what left the shelf even if the shop later changes the kit.
        await _put_bom(owner_client, parent, [(kit["chairs"]["id"], 2)])

    issued = await owner_client.post(f"{url}/{action}")
    assert issued.status_code == 200, issued.text
    assert issued.json()["status"] == ("completed" if kind == "layby" else "invoiced")
    invoice_id = issued.json()["invoice_id"]
    invoice = await owner_client.get(f"/api/v1/invoices/{invoice_id}")
    assert invoice.status_code == 200, invoice.text
    assert [line["sku_id"] for line in invoice.json()["lines"]] == [parent]
    assert Decimal(invoice.json()["amount_paid"]) == Decimal("5750.00")
    assert await _balances(owner_client, kit, location) == (0, 0, 0)
    assert Decimal(await _account_balance(owner_client, "2300")) == deposits_before
    assert inventory_before - Decimal(await _account_balance(owner_client, "1300")) == Decimal(1200)

    line = await async_db.scalar(
        select(InvoiceLine).where(InvoiceLine.invoice_id == UUID(invoice_id))
    )
    assert line is not None
    snapshot = line.kit_fulfillment
    assert snapshot["pick_id"] is None
    assert snapshot["cogs_account_code"] == "5000"
    assert {
        item["sku_id"]: (item["qty"], Decimal(item["unit_cost_zar"]), item["location_id"])
        for item in snapshot["components"]
    } == {
        kit["table"]["id"]: (1, Decimal(800), location),
        kit["chairs"]["id"]: (4, Decimal(100), location),
    }


@pytest.mark.parametrize("kind", ["layby", "order"])
async def test_cancelling_a_held_kit_restores_the_original_recipe(
    owner_client: AsyncClient, kind: str
) -> None:
    location = await _location_id_by_name(owner_client, "Bedfordview")
    kit = await _kit(
        owner_client, "KIT-CANCEL", table_location_id=location, chair_location_id=location
    )
    deposits_before = Decimal(await _account_balance(owner_client, "2300"))
    url, _, _ = await _open_sale(owner_client, kind, kit["parent"]["id"], location, held=True)
    assert await _balances(owner_client, kit, location) == (0, 0, 0)
    await _put_bom(owner_client, kit["parent"]["id"], [(kit["chairs"]["id"], 2)])

    cancelled = await owner_client.post(f"{url}/cancel")
    assert cancelled.status_code == 200, cancelled.text
    assert cancelled.json()["status"] == "cancelled"
    assert await _balances(owner_client, kit, location) == (0, 1, 4)
    assert Decimal(await _account_balance(owner_client, "2300")) == deposits_before


@pytest.mark.parametrize("kind", ["layby", "order"])
async def test_short_kit_issue_preserves_remaining_stock_and_deposit(
    owner_client: AsyncClient, kind: str
) -> None:
    location = await _location_id_by_name(owner_client, "Bedfordview")
    kit = await _kit(
        owner_client,
        "KIT-SHORT",
        table_location_id=location,
        chair_location_id=location,
        chair_qty=3,
    )
    url, action, sale = await _open_sale(
        owner_client, kind, kit["parent"]["id"], location, held=(kind == "order")
    )
    if kind == "order":
        assert sale["awaiting_stock"]
        assert not sale["hold_stock"]
    deposits_before_issue = await _account_balance(owner_client, "2300")
    result = await owner_client.post(f"{url}/{action}")
    assert result.status_code == 409, result.text
    assert "Insufficient on-hand quantity" in result.json()["detail"]
    assert await _balances(owner_client, kit, location) == (0, 1, 3)
    still_pending = await owner_client.get(url)
    assert still_pending.status_code == 200, still_pending.text
    assert still_pending.json()["status"] == sale["status"]
    assert still_pending.json()["invoice_id"] is None
    assert await _account_balance(owner_client, "2300") == deposits_before_issue


@pytest.mark.parametrize("held", [True, False])
async def test_sales_order_pick_stages_existing_kit_withdrawal(
    owner_client: AsyncClient, held: bool
) -> None:
    showroom = await _location_id_by_name(owner_client, "Bedfordview")
    warehouse = await _location_id_by_name(owner_client, "Kramerville")
    kit = await _kit(
        owner_client, "KIT-PICK-HOLD", table_location_id=showroom, chair_location_id=showroom
    )
    parent = kit["parent"]["id"]
    url, action, sale = await _open_sale(owner_client, "order", parent, showroom, held=held)
    if held:
        await _put_bom(owner_client, parent, [(kit["chairs"]["id"], 2)])

    pick = await owner_client.post(
        "/api/v1/picks", json={"sales_order_line_id": sale["lines"][0]["id"]}
    )
    assert pick.status_code == 201, pick.text
    data = pick.json()
    assert data["kit_sku_id"] == parent
    assert {row["sku_id"]: row["qty_allocated"] for row in data["lines"]} == {
        kit["table"]["id"]: 1,
        kit["chairs"]["id"]: 4,
    }
    if not held:
        issued = await owner_client.post(f"{url}/{action}")
        assert issued.status_code == 200, issued.text
        await _put_bom(owner_client, parent, [(kit["chairs"]["id"], 2)])
    confirmed = await owner_client.post(f"/api/v1/picks/{data['id']}/confirm", json={})
    assert confirmed.status_code == 200, confirmed.text

    completed = await owner_client.post(
        f"/api/v1/picks/{data['id']}/complete", json={"staging_location_id": warehouse}
    )
    assert completed.status_code == 200, completed.text
    assert completed.json()["status"] == "staged"
    assert completed.json()["staging_location_id"] == showroom
    assert await _balances(owner_client, kit, showroom) == (0, 0, 0)
    assert await _balances(owner_client, kit, warehouse) == (0, 0, 0)


async def _document_pick(client: AsyncClient, kind: str, sale: dict) -> dict:
    key = "layby_id" if kind == "layby" else "sales_order_line_id"
    pick = await client.post(
        "/api/v1/picks", json={key: sale["id"] if kind == "layby" else sale["lines"][0]["id"]}
    )
    assert pick.status_code == 201, pick.text
    confirmed = await client.post(
        f"/api/v1/picks/{pick.json()['id']}/confirm", json={"confirm_split": True}
    )
    assert confirmed.status_code == 200, confirmed.text
    return confirmed.json()


@pytest.mark.parametrize("kind", ["layby", "order"])
@pytest.mark.parametrize("split", [False, True])
async def test_unheld_kit_uses_its_pick(
    owner_client: AsyncClient, async_db: AsyncSession, kind: str, split: bool
) -> None:
    showroom = await _location_id_by_name(owner_client, "Bedfordview")
    warehouse = await _location_id_by_name(owner_client, "Kramerville")
    kit = await _kit(
        owner_client,
        "DOCUMENT-PICK",
        table_location_id=warehouse,
        chair_location_id=showroom if split else warehouse,
    )
    url, action, sale = await _open_sale(
        owner_client, kind, kit["parent"]["id"], showroom, held=False
    )
    pick = await _document_pick(owner_client, kind, sale)
    if split:
        before_staging = await owner_client.post(f"{url}/{action}")
        assert before_staging.status_code == 409, before_staging.text
        staged = await owner_client.post(
            f"/api/v1/picks/{pick['id']}/complete", json={"staging_location_id": warehouse}
        )
        assert staged.status_code == 200, staged.text
        assert staged.json()["status"] == "picking"
        while_in_transit = await owner_client.post(f"{url}/{action}")
        assert while_in_transit.status_code == 409, while_in_transit.text

        transfers = await owner_client.get("/api/v1/transfers")
        transfer = next(row for row in transfers.json() if row.get("pick_id") == pick["id"])
        received = await owner_client.post(
            f"/api/v1/transfers/{transfer['id']}/receive",
            json={
                "lines": [
                    {"line_id": line["id"], "qty_received": line["qty_dispatched"]}
                    for line in transfer["lines"]
                ]
            },
        )
        assert received.status_code == 200, received.text
        staged_pick = await owner_client.get(f"/api/v1/picks/{pick['id']}")
        assert staged_pick.json()["status"] == "staged"

    completed = await owner_client.post(f"{url}/{action}")
    assert completed.status_code == 200, completed.text
    result = completed.json()
    assert result["status"] == ("completed" if kind == "layby" else "invoiced")
    linked_pick = await owner_client.get(f"/api/v1/picks/{pick['id']}")
    assert linked_pick.json()["invoice_id"] == result["invoice_id"]
    assert await _balances(owner_client, kit, showroom) == (0, 0, 0)
    assert await _balances(owner_client, kit, warehouse) == (0, 0, 0)
    invoice_line = await async_db.scalar(
        select(InvoiceLine).where(InvoiceLine.invoice_id == UUID(result["invoice_id"]))
    )
    assert invoice_line.sku_id == UUID(kit["parent"]["id"])
    fulfillment = invoice_line.kit_fulfillment
    assert fulfillment["pick_id"] == pick["id"]
    assert {
        item["sku_id"]: (item["qty"], item["location_id"], Decimal(item["total_zar"]))
        for item in fulfillment["components"]
    } == {
        kit["table"]["id"]: (1, warehouse, Decimal(800)),
        kit["chairs"]["id"]: (4, warehouse, Decimal(400)),
    }


@pytest.mark.parametrize("kind", ["layby", "order"])
async def test_sold_document_pick_can_only_stage_at_its_withdrawal_location(
    owner_client: AsyncClient, kind: str
) -> None:
    showroom = await _location_id_by_name(owner_client, "Bedfordview")
    warehouse = await _location_id_by_name(owner_client, "Kramerville")
    kit = await _kit(
        owner_client,
        "SOLD-PICK",
        table_location_id=showroom,
        table_qty=2,
        chair_location_id=showroom,
        chair_qty=8,
    )
    url, action, sale = await _open_sale(
        owner_client, kind, kit["parent"]["id"], showroom, held=False
    )
    pick = await _document_pick(owner_client, kind, sale)
    issued = await owner_client.post(f"{url}/{action}")
    assert issued.status_code == 200, issued.text
    assert await _balances(owner_client, kit, showroom) == (0, 1, 4)
    inventory_after_sale = await _account_balance(owner_client, "1300")
    complete_url = f"/api/v1/picks/{pick['id']}/complete"

    wrong_location = await owner_client.post(complete_url, json={"staging_location_id": warehouse})
    assert wrong_location.status_code == 409, wrong_location.text
    assert wrong_location.json()["detail"] == "Use the location where this kit was sold"
    deliveries = await owner_client.get("/api/v1/deliveries")
    assert deliveries.json()["items"] == []
    assert await _balances(owner_client, kit, showroom) == (0, 1, 4)

    completed = await owner_client.post(complete_url, json={})
    assert completed.status_code == 200, completed.text
    assert completed.json()["status"] == "staged"
    assert completed.json()["staging_location_id"] == showroom
    assert completed.json()["invoice_id"] == issued.json()["invoice_id"]
    transfers = await owner_client.get("/api/v1/transfers")
    assert all(row.get("pick_id") != pick["id"] for row in transfers.json())
    assert await _balances(owner_client, kit, showroom) == (0, 1, 4)
    assert await _balances(owner_client, kit, warehouse) == (0, 0, 0)
    assert await _account_balance(owner_client, "1300") == inventory_after_sale

    deliveries = await owner_client.get("/api/v1/deliveries")
    (delivery_row,) = deliveries.json()["items"]
    response = await owner_client.get(f"/api/v1/deliveries/{delivery_row['id']}")
    assert response.status_code == 200, response.text
    delivery = response.json()
    source = "layby" if kind == "layby" else "sales_order"
    assert delivery["source_type"] == source
    assert delivery[f"{source}_id"] == sale["id"]
    assert delivery["location_id"] == showroom
    assert {line["sku_id"]: line["qty"] for line in delivery["lines"]} == {
        kit["table"]["id"]: 1,
        kit["chairs"]["id"]: 4,
    }
