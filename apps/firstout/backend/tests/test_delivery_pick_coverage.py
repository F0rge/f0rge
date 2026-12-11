"""Outbound delivery uses the stock that actually reached staging."""

from __future__ import annotations

import uuid
from typing import Optional

import pytest
from httpx import AsyncClient
from sqlalchemy import select
from sqlalchemy.ext.asyncio import AsyncSession

from app.crud.delivery import DeliveryCRUD
from app.models.delivery import Delivery, DeliveryLine, DeliveryStatus
from app.models.journal import JournalDocumentType, JournalEntry
from app.models.ops_commerce_fulfillment_event import OpsCommerceFulfillmentEvent
from app.models.ops_commerce_order import OpsCommerceOrder
from app.models.pick import Pick, PickStatus
from app.models.tax_invoice import InvoiceLine
from f0rge_db.organisation import tenant_id_ctx
from tests.test_laybys import _layby_payload
from tests.test_picks import _kit, _on_hand_or_zero
from tests.test_purchase_orders import _location_id_by_name
from tests.test_quotes import _named_customer
from tests.test_sku_bom import _sku


async def _request(client, url, payload=None, *, method="POST", status=200):
    response = await client.request(method, f"/api/v1{url}", json=payload)
    assert response.status_code == status, response.text
    return response.json()


async def _source(client, kind, showroom, parent, ordinary):
    customer = await _named_customer(client, "Synthetic delivery buyer")
    lines = [{"sku_id": sku, "qty": 1} for sku in (parent, ordinary)]
    if kind == "layby":
        payload = _layby_payload(customer, showroom, parent, hold_stock=False)
        return await _request(client, "/laybys", {**payload, "lines": lines}, status=201)
    if kind == "sales_order":
        quote = await _request(
            client, "/quotes", {"customer_id": customer, "lines": lines}, status=201
        )
        return await _request(
            client,
            f"/quotes/{quote['id']}/accept",
            {
                "location_id": showroom,
                "hold_stock": False,
                "deposit": {"amount": "100.00", "tender": "cash"},
            },
        )
    return await _request(
        client,
        "/invoices",
        {
            "customer_id": customer,
            "issue_date": "2026-09-01",
            "payment": {"tender": "cash", "paid_on": "2026-09-01"},
            "lines": [{**line, "description": "Synthetic delivery line"} for line in lines],
        },
        status=201,
    )


