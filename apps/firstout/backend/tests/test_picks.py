"""#581 F9 multi-location kit picks."""

from __future__ import annotations

import uuid
from decimal import Decimal
from io import BytesIO
from typing import Optional

import pytest
from httpx import AsyncClient
from pypdf import PdfReader
from sqlalchemy import event, select
from sqlalchemy.ext.asyncio import AsyncEngine, AsyncSession

from tests.pdf_fixture import assert_pdf_openable

from app.models.pick import Pick, PickStatus
from app.models.tax_invoice import InvoiceLine
from app.services.pick_allocator import (
    ComponentNeed,
    LocationStockRow,
    allocate,
)
from tests.test_purchase_orders import _create_till, _location_id_by_name
from tests.test_sku_bom import _sku
from tests.test_transfers import _receive_qty_at_location


async def _on_hand_or_zero(client: AsyncClient, sku_id: str, location_id: str) -> int:
    inv = await client.get("/api/v1/inventory")
    assert inv.status_code == 200
    row = next((item for item in inv.json() if item["sku_id"] == sku_id), None)
    if row is None:
        return 0
    loc = next((item for item in row["locations"] if item["location_id"] == location_id), None)
    return 0 if loc is None else loc["on_hand"]


def _positive_allocs(line: dict) -> list[dict]:
    return [item for item in line["allocations"] if item["qty"] > 0]


def _alloc_at(line: dict, location_id: str) -> dict:
    return next(item for item in line["allocations"] if item["location_id"] == location_id)


def _pdf_text(pdf_bytes: bytes) -> str:
    reader = PdfReader(BytesIO(pdf_bytes))
    return "\n".join(page.extract_text() or "" for page in reader.pages)


def _stock(
    location_id: uuid.UUID,
    sku_id: uuid.UUID,
    on_hand: int,
    location_type: str,
    location_name: str,
    *,
    is_archived: bool = False,
) -> LocationStockRow:
    return LocationStockRow(
        location_id=location_id,
        sku_id=sku_id,
        on_hand=on_hand,
        location_type=location_type,
        location_name=location_name,
        is_archived=is_archived,
    )


def test_allocator_warehouse_first_and_flip_prefer() -> None:
    warehouse = uuid.uuid4()
    showroom = uuid.uuid4()
    chairs = uuid.uuid4()
    needs = [ComponentNeed(sku_id=chairs, qty_needed=4)]
    stocks = [
        _stock(warehouse, chairs, 6, "warehouse", "Kramerville"),
        _stock(showroom, chairs, 6, "showroom", "Bedfordview"),
    ]
    prefer = allocate(
        needs,
        stocks,
        True,
        [showroom, warehouse],
    )
    assert prefer.lines[0].allocations[0].location_id == warehouse
    assert prefer.needs_confirm is False

    skip_warehouse = allocate(
        needs,
        stocks,
        False,
        [showroom, warehouse],
    )
    assert skip_warehouse.lines[0].allocations[0].location_id == showroom
    assert skip_warehouse.needs_confirm is True


def test_allocator_leave_behind() -> None:
    warehouse = uuid.uuid4()
    chairs = uuid.uuid4()
    result = allocate(
        [ComponentNeed(sku_id=chairs, qty_needed=4)],
        [_stock(warehouse, chairs, 6, "warehouse", "Kramerville")],
        True,
        [],
    )
    assert result.lines[0].qty_allocated == 4
    assert result.lines[0].qty_short == 0
    assert result.lines[0].allocations[0].qty == 4
    assert result.needs_confirm is False


async def _put_bom(client: AsyncClient, parent_id: str, lines: list[tuple[str, int]]) -> None:
    resp = await client.put(
        f"/api/v1/skus/{parent_id}/bom",
        json={"lines": [{"component_sku_id": sku_id, "qty": qty} for sku_id, qty in lines]},
    )
    assert resp.status_code == 200, resp.text


async def _kit(
    owner_client: AsyncClient,
    prefix: str,
    *,
    table_location_id: Optional[str] = None,
    table_qty: int = 1,
    chair_location_id: Optional[str] = None,
    chair_qty: int = 4,
    chair_bom_qty: int = 4,
) -> dict:
    table_kwargs = {}
    if table_location_id is not None:
        table_kwargs = {
            "opening_location_id": table_location_id,
            "opening_qty": table_qty,
            "opening_cost": "800.00",
        }
    chair_kwargs = {}
    if chair_location_id is not None:
        chair_kwargs = {
            "opening_location_id": chair_location_id,
            "opening_qty": chair_qty,
            "opening_cost": "100.00",
        }
    table = await _sku(owner_client, f"{prefix}-TABLE", **table_kwargs)
    chairs = await _sku(owner_client, f"{prefix}-CHAIR", **chair_kwargs)
    parent = await _sku(owner_client, f"{prefix}-SET", retail_ex_vat="5000.00")
    await _put_bom(
        owner_client,
        parent["id"],
        [(table["id"], 1), (chairs["id"], chair_bom_qty)],
    )
    return {"parent": parent, "table": table, "chairs": chairs}


