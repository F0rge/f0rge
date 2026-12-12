"""Warehouse record workspaces: the list endpoints' rows and fields, plus derived columns."""

from __future__ import annotations

import datetime
import uuid
from typing import Optional

from httpx import AsyncClient

from app.schemas.pick import PickLineResponse
from app.schemas.record_workspace import WorkspaceDeliveryRow, WorkspacePickRow
from app.services.record_workspace_filters import label
from tests.conftest import authenticate_as, create_test_staff
from tests.test_deliveries import _delivery_payload_invoice, _paid_till_sale
from tests.test_picks import _kit
from tests.test_purchase_orders import (
    _create_supplier,
    _create_warehouse,
    _location_id_by_name,
    _relogin_owner,
)
from tests.test_record_workspace import PREFIX, query
from tests.test_transfers import _draft_payload, _receive_qty_at_location

# Columns the workspace adds to each list endpoint's own response model.
DERIVED = {
    "transfers": {"line_count", "total_qty", "is_closed"},
    "picks": {"is_closed", "item_label"},
    "deliveries": {"is_closed", "source_number"},
    "inbound-orders": {"is_received"},
}


async def _ok(
    client: AsyncClient, path: str, json: Optional[dict] = None, status: int = 200
) -> dict:
    response = await client.post(path, json=json or {})
    assert response.status_code == status, response.text
    return response.json()


async def _endpoint_rows(client: AsyncClient, resource: str) -> dict[str, dict]:
    if resource in {"transfers", "picks"}:
        response = await client.get(f"/api/v1/{resource}")
        assert response.status_code == 200, response.text
        return {row["id"]: row for row in response.json()}
    path = "/api/v1/deliveries" if resource == "deliveries" else "/api/v1/purchase-orders"
    response = await client.get(path, params={"limit": 100})
    assert response.status_code == 200, response.text
    page = response.json()
    assert page["total"] <= 100
    return {
        row["id"]: row
        for row in page["items"]
        if resource == "deliveries"
        or (row["status"] in {"on_water", "landed", "received"} and not row["is_archive"])
    }


async def _workspace_rows(client: AsyncClient, resource: str) -> dict[str, dict]:
    result = await query(client, resource, lifecycle="all", limit=100)
    assert result["total"] == len(result["items"])
    return {row["id"]: row for row in result["items"]}