@pytest.mark.parametrize(
    ("source_type", "legacy"),
    [
        ("layby", None),
        ("sales_order", None),
        ("invoice", None),
        ("layby", DeliveryStatus.DRAFT),
        ("sales_order", DeliveryStatus.PACKED),
        ("invoice", DeliveryStatus.PACKED),
        ("invoice", DeliveryStatus.LOADED),
        ("layby", DeliveryStatus.LOADED),
        ("sales_order", DeliveryStatus.LOADED),
    ],
)
async def test_delivery_waits_for_cancelled_split_pick_retry(
    owner_client: AsyncClient,
    async_db: AsyncSession,
    source_type: str,
    legacy: Optional[DeliveryStatus],
) -> None:
    showroom = await _location_id_by_name(owner_client, "Bedfordview")
    warehouse = await _location_id_by_name(owner_client, "Kramerville")
    staging = (
        await _request(
            owner_client,
            "/locations",
            {
                "name": "Synthetic delivery staging",
                "type": "warehouse",
            },
            status=201,
        )
    )["id"]
    kit = await _kit(
        owner_client, "DELIVERY-PICK", table_location_id=warehouse, chair_location_id=showroom
    )
    ordinary = await _sku(owner_client, "DELIVERY-LAMP", retail_ex_vat="100.00")
    source = await _source(owner_client, source_type, showroom, kit["parent"]["id"], ordinary["id"])
    payload = {
        "source_type": source_type,
        f"{source_type}_id": source["id"],
        "location_id": staging,
    }
    wrong_location = (
        source_type == "invoice"
        and legacy == DeliveryStatus.PACKED
        or (source_type != "layby" and legacy == DeliveryStatus.LOADED)
    )
    legacy_payload = {**payload, "location_id": showroom} if wrong_location else payload
    delivery = (
        await _request(owner_client, "/deliveries", legacy_payload, status=201) if legacy else None
    )
    storefront = source_type == "sales_order" and legacy == DeliveryStatus.LOADED
    handoff_id = None
    if delivery and storefront:
        payment_journal = await async_db.scalar(
            select(JournalEntry.id).where(JournalEntry.document_type == JournalDocumentType.PAYMENT)
        )
        team_id = tenant_id_ctx.get()
        assert payment_journal is not None and team_id is not None
        handoff = OpsCommerceOrder(
            company_id=team_id,
            channel="storefront",
            external_order_id="delivery-recovery-order",
            external_payment_id="delivery-recovery-payment",
            gateway_provider="paystack",
            gateway_reference="delivery-recovery-payment",
            currency_code="ZAR",
            captured_amount_minor=10000,
            payload_sha256="0" * 64,
            payload={"fulfillment": {"type": "delivery"}},
            correlation_id="delivery-recovery",
            status="imported",
            sales_order_id=uuid.UUID(source["id"]),
            payment_journal_id=payment_journal,
        )
        async_db.add(handoff)
        await async_db.flush()
        handoff_id = handoff.id
        await async_db.commit()
        await _request(owner_client, f"/deliveries/{delivery['id']}/pack")
        await _request(owner_client, f"/deliveries/{delivery['id']}/load")
    elif delivery and legacy in (DeliveryStatus.PACKED, DeliveryStatus.LOADED):
        persisted_delivery = await async_db.get(Delivery, uuid.UUID(delivery["id"]))
        assert persisted_delivery is not None
        persisted_delivery.status = legacy
        await async_db.commit()

    async def storefront_statuses():
        assert handoff_id is not None
        return (
            await async_db.scalars(
                select(OpsCommerceFulfillmentEvent.status)
                .where(OpsCommerceFulfillmentEvent.handoff_id == handoff_id)
                .order_by(OpsCommerceFulfillmentEvent.revision)
            )
        ).all()

    pick_key = (
        {
            "sales_order_line_id": next(
                line["id"] for line in source["lines"] if line["sku_id"] == kit["parent"]["id"]
            )
        }
        if source_type == "sales_order"
        else {f"{source_type}_id": source["id"]}
    )
    pick = await _request(owner_client, "/picks", pick_key, status=201)
    pick_url = f"/picks/{pick['id']}"
    await _request(owner_client, f"{pick_url}/confirm", {"confirm_split": True})
    await _request(owner_client, f"{pick_url}/complete", {"staging_location_id": staging})

    async def transfers():
        rows = await _request(owner_client, "/transfers", method="GET")
        return [row for row in rows if row["pick_id"] == pick["id"]]

    async def receive(transfer):
        await _request(
            owner_client,
            f"/transfers/{transfer['id']}/receive",
            {
                "lines": [
                    {"line_id": line["id"], "qty_received": line["qty_dispatched"]}
                    for line in transfer["lines"]
                ],
            },
        )

    dispatched = {row["from_location_id"]: row for row in await transfers()}
    await _request(owner_client, f"/transfers/{dispatched[showroom]['id']}/cancel")
    await receive(dispatched[warehouse])

    if legacy:
        # Reproduce the old false-ready pick behind an already-created delivery.
        persisted_pick = await async_db.get(Pick, uuid.UUID(pick["id"]))
        assert persisted_pick is not None
        persisted_pick.status = PickStatus.STAGED
        await async_db.commit()

    if delivery:
        delivery_url = f"/deliveries/{delivery['id']}"
        actions = {
            DeliveryStatus.DRAFT: ["pack"],
            DeliveryStatus.PACKED: ["load", "complete"],
            DeliveryStatus.LOADED: ["complete"],
        }[legacy]
        for action in actions:
            denied = await _request(owner_client, f"{delivery_url}/{action}", status=409)
            assert "staging" in denied["detail"].lower()
        unchanged = await _request(owner_client, delivery_url, method="GET")
        assert unchanged["status"] == legacy.value
        if legacy == DeliveryStatus.LOADED:
            await _request(owner_client, f"{delivery_url}/cancel", status=409)
    else:
        denied = await _request(owner_client, "/deliveries", payload, status=409)
        assert "staging" in denied["detail"].lower()

    assert await _on_hand_or_zero(owner_client, kit["chairs"]["id"], showroom) == 4
    await _request(owner_client, f"{pick_url}/complete", {})
    pending = [row for row in await transfers() if row["status"] == "in_transit"]
    assert len(pending) == 1
    await receive(pending[0])

    if wrong_location:
        denied = await _request(owner_client, f"{delivery_url}/complete", status=409)
        assert denied["detail"]["code"] == "delivery_rebooking_required"
        assert "Synthetic delivery staging" in denied["detail"]["message"]
        await _request(owner_client, "/deliveries", payload, status=409)
        cancelled = await _request(owner_client, f"{delivery_url}/cancel")
        assert cancelled["status"] == "cancelled"
        delivery = await _request(owner_client, "/deliveries", payload, status=201)
        if storefront:
            assert await storefront_statuses() == ["ready_for_delivery", "out_for_delivery"]
    elif delivery and legacy == DeliveryStatus.LOADED:
        await _request(owner_client, f"{delivery_url}/cancel", status=409)

    if delivery is None:
        deliveries = (await _request(owner_client, "/deliveries", method="GET"))["items"]
        delivery = next(row for row in deliveries if row[f"{source_type}_id"] == source["id"])
    delivery_url = f"/deliveries/{delivery['id']}"
    ready = await _request(owner_client, delivery_url, method="GET")
    assert ready["location_id"] == staging
    assert ordinary["id"] in {line["sku_id"] for line in ready["lines"]}
    if ready["status"] == "draft":
        await _request(owner_client, f"{delivery_url}/pack")
    if ready["status"] != "loaded":
        await _request(owner_client, f"{delivery_url}/load")
    if storefront:
        assert await storefront_statuses() == ["ready_for_delivery", "out_for_delivery"]
    if source_type == "invoice" and legacy is None:
        # A later return changes the outstanding invoice, not the contents as loaded.
        ordinary_line = next(line for line in source["lines"] if line["sku_id"] == ordinary["id"])
        returned = await _request(
            owner_client,
            "/returns",
            {
                "invoice_id": source["id"],
                "location_id": staging,
                "reason": "damaged",
                "disposition": "write_off",
                "lines": [{"invoice_line_id": ordinary_line["id"], "qty": 1}],
            },
            status=201,
        )
        await _request(owner_client, f"/returns/{returned['id']}/complete")
        await _request(owner_client, f"{delivery_url}/cancel", status=409)
        assert (await _request(owner_client, delivery_url, method="GET"))["status"] == "loaded"
        return
    delivered = await _request(owner_client, f"{delivery_url}/complete")
    assert delivered["status"] == "delivered"
    if storefront:
        assert await storefront_statuses() == [
            "ready_for_delivery",
            "out_for_delivery",
            "delivered",
        ]