async def test_always_prefer_warehouse_flip_changes_preview(
    owner_client: AsyncClient,
) -> None:
    kramerville_id = await _location_id_by_name(owner_client, "Kramerville")
    bedford_id = await _location_id_by_name(owner_client, "Bedfordview")
    chairs = await _sku(
        owner_client,
        "PCK-PREF-CHAIR",
        opening_location_id=kramerville_id,
        opening_qty=4,
        opening_cost="100.00",
    )
    adj = await owner_client.post(
        "/api/v1/adjustments",
        json={"location_id": bedford_id, "reason": "opening"},
    )
    assert adj.status_code == 201
    line = await owner_client.post(
        f"/api/v1/adjustments/{adj.json()['id']}/lines",
        json={"sku_id": chairs["id"], "qty_delta": 4, "unit_cost_zar": "100.00"},
    )
    assert line.status_code == 201, line.text
    complete = await owner_client.post(f"/api/v1/adjustments/{adj.json()['id']}/complete")
    assert complete.status_code == 200, complete.text

    parent = await _sku(owner_client, "PCK-PREF-SET", retail_ex_vat="2000.00")
    await _put_bom(owner_client, parent["id"], [(chairs["id"], 4)])

    settings = await owner_client.get("/api/v1/settings")
    assert settings.status_code == 200
    assert settings.json()["always_prefer_warehouse"] is True
    assert settings.json()["pick_priority"] == []

    patched = await owner_client.patch(
        "/api/v1/settings",
        json={
            "always_prefer_warehouse": True,
            "pick_priority": [bedford_id, kramerville_id],
        },
    )
    assert patched.status_code == 200, patched.text

    prefer = await owner_client.post(
        "/api/v1/picks/preview",
        json={"sku_id": parent["id"], "qty": 1},
    )
    assert prefer.status_code == 200, prefer.text
    prefer_positive = _positive_allocs(prefer.json()["lines"][0])
    assert prefer_positive[0]["location_id"] == kramerville_id

    flipped = await owner_client.patch(
        "/api/v1/settings",
        json={"always_prefer_warehouse": False},
    )
    assert flipped.status_code == 200
    skipped = await owner_client.post(
        "/api/v1/picks/preview",
        json={"sku_id": parent["id"], "qty": 1},
    )
    assert skipped.status_code == 200
    skipped_positive = _positive_allocs(skipped.json()["lines"][0])
    assert skipped_positive[0]["location_id"] == bedford_id


async def test_leave_behind_and_confirm_split(
    owner_client: AsyncClient,
) -> None:
    kramerville_id = await _location_id_by_name(owner_client, "Kramerville")
    bedford_id = await _location_id_by_name(owner_client, "Bedfordview")
    kit = await _kit(
        owner_client,
        "PCK-LEAVE",
        table_location_id=kramerville_id,
        table_qty=1,
        chair_location_id=kramerville_id,
        chair_qty=6,
    )
    created = await owner_client.post(
        "/api/v1/picks",
        json={"sku_id": kit["parent"]["id"], "qty": 1},
    )
    assert created.status_code == 201, created.text
    body = created.json()
    assert body["number"].startswith("PCK-")
    chair_line = next(line for line in body["lines"] if line["sku_id"] == kit["chairs"]["id"])
    assert chair_line["qty_needed"] == 4
    assert _alloc_at(chair_line, kramerville_id)["qty"] == 4
    assert await _on_hand_or_zero(owner_client, kit["chairs"]["id"], kramerville_id) == 6

    split_kit = await _kit(
        owner_client,
        "PCK-SPLIT",
        table_location_id=kramerville_id,
        table_qty=1,
        chair_location_id=bedford_id,
        chair_qty=4,
    )
    split = await owner_client.post(
        "/api/v1/picks",
        json={"sku_id": split_kit["parent"]["id"], "qty": 1},
    )
    assert split.status_code == 201, split.text
    assert split.json()["needs_confirm"] is True
    denied = await owner_client.post(f"/api/v1/picks/{split.json()['id']}/confirm", json={})
    assert denied.status_code == 409
    assert denied.json()["detail"] == "confirm_split required"
    confirmed = await owner_client.post(
        f"/api/v1/picks/{split.json()['id']}/confirm",
        json={"confirm_split": True},
    )
    assert confirmed.status_code == 200
    assert confirmed.json()["status"] == "confirmed"


async def test_till_kit_requires_pick_does_not_drop_showroom_stock(
    async_client: AsyncClient,
    owner_client: AsyncClient,
) -> None:
    kramerville_id = await _location_id_by_name(owner_client, "Kramerville")
    bedford_id = await _location_id_by_name(owner_client, "Bedfordview")
    kit = await _kit(
        owner_client,
        "PCK-TILL409",
        table_location_id=bedford_id,
        table_qty=1,
        chair_location_id=kramerville_id,
        chair_qty=4,
    )
    till = await _create_till(async_client, owner_client)
    sale = await till.post(
        "/api/v1/till/sales",
        json={
            "location_id": bedford_id,
            "lines": [{"sku_id": kit["parent"]["id"], "qty": 1}],
            "tender": "cash",
        },
    )
    assert sale.status_code == 409
    detail = sale.json()["detail"]
    assert detail["code"] == "kit_requires_pick"
    assert len(detail["kits"]) == 1
    block = detail["kits"][0]
    assert block["sku_id"] == kit["parent"]["id"]
    assert block["sku_code"] == kit["parent"]["our_ref"]
    assert block["sku_name"] == kit["parent"]["name"]
    assert block["location_id"] == bedford_id
    assert block["location_name"] == "Bedfordview"
    assert block["qty"] == 1
    assert block["reason"] == "split_pick"
    assert "Create a pick" in block["message"]
    assert kit["parent"]["our_ref"] in block["message"]
    assert await _on_hand_or_zero(owner_client, kit["table"]["id"], bedford_id) == 1