async def test_warehouse_workspaces_derive_columns_and_lifecycles(
    owner_client: AsyncClient,
) -> None:
    sku_id, bedford_id, invoice_id, _ = await _paid_till_sale(owner_client, owner_client, "WWS")
    kramerville_id = await _location_id_by_name(owner_client, "Kramerville")

    # A received transfer (from the sale's setup) and an open draft.
    draft = await _ok(
        owner_client,
        "/api/v1/transfers",
        {
            "from_location_id": bedford_id,
            "to_location_id": kramerville_id,
            "lines": [{"sku_id": sku_id, "qty": 1}],
        },
        status=201,
    )
    transfers = await _workspace_rows(owner_client, "transfers")
    received = next(row for row in transfers.values() if row["status"] == "received")
    assert (received["line_count"], received["total_qty"], received["is_closed"]) == (1, "2", True)
    assert transfers[draft["id"]]["total_qty"] == "1"
    assert not transfers[draft["id"]]["is_closed"]
    active = await query(owner_client, "transfers")
    listed = [row["id"] for row in active["items"]]
    assert draft["id"] in listed and received["id"] not in listed
    assert active["counts"] == {"active": 1, "archived": 1}
    # Derived columns filter and sort over HTTP like stored ones.
    by_qty = await query(
        owner_client, "transfers", lifecycle="all", sort={"field": "total_qty", "direction": "desc"}
    )
    assert [row["id"] for row in by_qty["items"]] == [received["id"], draft["id"]]
    over_one = await query(
        owner_client,
        "transfers",
        lifecycle="all",
        filters=[{"field": "total_qty", "operator": "gt", "value": 1}],
    )
    assert [row["id"] for row in over_one["items"]] == [received["id"]]

    # Cancelled and staged picks are closed, a draft is open; all labelled by their kit.
    kit = await _kit(
        owner_client,
        "WWS-KIT",
        table_location_id=kramerville_id,
        chair_location_id=kramerville_id,
    )
    renamed = await owner_client.patch(
        f"/api/v1/skus/{kit['parent']['id']}", json={"name": "WWS dining set"}
    )
    assert renamed.status_code == 200, renamed.text
    pick_body = {"sku_id": kit["parent"]["id"], "qty": 1}
    cancelled_pick = await _ok(owner_client, "/api/v1/picks", pick_body, status=201)
    await _ok(owner_client, f"/api/v1/picks/{cancelled_pick['id']}/cancel")
    staged_pick = await _ok(owner_client, "/api/v1/picks", pick_body, status=201)
    await _ok(owner_client, f"/api/v1/picks/{staged_pick['id']}/confirm", {"confirm_split": True})
    staged = await _ok(owner_client, f"/api/v1/picks/{staged_pick['id']}/complete")
    assert staged["status"] == "staged"
    open_pick = await _ok(owner_client, "/api/v1/picks", pick_body, status=201)
    picks = await _workspace_rows(owner_client, "picks")
    assert picks[cancelled_pick["id"]]["is_closed"] and picks[staged_pick["id"]]["is_closed"]
    assert not picks[open_pick["id"]]["is_closed"]
    assert picks[open_pick["id"]]["item_label"] == "WWS-KIT-SET — WWS dining set"
    assert (await query(owner_client, "picks"))["counts"] == {"active": 1, "archived": 2}

    # A cancelled delivery, then an open one that is delivered; both numbered by their invoice.
    payload = _delivery_payload_invoice(invoice_id, bedford_id)
    first = await _ok(owner_client, "/api/v1/deliveries", payload, status=201)
    await _ok(owner_client, f"/api/v1/deliveries/{first['id']}/cancel")
    second = await _ok(owner_client, "/api/v1/deliveries", payload, status=201)
    deliveries = await _workspace_rows(owner_client, "deliveries")
    assert deliveries[first["id"]]["is_closed"] and not deliveries[second["id"]]["is_closed"]
    assert deliveries[second["id"]]["source_number"] == second["invoice_number"] is not None
    # Labelled (and sorted by default) by delivery number, not the invoice number it also carries.
    assert label(WorkspaceDeliveryRow(**deliveries[second["id"]])) == second["delivery_number"]
    assert (await query(owner_client, "deliveries"))["counts"] == {"active": 1, "archived": 1}
    await _ok(owner_client, f"/api/v1/deliveries/{second['id']}/pack")
    await _ok(owner_client, f"/api/v1/deliveries/{second['id']}/complete")
    assert (await query(owner_client, "deliveries"))["counts"] == {"active": 0, "archived": 2}

    # Inbound orders: on the water and received; open purchase orders stay out.
    supplier_id = await _create_supplier(owner_client, "WWS Supplier")
    po_body = {
        "supplier_id": supplier_id,
        "lines": [{"sku_id": sku_id, "qty": 1, "factory_unit_amount": "100.00"}],
    }
    open_po = await _ok(owner_client, "/api/v1/purchase-orders", po_body, status=201)
    on_water = await _ok(owner_client, "/api/v1/purchase-orders", po_body, status=201)
    await _ok(owner_client, f"/api/v1/purchase-orders/{on_water['id']}/on-water")
    inbound = await _workspace_rows(owner_client, "inbound-orders")
    assert open_po["id"] not in inbound
    assert not inbound[on_water["id"]]["is_received"]
    assert [row["is_received"] for row in inbound.values() if row["status"] == "received"] == [True]

    # Read-only: every bulk action is refused before any record is touched.
    for resource in DERIVED:
        response = await owner_client.post(
            f"{PREFIX}/{resource}/preflight", json={"ids": [str(uuid.uuid4())], "action": "archive"}
        )
        assert response.status_code == 400, (resource, response.text)

    # No read gate beyond membership, as on the list endpoints: Books holds none of the warehouse
    # keys and Warehouse cannot see costs, yet each sees exactly what its list endpoint returns.
    for role in ("books", "warehouse"):
        await _relogin_owner(owner_client)
        email = f"wws-{role}@example.com"
        await create_test_staff(owner_client, email=email, role=role)
        await authenticate_as(owner_client, email)
        for resource, derived in DERIVED.items():
            listed = await _endpoint_rows(owner_client, resource)
            rows = await _workspace_rows(owner_client, resource)
            assert listed, resource
            assert {
                row_id: {key: value for key, value in row.items() if key not in derived}
                for row_id, row in rows.items()
            } == listed, (role, resource)
    await _relogin_owner(owner_client)


async def test_transfer_workspace_hides_line_cost_without_stock_cost_view(
    owner_client: AsyncClient,
) -> None:
    data = await _receive_qty_at_location(
        owner_client, owner_client, qty=1, location_name="Kramerville", our_ref="WWS-COST"
    )
    bedford_id = await _location_id_by_name(owner_client, "Bedfordview")
    payload = _draft_payload(data["location_id"], bedford_id, data["sku"]["id"], 1)
    draft = await _ok(owner_client, "/api/v1/transfers", payload, status=201)
    await _ok(owner_client, f"/api/v1/transfers/{draft['id']}/dispatch")

    async def costs() -> list[Optional[str]]:
        row = (await _workspace_rows(owner_client, "transfers"))[draft["id"]]
        return [line["unit_cost_zar"] for line in row["lines"]]

    shown = await costs()
    assert shown and all(cost is not None and float(cost) > 0 for cost in shown)
    await _create_warehouse(owner_client, owner_client)  # No stock.cost.view.
    assert await costs() == [None] * len(shown)
    await _relogin_owner(owner_client)


def test_non_kit_pick_label_names_its_lines() -> None:
    now = datetime.datetime.now(datetime.timezone.utc)

    def pick(*refs: str) -> WorkspacePickRow:
        return WorkspacePickRow(
            id=uuid.uuid4(),
            number="PCK-0009",
            source_type="till",
            source_id=None,
            kit_sku_id=None,
            kit_sku_our_ref=None,
            kit_sku_name=None,
            kit_qty=None,
            status="draft",
            staging_location_id=None,
            customer_id=None,
            customer_name=None,
            invoice_id=None,
            needs_confirm=False,
            lines=[
                PickLineResponse(
                    sku_id=uuid.uuid4(),
                    sku_our_ref=ref,
                    sku_name=f"{ref} name",
                    qty_needed=1,
                    qty_allocated=1,
                    qty_short=0,
                )
                for ref in refs
            ],
            created_at=now,
            updated_at=now,
        )

    assert pick("SOFA").item_label == "SOFA — SOFA name"
    assert pick("TABLE", "CHAIR").item_label == "CHAIR — CHAIR name +1 more"
    assert pick().item_label == "PCK-0009"