@pytest.mark.parametrize(
    "legacy_status", [None, DeliveryStatus.DRAFT, DeliveryStatus.PACKED, DeliveryStatus.LOADED]
)
async def test_first_pick_does_not_replace_other_lines_for_the_same_kit_sku(
    owner_client: AsyncClient, async_db: AsyncSession, legacy_status: Optional[DeliveryStatus]
) -> None:
    showroom = await _location_id_by_name(owner_client, "Bedfordview")
    kit = await _kit(
        owner_client,
        "REPEATED-DELIVERY-KIT",
        table_location_id=showroom,
        table_qty=3,
        chair_location_id=showroom,
        chair_qty=12,
    )
    parent_id = kit["parent"]["id"]
    customer = await _named_customer(owner_client, "Synthetic repeated kit buyer")
    quote = await _request(
        owner_client,
        "/quotes",
        {
            "customer_id": customer,
            "lines": [{"sku_id": parent_id, "qty": 1}, {"sku_id": parent_id, "qty": 2}],
        },
        status=201,
    )
    order = await _request(
        owner_client,
        f"/quotes/{quote['id']}/accept",
        {
            "location_id": showroom,
            "hold_stock": False,
        },
    )
    assert len(order["lines"]) == 2
    pick = await _request(
        owner_client, "/picks", {"sales_order_line_id": order["lines"][0]["id"]}, status=201
    )
    pick_url = f"/picks/{pick['id']}"
    await _request(owner_client, f"{pick_url}/confirm", {"confirm_split": True})
    await _request(owner_client, f"{pick_url}/complete", {"staging_location_id": showroom})
    listing = (await _request(owner_client, "/deliveries", method="GET"))["items"]
    delivery = next(row for row in listing if row["sales_order_id"] == order["id"])
    detail = await _request(owner_client, f"/deliveries/{delivery['id']}", method="GET")
    assert [(line["sku_id"], line["qty"]) for line in detail["lines"]] == [
        (parent_id, 1),
        (parent_id, 2),
    ]
    if legacy_status is not None:
        previous = await DeliveryCRUD(async_db).get_by_id(uuid.UUID(delivery["id"]))
        assert previous is not None
        previous.status = legacy_status
        previous.lines = [
            DeliveryLine(sku_id=uuid.UUID(kit["table"]["id"]), description="Table", qty=1),
            DeliveryLine(sku_id=uuid.UUID(kit["chairs"]["id"]), description="Chair", qty=4),
        ]
        await async_db.commit()
        action = "pack" if legacy_status == DeliveryStatus.DRAFT else "complete"
        refused = await _request(owner_client, f"/deliveries/{delivery['id']}/{action}", status=409)
        assert refused["detail"]["code"] == "delivery_rebooking_required"
        assert "quantities" in refused["detail"]["message"]
        cancelled = await _request(owner_client, f"/deliveries/{delivery['id']}/cancel")
        assert cancelled["status"] == "cancelled"
        delivery = await _request(
            owner_client,
            "/deliveries",
            {
                "source_type": "sales_order",
                "sales_order_id": order["id"],
                "location_id": showroom,
            },
            status=201,
        )
    await _request(owner_client, f"/deliveries/{delivery['id']}/pack")