async def test_till_kit_blocks_list_each_kit_split_and_missing(
    async_client: AsyncClient,
    owner_client: AsyncClient,
) -> None:
    kramerville_id = await _location_id_by_name(owner_client, "Kramerville")
    bedford_id = await _location_id_by_name(owner_client, "Bedfordview")
    split_kit = await _kit(
        owner_client,
        "PCK-MULTI-SPLIT",
        table_location_id=bedford_id,
        table_qty=1,
        chair_location_id=kramerville_id,
        chair_qty=4,
    )
    missing_kit = await _kit(
        owner_client,
        "PCK-MULTI-MISS",
        table_location_id=bedford_id,
        table_qty=1,
    )
    ready_kit = await _kit(
        owner_client,
        "PCK-MULTI-READY",
        table_location_id=bedford_id,
        table_qty=1,
        chair_location_id=bedford_id,
        chair_qty=4,
    )
    till = await _create_till(async_client, owner_client)
    sale = await till.post(
        "/api/v1/till/sales",
        json={
            "location_id": bedford_id,
            "lines": [
                {"sku_id": ready_kit["parent"]["id"], "qty": 1},
                {"sku_id": split_kit["parent"]["id"], "qty": 1},
                {"sku_id": missing_kit["parent"]["id"], "qty": 1},
            ],
            "tender": "cash",
        },
    )
    assert sale.status_code == 409
    detail = sale.json()["detail"]
    assert detail["code"] == "kit_requires_pick"
    # The till drops a kit that does not look exactly like this and shows a plain error instead.
    for kit in detail["kits"]:
        assert {key: type(value) for key, value in kit.items()} == {
            "sku_id": str,
            "sku_code": str,
            "sku_name": str,
            "qty": int,
            "location_id": str,
            "location_name": str,
            "reason": str,
            "message": str,
        }
        assert kit["reason"] in {"missing_parts", "split_pick"}
    by_code = {kit["sku_code"]: kit for kit in detail["kits"]}
    assert set(by_code) == {
        split_kit["parent"]["our_ref"],
        missing_kit["parent"]["our_ref"],
    }
    assert by_code[split_kit["parent"]["our_ref"]]["reason"] == "split_pick"
    assert by_code[missing_kit["parent"]["our_ref"]]["reason"] == "missing_parts"
    assert ready_kit["parent"]["our_ref"] not in by_code
    assert split_kit["parent"]["name"] in detail["message"]
    assert missing_kit["parent"]["name"] in detail["message"]
    assert await _on_hand_or_zero(owner_client, ready_kit["table"]["id"], bedford_id) == 1
    assert await _on_hand_or_zero(owner_client, ready_kit["chairs"]["id"], bedford_id) == 4


async def test_till_two_confirmed_picks_sell_both_kits(
    async_client: AsyncClient,
    owner_client: AsyncClient,
    async_db: AsyncSession,
) -> None:
    kramerville_id = await _location_id_by_name(owner_client, "Kramerville")
    bedford_id = await _location_id_by_name(owner_client, "Bedfordview")
    first = await _kit(
        owner_client,
        "PCK-TWO-A",
        table_location_id=kramerville_id,
        table_qty=1,
        chair_location_id=kramerville_id,
        chair_qty=4,
    )
    second = await _kit(
        owner_client,
        "PCK-TWO-B",
        table_location_id=kramerville_id,
        table_qty=1,
        chair_location_id=kramerville_id,
        chair_qty=4,
    )
    lamp = await _sku(
        owner_client,
        "PCK-TWO-LAMP",
        opening_location_id=bedford_id,
        opening_qty=3,
        opening_cost="30.00",
        retail_ex_vat="100.00",
    )
    pick_ids = []
    for kit in (first, second):
        created = await owner_client.post(
            "/api/v1/picks",
            json={"sku_id": kit["parent"]["id"], "qty": 1},
        )
        assert created.status_code == 201, created.text
        confirmed = await owner_client.post(
            f"/api/v1/picks/{created.json()['id']}/confirm",
            json={},
        )
        assert confirmed.status_code == 200, confirmed.text
        pick_ids.append(created.json()["id"])
    till = await _create_till(async_client, owner_client)
    sale = await till.post(
        "/api/v1/till/sales",
        json={
            "location_id": bedford_id,
            "lines": [
                {"sku_id": first["parent"]["id"], "qty": 1},
                {"sku_id": second["parent"]["id"], "qty": 1},
                {"sku_id": lamp["id"], "qty": 2},
            ],
            "tender": "cash",
            "pick_ids": pick_ids,
        },
    )
    assert sale.status_code == 201, sale.text
    assert {
        line["sku_id"]: (line["qty"], Decimal(line["unit_ex_vat"])) for line in sale.json()["lines"]
    } == {
        first["parent"]["id"]: (1, Decimal("5000.00")),
        second["parent"]["id"]: (1, Decimal("5000.00")),
        lamp["id"]: (2, Decimal("100.00")),
    }
    assert await _on_hand_or_zero(owner_client, lamp["id"], bedford_id) == 1
    for kit in (first, second):
        assert await _on_hand_or_zero(owner_client, kit["table"]["id"], kramerville_id) == 0
        assert await _on_hand_or_zero(owner_client, kit["chairs"]["id"], kramerville_id) == 0

    # Completing a confirmed pick after sale still stages it for delivery, without
    # taking more stock or treating its original allocation as an available transfer.
    wrong_location = await till.post(
        f"/api/v1/picks/{pick_ids[0]}/complete", json={"staging_location_id": bedford_id}
    )
    assert wrong_location.status_code == 409, wrong_location.text

    # Sales written by the earlier implementation could contain a sold split pick.
    invoice_line = await async_db.scalar(
        select(InvoiceLine).where(
            InvoiceLine.invoice_id == uuid.UUID(sale.json()["invoice_id"]),
            InvoiceLine.sku_id == uuid.UUID(first["parent"]["id"]),
        )
    )
    assert invoice_line is not None
    original = invoice_line.kit_fulfillment
    assert original is not None
    invoice_line.kit_fulfillment = {
        **original,
        "components": [
            {
                **component,
                "location_id": (
                    bedford_id if component["sku_id"] == first["chairs"]["id"] else kramerville_id
                ),
            }
            for component in original["components"]
        ],
    }
    await async_db.flush()
    split = await till.post(f"/api/v1/picks/{pick_ids[0]}/complete", json={})
    assert split.status_code == 409, split.text
    assert "no single staging location" in split.text
    persisted = await owner_client.get(f"/api/v1/picks/{pick_ids[0]}")
    assert persisted.status_code == 200, persisted.text
    assert persisted.json()["staging_location_id"] is None
    invoice_line.kit_fulfillment = original
    await async_db.flush()

    completed = await till.post(f"/api/v1/picks/{pick_ids[0]}/complete", json={})
    assert completed.status_code == 200, completed.text
    assert completed.json()["status"] == "staged"
    assert completed.json()["staging_location_id"] == kramerville_id
    assert completed.json()["invoice_id"] == sale.json()["invoice_id"]
    assert (
        sum(item["qty"] for item in completed.json()["lines"][0]["allocations"])
        == completed.json()["lines"][0]["qty_needed"]
    )
    transfers = await owner_client.get("/api/v1/transfers")
    assert transfers.status_code == 200, transfers.text
    assert all(row.get("pick_id") != pick_ids[0] for row in transfers.json())


async def test_till_kit_100_percent_showroom_still_sells(
    async_client: AsyncClient,
    owner_client: AsyncClient,
) -> None:
    bedford_id = await _location_id_by_name(owner_client, "Bedfordview")
    kit = await _kit(
        owner_client,
        "PCK-TILL-OK",
        table_location_id=bedford_id,
        table_qty=1,
        chair_location_id=bedford_id,
        chair_qty=4,
    )
    till = await _create_till(async_client, owner_client)
    sale = await till.post(
        "/api/v1/till/sales",
        json={
            "location_id": bedford_id,
            "lines": [{"sku_id": kit["parent"]["id"], "qty": 1}],
            "tender": "cash",
        },
    )
    assert sale.status_code == 201, sale.text
    assert sale.json()["lines"][0]["sku_id"] == kit["parent"]["id"]
    assert await _on_hand_or_zero(owner_client, kit["table"]["id"], bedford_id) == 0
    assert await _on_hand_or_zero(owner_client, kit["chairs"]["id"], bedford_id) == 0


async def test_complete_creates_f2_then_receive_stages(
    async_client: AsyncClient,
    owner_client: AsyncClient,
) -> None:
    kramerville_id = await _location_id_by_name(owner_client, "Kramerville")
    bedford_id = await _location_id_by_name(owner_client, "Bedfordview")
    kit = await _kit(
        owner_client,
        "PCK-F2",
        table_location_id=kramerville_id,
        table_qty=1,
        chair_location_id=bedford_id,
        chair_qty=4,
    )
    created = await owner_client.post(
        "/api/v1/picks",
        json={"sku_id": kit["parent"]["id"], "qty": 1},
    )
    assert created.status_code == 201, created.text
    pick_id = created.json()["id"]
    confirmed = await owner_client.post(
        f"/api/v1/picks/{pick_id}/confirm",
        json={"confirm_split": True},
    )
    assert confirmed.status_code == 200
    before_dest = await _on_hand_or_zero(owner_client, kit["chairs"]["id"], kramerville_id)
    completed = await owner_client.post(f"/api/v1/picks/{pick_id}/complete", json={})
    assert completed.status_code == 200, completed.text
    assert completed.json()["status"] == "picking"
    transfers = await owner_client.get("/api/v1/transfers")
    assert transfers.status_code == 200
    pick_xfers = [row for row in transfers.json() if row.get("pick_id") == pick_id]
    assert len(pick_xfers) == 1
    assert pick_xfers[0]["status"] == "in_transit"
    assert pick_xfers[0]["to_location_id"] == kramerville_id
    assert await _on_hand_or_zero(owner_client, kit["chairs"]["id"], kramerville_id) == before_dest

    received = await owner_client.post(
        f"/api/v1/transfers/{pick_xfers[0]['id']}/receive",
        json={
            "lines": [
                {"line_id": line["id"], "qty_received": line["qty_dispatched"]}
                for line in pick_xfers[0]["lines"]
            ]
        },
    )
    assert received.status_code == 200, received.text
    staged = await owner_client.get(f"/api/v1/picks/{pick_id}")
    assert staged.status_code == 200
    assert staged.json()["status"] == "staged"