async def test_single_sold_kit_delivery_retains_its_component_snapshot(
    owner_client: AsyncClient, async_db: AsyncSession
) -> None:
    showroom = await _location_id_by_name(owner_client, "Bedfordview")
    warehouse = await _location_id_by_name(owner_client, "Kramerville")
    kit = await _kit(
        owner_client,
        "SNAPSHOT-DELIVERY-KIT",
        table_location_id=warehouse,
        chair_location_id=warehouse,
    )
    parent_id = kit["parent"]["id"]
    pick = await _request(owner_client, "/picks", {"sku_id": parent_id, "qty": 1}, status=201)
    pick_url = f"/picks/{pick['id']}"
    await _request(owner_client, f"{pick_url}/confirm", {})
    await _request(owner_client, f"{pick_url}/complete", {"staging_location_id": warehouse})
    sale = await _request(
        owner_client,
        "/till/sales",
        {
            "location_id": showroom,
            "tender": "cash",
            "pick_id": pick["id"],
            "lines": [{"sku_id": parent_id, "qty": 1}],
        },
        status=201,
    )
    invoice_id = sale["invoice_id"]
    invoice_line = await async_db.scalar(
        select(InvoiceLine).where(InvoiceLine.invoice_id == uuid.UUID(invoice_id))
    )
    assert invoice_line is not None
    snapshot = invoice_line.kit_fulfillment
    assert snapshot is not None and snapshot["pick_id"] == pick["id"]
    delivery = next(
        row
        for row in (await _request(owner_client, "/deliveries", method="GET"))["items"]
        if row["invoice_id"] == invoice_id
    )
    packed = await _request(owner_client, f"/deliveries/{delivery['id']}/pack")
    assert {line["sku_id"]: line["qty"] for line in packed["lines"]} == {
        kit["table"]["id"]: 1,
        kit["chairs"]["id"]: 4,
    }
    await async_db.refresh(invoice_line)
    assert invoice_line.kit_fulfillment == snapshot