async def test_till_staged_kit_uses_staging_quantity_and_cost(
    owner_client: AsyncClient,
    async_db: AsyncSession,
) -> None:
    warehouse_id = await _location_id_by_name(owner_client, "Kramerville")
    showroom_id = await _location_id_by_name(owner_client, "Bedfordview")
    kit = await _kit(
        owner_client,
        "PCK-STAGED-SALE",
        table_location_id=warehouse_id,
        chair_location_id=showroom_id,
    )
    pick = await owner_client.post("/api/v1/picks", json={"sku_id": kit["parent"]["id"], "qty": 1})
    assert pick.status_code == 201, pick.text
    pick_id = pick.json()["id"]
    confirmation = await owner_client.post(
        f"/api/v1/picks/{pick_id}/confirm", json={"confirm_split": True}
    )
    assert confirmation.status_code == 200, confirmation.text

    # Source chairs cost R100. Add four R150 chairs at staging after allocation
    # so receipt blends them to R125, which is the value of the stock sold.
    adjustment = await owner_client.post(
        "/api/v1/adjustments", json={"location_id": warehouse_id, "reason": "opening"}
    )
    assert adjustment.status_code == 201, adjustment.text
    adjustment_path = f"/api/v1/adjustments/{adjustment.json()['id']}"
    added = await owner_client.post(
        f"{adjustment_path}/lines",
        json={"sku_id": kit["chairs"]["id"], "qty_delta": 4, "unit_cost_zar": "150.00"},
    )
    assert added.status_code == 201, added.text
    applied = await owner_client.post(f"{adjustment_path}/complete")
    assert applied.status_code == 200, applied.text

    payload = {
        "location_id": showroom_id,
        "lines": [{"sku_id": kit["parent"]["id"], "qty": 1}],
        "tender": "cash",
        "pick_id": pick_id,
    }
    not_staged = await owner_client.post("/api/v1/till/sales", json=payload)
    assert not_staged.status_code == 409, not_staged.text
    assert "Stage split pick" in not_staged.text
    still_confirmed = await owner_client.get(f"/api/v1/picks/{pick_id}")
    assert still_confirmed.status_code == 200, still_confirmed.text
    assert still_confirmed.json()["status"] == "confirmed"
    assert still_confirmed.json()["invoice_id"] is None
    assert await _on_hand_or_zero(owner_client, kit["chairs"]["id"], showroom_id) == 4

    completed = await owner_client.post(f"/api/v1/picks/{pick_id}/complete", json={})
    assert completed.status_code == 200, completed.text
    assert completed.json()["status"] == "picking"
    transfers = await owner_client.get("/api/v1/transfers")
    assert transfers.status_code == 200, transfers.text
    transfer = next(row for row in transfers.json() if row.get("pick_id") == pick_id)

    denied = await owner_client.post("/api/v1/till/sales", json=payload)
    assert denied.status_code == 409, denied.text
    assert "Receive the staging transfers" in denied.text
    assert await _on_hand_or_zero(owner_client, kit["chairs"]["id"], warehouse_id) == 4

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
    sale = await owner_client.post("/api/v1/till/sales", json=payload)
    assert sale.status_code == 201, sale.text
    invoice_id = sale.json()["invoice_id"]
    assert await _on_hand_or_zero(owner_client, kit["table"]["id"], warehouse_id) == 0
    assert await _on_hand_or_zero(owner_client, kit["chairs"]["id"], warehouse_id) == 4
    assert await _on_hand_or_zero(owner_client, kit["chairs"]["id"], showroom_id) == 0
    deliveries = await owner_client.get("/api/v1/deliveries")
    assert deliveries.status_code == 200, deliveries.text
    delivery = next(row for row in deliveries.json()["items"] if row["invoice_id"] == invoice_id)
    assert delivery["location_id"] == warehouse_id

    replay = await owner_client.post("/api/v1/till/sales", json=payload)
    assert replay.status_code == 409, replay.text
    assert "already linked to an invoice" in replay.text
    assert await _on_hand_or_zero(owner_client, kit["chairs"]["id"], warehouse_id) == 4

    journals = await owner_client.get("/api/v1/journals")
    assert journals.status_code == 200, journals.text
    cogs = next(
        entry
        for entry in journals.json()["items"]
        if entry["document_id"] == invoice_id and entry["memo"].startswith("COGS for till sale")
    )
    journal = await owner_client.get(f"/api/v1/journals/{cogs['id']}")
    assert journal.status_code == 200, journal.text
    credit = next(row for row in journal.json()["lines"] if row["account_code"] == "1300")
    assert Decimal(credit["credit_zar"]) == Decimal("1300.00")

    line = await async_db.scalar(
        select(InvoiceLine).where(InvoiceLine.invoice_id == uuid.UUID(invoice_id))
    )
    assert line is not None
    history = line.kit_fulfillment
    assert history is not None
    assert history["pick_id"] == pick_id
    debit = next(row for row in journal.json()["lines"] if Decimal(row["debit_zar"]) > 0)
    assert history["cogs_account_code"] == debit["account_code"]
    assert {
        row["sku_id"]: (
            row["location_id"],
            row["qty"],
            Decimal(row["unit_cost_zar"]),
            Decimal(row["total_zar"]),
        )
        for row in history["components"]
    } == {
        kit["table"]["id"]: (warehouse_id, 1, Decimal("800"), Decimal("800")),
        kit["chairs"]["id"]: (warehouse_id, 4, Decimal("125"), Decimal("500")),
    }


@pytest.mark.parametrize("legacy_false_staged", [False, True])
async def test_cancelled_split_transfer_requires_only_missing_stock_to_be_retried(
    owner_client: AsyncClient, async_db: AsyncSession, legacy_false_staged: bool
) -> None:
    from tests.test_record_workspace import query
    from tests.test_sale_document_kit_stock import _document_pick, _open_sale

    warehouse = await _location_id_by_name(owner_client, "Kramerville")
    showroom = await _location_id_by_name(owner_client, "Bedfordview")
    staging = await owner_client.post(
        "/api/v1/locations", json={"name": "Synthetic staging", "type": "warehouse"}
    )
    assert staging.status_code == 201, staging.text
    staging_id = staging.json()["id"]
    kit = await _kit(
        owner_client,
        "PCK-CANCEL-RETRY",
        table_location_id=warehouse,
        table_qty=2,
        chair_location_id=showroom,
    )
    fixture = await _sku(
        owner_client,
        "PCK-CANCEL-RETRY-FIXTURE",
        opening_location_id=staging_id,
        opening_qty=1,
        opening_cost="30.00",
    )
    table_id, chair_id = kit["table"]["id"], kit["chairs"]["id"]
    parent_id = kit["parent"]["id"]
    await _put_bom(owner_client, parent_id, [(table_id, 1), (chair_id, 4), (fixture["id"], 1)])
    layby_url, sale_action, layby = await _open_sale(
        owner_client, "layby", parent_id, showroom, held=False
    )
    pick = await _document_pick(owner_client, "layby", layby)
    pick_url = f"/api/v1/picks/{pick['id']}"

    async def transfers():
        listing = await owner_client.get("/api/v1/transfers")
        assert listing.status_code == 200, listing.text
        return [row for row in listing.json() if row["pick_id"] == pick["id"]]

    async def receive(transfer):
        received = await owner_client.post(
            f"/api/v1/transfers/{transfer['id']}/receive",
            json={
                "lines": [
                    {"line_id": line["id"], "qty_received": line["qty_dispatched"]}
                    for line in transfer["lines"]
                ],
            },
        )
        assert received.status_code == 200, received.text

    initial = await owner_client.post(
        f"{pick_url}/complete", json={"staging_location_id": staging_id}
    )
    assert initial.status_code == 200, initial.text
    assert initial.json()["status"] == "picking"
    dispatched = {row["from_location_id"]: row for row in await transfers()}
    assert set(dispatched) == {warehouse, showroom}

    # Separate stock happens to fill the missing SKU at staging but is not part of this pick.
    adjustment = await owner_client.post(
        "/api/v1/adjustments", json={"location_id": staging_id, "reason": "opening"}
    )
    assert adjustment.status_code == 201, adjustment.text
    adjustment_url = f"/api/v1/adjustments/{adjustment.json()['id']}"
    line = await owner_client.post(
        f"{adjustment_url}/lines",
        json={"sku_id": chair_id, "qty_delta": 4, "unit_cost_zar": "200"},
    )
    assert line.status_code == 201, line.text
    posted = await owner_client.post(f"{adjustment_url}/complete")
    assert posted.status_code == 200, posted.text

    cancelled = await owner_client.post(f"/api/v1/transfers/{dispatched[showroom]['id']}/cancel")
    assert cancelled.status_code == 200, cancelled.text
    await receive(dispatched[warehouse])
    still_picking = await owner_client.get(pick_url)
    assert still_picking.json()["status"] == "picking"
    deliveries = await owner_client.get("/api/v1/deliveries")
    assert deliveries.status_code == 200, deliveries.text
    assert all(row["layby_id"] != layby["id"] for row in deliveries.json()["items"])

    if legacy_false_staged:
        legacy = await async_db.get(Pick, uuid.UUID(pick["id"]))
        assert legacy is not None
        legacy.status = PickStatus.STAGED
        await async_db.commit()
        fallback = await owner_client.get(pick_url)
        assert fallback.status_code == 200, fallback.text
        assert fallback.json()["status"] == "picking"
        active = await owner_client.get("/api/v1/picks?source_type=layby&exclude_status=staged")
        assert active.status_code == 200, active.text
        assert next(row for row in active.json() if row["id"] == pick["id"])["status"] == "picking"
        excluded = await owner_client.get("/api/v1/picks?source_type=layby&exclude_status=picking")
        assert excluded.status_code == 200, excluded.text
        assert all(row["id"] != pick["id"] for row in excluded.json())
        workspace = await query(
            owner_client,
            "picks",
            q=pick["number"],
            filters=[{"field": "status", "operator": "eq", "value": "picking"}],
        )
        assert workspace["counts"] == {"active": 1, "archived": 0}
        assert len(workspace["items"]) == 1
        assert workspace["items"][0]["id"] == pick["id"]
        assert workspace["items"][0]["status"] == "picking"

    denied = await owner_client.post(f"{layby_url}/{sale_action}")
    assert denied.status_code == 409, denied.text
    assert await _on_hand_or_zero(owner_client, chair_id, showroom) == 4
    assert await _on_hand_or_zero(owner_client, chair_id, staging_id) == 4
    assert await _on_hand_or_zero(owner_client, table_id, warehouse) == 1
    assert await _on_hand_or_zero(owner_client, table_id, staging_id) == 1

    wrong = await owner_client.post(f"{pick_url}/complete", json={"staging_location_id": warehouse})
    assert wrong.status_code == 409, wrong.text
    retried = await owner_client.post(f"{pick_url}/complete", json={})
    assert retried.status_code == 200, retried.text
    assert retried.json()["status"] == "picking"
    pending = [row for row in await transfers() if row["status"] == "in_transit"]
    assert len(pending) == 1
    replacement = pending[0]
    assert replacement["from_location_id"] == showroom
    assert replacement["to_location_id"] == staging_id
    assert [(row["sku_id"], Decimal(row["qty_dispatched"])) for row in replacement["lines"]] == [
        (chair_id, Decimal(4)),
    ]
    again = await owner_client.post(f"{pick_url}/complete", json={})
    assert again.status_code == 409, again.text
    assert len(await transfers()) == 3

    await receive(replacement)
    ready = await owner_client.get(pick_url)
    assert ready.json()["status"] == "staged"
    assert ready.json()["staging_location_id"] == staging_id
    deliveries = await owner_client.get("/api/v1/deliveries")
    delivery = next(row for row in deliveries.json()["items"] if row["layby_id"] == layby["id"])
    assert delivery["location_id"] == staging_id
    issued = await owner_client.post(f"{layby_url}/{sale_action}")
    assert issued.status_code == 200, issued.text
    assert await _on_hand_or_zero(owner_client, chair_id, showroom) == 0
    assert await _on_hand_or_zero(owner_client, chair_id, staging_id) == 4
    assert await _on_hand_or_zero(owner_client, table_id, warehouse) == 1
    assert await _on_hand_or_zero(owner_client, table_id, staging_id) == 0
    assert await _on_hand_or_zero(owner_client, fixture["id"], staging_id) == 0


async def test_in_transit_qty_not_allocatable(
    async_client: AsyncClient,
    owner_client: AsyncClient,
) -> None:
    kramerville_id = await _location_id_by_name(owner_client, "Kramerville")
    bedford_id = await _location_id_by_name(owner_client, "Bedfordview")
    data = await _receive_qty_at_location(
        async_client,
        owner_client,
        qty=8,
        location_name="Kramerville",
        our_ref="PCK-TRANSIT-CHAIR",
    )
    chairs_id = data["sku"]["id"]
    draft = await owner_client.post(
        "/api/v1/transfers",
        json={
            "from_location_id": kramerville_id,
            "to_location_id": bedford_id,
            "lines": [{"sku_id": chairs_id, "qty": 4}],
        },
    )
    assert draft.status_code == 201, draft.text
    dispatched = await owner_client.post(f"/api/v1/transfers/{draft.json()['id']}/dispatch")
    assert dispatched.status_code == 200
    parent = await _sku(owner_client, "PCK-TRANSIT-SET", retail_ex_vat="2000.00")
    await _put_bom(owner_client, parent["id"], [(chairs_id, 8)])
    preview = await owner_client.post(
        "/api/v1/picks/preview",
        json={"sku_id": parent["id"], "qty": 1},
    )
    assert preview.status_code == 200
    line = preview.json()["lines"][0]
    assert line["qty_allocated"] == 4
    assert line["qty_short"] == 4


async def test_third_location_is_just_another_row(owner_client: AsyncClient) -> None:
    sandton = await owner_client.post(
        "/api/v1/locations",
        json={"name": "Sandton", "type": "warehouse"},
    )
    assert sandton.status_code == 201, sandton.text
    sandton_id = sandton.json()["id"]
    chairs = await _sku(
        owner_client,
        "PCK-THIRD-CHAIR",
        opening_location_id=sandton_id,
        opening_qty=4,
        opening_cost="100.00",
    )
    parent = await _sku(owner_client, "PCK-THIRD-SET", retail_ex_vat="2000.00")
    await _put_bom(owner_client, parent["id"], [(chairs["id"], 4)])
    preview = await owner_client.post(
        "/api/v1/picks/preview",
        json={"sku_id": parent["id"], "qty": 1},
    )
    assert preview.status_code == 200, preview.text
    allocs = preview.json()["lines"][0]["allocations"]
    assert {item["location_id"] for item in allocs} >= {sandton_id}
    positive = _positive_allocs(preview.json()["lines"][0])
    assert len(positive) == 1
    assert positive[0]["location_id"] == sandton_id
    assert positive[0]["qty"] == 4


async def test_does_not_patch_invoice_description(
    async_client: AsyncClient,
    owner_client: AsyncClient,
) -> None:
    kramerville_id = await _location_id_by_name(owner_client, "Kramerville")
    bedford_id = await _location_id_by_name(owner_client, "Bedfordview")
    kit = await _kit(
        owner_client,
        "PCK-DESC",
        table_location_id=kramerville_id,
        table_qty=1,
        chair_location_id=kramerville_id,
        chair_qty=4,
    )
    created = await owner_client.post(
        "/api/v1/picks",
        json={"sku_id": kit["parent"]["id"], "qty": 1},
    )
    assert created.status_code == 201, created.text
    pick_id = created.json()["id"]
    confirmed = await owner_client.post(f"/api/v1/picks/{pick_id}/confirm", json={})
    assert confirmed.status_code == 200, confirmed.text
    till = await _create_till(async_client, owner_client)
    sale = await till.post(
        "/api/v1/till/sales",
        json={
            "location_id": bedford_id,
            "lines": [{"sku_id": kit["parent"]["id"], "qty": 1}],
            "tender": "cash",
            "pick_id": pick_id,
        },
    )
    assert sale.status_code == 201, sale.text
    invoice = await owner_client.get(f"/api/v1/invoices/{sale.json()['invoice_id']}")
    assert invoice.status_code == 200
    line = invoice.json()["lines"][0]
    assert line["sku_id"] == kit["parent"]["id"]
    assert line["description"] == kit["parent"]["name"]
    pdf = await owner_client.get(f"/api/v1/picks/{pick_id}/pdf")
    assert pdf.status_code == 200
    assert_pdf_openable(pdf.content)
    text = _pdf_text(pdf.content)
    assert "Firstout" in text
    assert created.json()["number"] in text
    assert "Set completeness" in text


async def test_non_kit_sales_order_pick_confirms(
    async_client: AsyncClient,
    owner_client: AsyncClient,
) -> None:
    from tests.test_sales_orders import _open_held_order

    order = await _open_held_order(
        async_client,
        owner_client,
        "PCK-SOFA",
        qty=1,
        hold_qty=1,
        deposit=None,
    )
    line_id = (await owner_client.get(f"/api/v1/orders/{order['id']}")).json()["lines"][0]["id"]
    created = await owner_client.post(
        "/api/v1/picks",
        json={"sales_order_line_id": line_id},
    )
    assert created.status_code == 201, created.text
    body = created.json()
    assert body["source_type"] == "sales_order"
    assert body["kit_sku_id"] is None
    assert len(body["lines"]) == 1
    assert body["lines"][0]["sku_id"] == order["_sku_id"]
    pick_id = body["id"]
    confirmed = await owner_client.post(
        f"/api/v1/picks/{pick_id}/confirm",
        json={"confirm_split": True},
    )
    assert confirmed.status_code == 200, confirmed.text
    completed = await owner_client.post(f"/api/v1/picks/{pick_id}/complete", json={})
    assert completed.status_code == 200, completed.text
    assert completed.json()["status"] == "staged"


async def test_kit_sales_order_pick_explodes(
    owner_client: AsyncClient,
) -> None:
    kramerville_id = await _location_id_by_name(owner_client, "Kramerville")
    kit = await _kit(
        owner_client,
        "PCK-SOKIT",
        table_location_id=kramerville_id,
        table_qty=1,
        chair_location_id=kramerville_id,
        chair_qty=4,
    )
    from tests.test_quotes import _named_customer
    from tests.test_till import _set_retail_price

    await _set_retail_price(owner_client, kit["parent"]["id"], "5000.00")
    customer_id = await _named_customer(owner_client, "Kit SO Pick")
    quote = await owner_client.post(
        "/api/v1/quotes",
        json={"customer_id": customer_id, "lines": [{"sku_id": kit["parent"]["id"], "qty": 1}]},
    )
    assert quote.status_code == 201, quote.text
    accepted = await owner_client.post(
        f"/api/v1/quotes/{quote.json()['id']}/accept",
        json={"location_id": kramerville_id, "hold_stock": False},
    )
    assert accepted.status_code == 200, accepted.text
    line_id = accepted.json()["lines"][0]["id"]
    created = await owner_client.post(
        "/api/v1/picks",
        json={"sales_order_line_id": line_id},
    )
    assert created.status_code == 201, created.text
    body = created.json()
    assert body["kit_sku_id"] == kit["parent"]["id"]
    sku_ids = {line["sku_id"] for line in body["lines"]}
    assert kit["table"]["id"] in sku_ids
    assert kit["chairs"]["id"] in sku_ids
    confirmed = await owner_client.post(
        f"/api/v1/picks/{body['id']}/confirm",
        json={"confirm_split": True},
    )
    assert confirmed.status_code == 200, confirmed.text


async def test_pick_list_reads_stock_once_and_matches_each_pick(
    owner_client: AsyncClient, async_engine: AsyncEngine
) -> None:
    kramerville_id = await _location_id_by_name(owner_client, "Kramerville")
    kit = await _kit(
        owner_client,
        "PCK-LIST",
        table_location_id=kramerville_id,
        chair_location_id=kramerville_id,
    )
    statements: list[str] = []

    def capture(_conn, _cursor, statement, *_args) -> None:
        statements.append(statement)

    async def listed() -> tuple[list[dict], int]:
        statements.clear()
        event.listen(async_engine.sync_engine, "before_cursor_execute", capture)
        try:
            response = await owner_client.get("/api/v1/picks")
        finally:
            event.remove(async_engine.sync_engine, "before_cursor_execute", capture)
        assert response.status_code == 200, response.text
        return response.json(), len(statements)

    async def add_pick() -> None:
        created = await owner_client.post(
            "/api/v1/picks", json={"sku_id": kit["parent"]["id"], "qty": 1}
        )
        assert created.status_code == 201, created.text

    await add_pick()
    _, with_one = await listed()
    for _ in range(3):
        await add_pick()
    picks, with_four = await listed()
    assert len(picks) == 4 and all(len(pick["lines"]) == 2 for pick in picks)
    # Stock is read once for the whole list, never per pick or per line.
    assert with_four == with_one, statements
    # The batched list equals the single-pick path, which reads stock per pick.
    for pick in picks:
        assert (await owner_client.get(f"/api/v1/picks/{pick['id']}")).json() == pick
