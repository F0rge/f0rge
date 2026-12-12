"""Paid Storefront imports must remain idempotent and ledger-safe."""

from __future__ import annotations

from tests.conftest import authenticate_as

from datetime import datetime, timedelta, timezone
from decimal import Decimal
from uuid import UUID

import pytest
import pytest_asyncio
from httpx import AsyncClient
from sqlalchemy import func, select
from sqlalchemy.ext.asyncio import AsyncSession

from app.config import settings
from tests.conftest import independent_request_sessions
from app.models.inventory import LocationStock
from app.models.location_bin import BinStock
from app.models.delivery import DeliveryStatus
from app.models.journal import JournalEntry, JournalLine
from app.models.ops_commerce_acknowledgement import OpsCommerceAcknowledgement
from app.models.ops_commerce_fulfillment_event import OpsCommerceFulfillmentEvent
from app.models.ops_commerce_order import OpsCommerceOrder
from app.models.ops_commerce_refund import OpsCommerceRefund, OpsCommerceRefundEvent
from app.models.sales_order import SalesOrder, SalesOrderLine, SalesOrderPayment, SalesOrderStatus
from app.models.sku import Sku
from app.models.tax_invoice import TaxInvoice
from app.models.unit_cost_audit import UnitCostAudit
from app.models.account import Account
from app.models.customer import Customer
from app.models.team import Team
from app.models.user import User
from app.services.storefront_fulfillment import StorefrontFulfillmentService


@pytest_asyncio.fixture
async def ops_headers(
    monkeypatch: pytest.MonkeyPatch,
    async_db: AsyncSession,
) -> dict[str, str]:
    company_id = await async_db.scalar(select(Team.id))
    assert company_id is not None
    monkeypatch.setattr(settings, "ops_commerce_company_id", str(company_id), raising=False)
    monkeypatch.setattr(settings, "ops_commerce_token", "storefront-test-token", raising=False)
    monkeypatch.setattr(settings, "ops_commerce_allowed_host", "test", raising=False)
    return {
        "Authorization": "Bearer storefront-test-token",
        "X-Ops-Company-ID": str(company_id),
    }


async def _paid_order_payload(
    owner_client: AsyncClient, *, fixture_tag: str = "748"
) -> tuple[dict[str, object], str]:
    fixture_name = "Storefront chair" if fixture_tag == "748" else f"Storefront chair {fixture_tag}"
    locations = await owner_client.get("/api/v1/locations")
    location_id = next(row["id"] for row in locations.json() if row["name"] == "Kramerville")
    created = await owner_client.post(
        "/api/v1/skus",
        json={
            "our_ref": f"STOREFRONT-CHAIR-{fixture_tag}",
            "our_barcode": f"STOREFRONT-CHAIR-{fixture_tag}-BAR",
            "name": fixture_name,
            "design": fixture_name,
            "fabric": "Oak",
            "opening_location_id": location_id,
            "opening_qty": 2,
            "opening_unit_cost_zar": "100.00",
        },
    )
    assert created.status_code == 201
    sku_id = created.json()["id"]
    assert (
        await owner_client.patch(
            f"/api/v1/skus/{sku_id}",
            json={"retail_inc_vat": "1150.00"},
        )
    ).status_code == 200
    return (
        {
            "company_id": "00000000-0000-0000-0000-000000000001",
            "channel": "storefront",
            "external_order_id": f"order-{fixture_tag}-001",
            "external_payment_id": f"payment-{fixture_tag}-001",
            "correlation_id": f"storefront:order-{fixture_tag}-001",
            "currency_code": "ZAR",
            "customer": {
                "external_id": f"customer-{fixture_tag}-001",
                "name": "Ada Storefront"
                if fixture_tag == "748"
                else f"Ada Storefront {fixture_tag}",
                "email": (
                    "ada-storefront@example.com"
                    if fixture_tag == "748"
                    else f"ada-storefront-{fixture_tag}@example.com"
                ),
                "phone": "+27110000001",
                "billing_address": "1 Main Street, Johannesburg, 2000",
            },
            "fulfillment": {
                "type": "delivery",
                "reference": f"delivery-{fixture_tag}-001",
                "recipient": "Ada Storefront"
                if fixture_tag == "748"
                else f"Ada Storefront {fixture_tag}",
                "address": {
                    "address_1": "1 Main Street",
                    "address_2": "Apt 2",
                    "city": "Johannesburg",
                    "province": "Gauteng",
                    "postal_code": "2000",
                    "country_code": "za",
                },
                "fee_ex_minor_zar": 0,
                "fee_vat_minor_zar": 0,
                "fee_total_minor_zar": 0,
            },
            "lines": [
                {
                    "external_line_id": "line-1",
                    "source_sku_id": sku_id,
                    "sku": f"STOREFRONT-CHAIR-{fixture_tag}",
                    "title": fixture_name,
                    "quantity": 1,
                    "unit_ex_minor_zar": 100000,
                    "ex_minor_zar": 100000,
                    "vat_minor_zar": 15000,
                    "total_minor_zar": 115000,
                }
            ],
            "totals": {
                "subtotal_ex_minor_zar": 100000,
                "tax_minor_zar": 15000,
                "delivery_ex_minor_zar": 0,
                "delivery_tax_minor_zar": 0,
                "delivery_total_minor_zar": 0,
                "total_minor_zar": 115000,
            },
            "payment": {
                "provider": "pp_paystack_checkout",
                "reference": f"gateway-ref-{fixture_tag}-001",
                "captured_at": "2026-09-28T18:00:00Z",
                "amount_minor_zar": 115000,
                "currency_code": "ZAR",
            },
        },
        sku_id,
    )


@pytest.mark.asyncio
async def test_mixed_paid_order_imports_awaiting_stock_without_minting_mto_inventory(
    owner_client: AsyncClient,
    async_db: AsyncSession,
    ops_headers: dict[str, str],
) -> None:
    payload, stocked_sku_id = await _paid_order_payload(owner_client)
    payload["company_id"] = ops_headers["X-Ops-Company-ID"]
    created = await owner_client.post(
        "/api/v1/skus",
        json={
            "our_ref": "STOREFRONT-MTO-752",
            "our_barcode": "STOREFRONT-MTO-752-BAR",
            "name": "Made-to-order sofa",
            "design": "Made-to-order sofa",
            "fabric": "Linen",
        },
    )
    assert created.status_code == 201
    mto_sku_id = created.json()["id"]
    now = datetime.now(timezone.utc)
    offer = await owner_client.patch(
        f"/api/v1/skus/{mto_sku_id}",
        json={
            "retail_inc_vat": "1150.00",
            "made_to_order_capacity": 3,
            "made_to_order_lead_time_min_days": 28,
            "made_to_order_lead_time_max_days": 42,
            "made_to_order_expires_at": (now + timedelta(days=7)).isoformat(),
        },
    )
    assert offer.status_code == 200
    accepted_from = (now + timedelta(days=28)).date().isoformat()
    accepted_by = (now + timedelta(days=42)).date().isoformat()
    mto_promise = {
        "kind": "made_to_order",
        "offer_id": offer.json()["made_to_order_offer_id"],
        "min_lead_time_days": 28,
        "max_lead_time_days": 42,
        "estimated_from": accepted_from,
        "estimated_by": accepted_by,
        "expires_at": offer.json()["made_to_order_expires_at"],
    }
    lines = payload["lines"]
    assert isinstance(lines, list)
    lines[0]["fulfillment_promise"] = {
        "kind": "stocked",
        "estimated_from": now.date().isoformat(),
        "estimated_by": now.date().isoformat(),
    }
    lines.append(
        {
            "external_line_id": "line-mto",
            "source_sku_id": mto_sku_id,
            "sku": "STOREFRONT-MTO-752",
            "title": "Made-to-order sofa",
            "quantity": 1,
            "unit_ex_minor_zar": 100000,
            "ex_minor_zar": 100000,
            "vat_minor_zar": 15000,
            "total_minor_zar": 115000,
            "fulfillment_promise": mto_promise,
        }
    )
    payload["fulfillment_promise"] = {
        "version": 1,
        "kind": "mixed",
        "accepted_at": now.isoformat(),
        "estimated_from": accepted_from,
        "estimated_by": accepted_by,
    }
    totals = payload["totals"]
    assert isinstance(totals, dict)
    totals["subtotal_ex_minor_zar"] = 200000
    totals["tax_minor_zar"] = 30000
    totals["total_minor_zar"] = 230000
    payment = payload["payment"]
    assert isinstance(payment, dict)
    payment["amount_minor_zar"] = 230000

    missing_summary = {**payload, "fulfillment_promise": None}
    rejected = await owner_client.post(
        "/api/v1/ops-commerce/v1/orders", json=missing_summary, headers=ops_headers
    )
    assert rejected.status_code == 422

    response = await owner_client.post(
        "/api/v1/ops-commerce/v1/orders", json=payload, headers=ops_headers
    )
    assert response.status_code == 201
    assert response.json()["status"] == "imported"
    order = await async_db.get(SalesOrder, UUID(response.json()["sales_order_id"]))
    assert order is not None
    assert order.status == SalesOrderStatus.AWAITING_STOCK
    assert order.awaiting_stock is True
    assert order.fulfillment_promise["estimated_by"] == accepted_by
    assert await async_db.scalar(select(func.count()).select_from(TaxInvoice)) == 0
    assert await async_db.scalar(select(func.count()).select_from(OpsCommerceAcknowledgement)) == 2
    stocked = await async_db.scalar(
        select(LocationStock).where(LocationStock.sku_id == UUID(stocked_sku_id))
    )
    assert stocked is not None and stocked.on_hand == 1
    assert (
        await async_db.scalar(
            select(func.count())
            .select_from(LocationStock)
            .where(LocationStock.sku_id == UUID(mto_sku_id))
        )
        == 0
    )
    duplicate = await owner_client.post(
        "/api/v1/ops-commerce/v1/orders", json=payload, headers=ops_headers
    )
    assert duplicate.status_code == 200
    assert duplicate.json()["id"] == response.json()["id"]
    assert await async_db.scalar(select(func.count()).select_from(OpsCommerceAcknowledgement)) == 2


@pytest.mark.asyncio
async def test_paid_handoff_posts_external_tender_once_and_acknowledges_stock_after_invoice(
    owner_client: AsyncClient,
    async_db: AsyncSession,
    ops_headers: dict[str, str],
) -> None:
    payload, sku_id = await _paid_order_payload(owner_client)
    # Bind the body to this isolated operational instance.
    payload["company_id"] = ops_headers["X-Ops-Company-ID"]

    first = await owner_client.post(
        "/api/v1/ops-commerce/v1/orders", json=payload, headers=ops_headers
    )
    assert first.status_code == 201
    imported = first.json()
    assert imported["status"] == "imported"
    handoff_id = imported["id"]

    duplicate = await owner_client.post(
        "/api/v1/ops-commerce/v1/orders", json=payload, headers=ops_headers
    )
    assert duplicate.status_code == 200
    assert duplicate.json()["id"] == handoff_id

    changed = {
        **payload,
        "customer": {**payload["customer"], "phone": "+27119999999"},
        "payment": {**payload["payment"], "reference": "mutated-gateway-reference"},
    }
    conflict = await owner_client.post(
        "/api/v1/ops-commerce/v1/orders", json=changed, headers=ops_headers
    )
    assert conflict.status_code == 409
    accepted = await async_db.scalar(
        select(OpsCommerceOrder).where(OpsCommerceOrder.external_order_id == "order-748-001")
    )
    assert accepted is not None and accepted.gateway_reference == "gateway-ref-748-001"

    assert await async_db.scalar(select(func.count()).select_from(SalesOrder)) == 1
    assert await async_db.scalar(select(func.count()).select_from(TaxInvoice)) == 1
    assert await async_db.scalar(select(func.count()).select_from(SalesOrderPayment)) == 0
    assert (
        await async_db.scalar(
            select(func.count())
            .select_from(Customer)
            .where(Customer.email == "ada-storefront@example.com")
        )
        == 1
    )
    assert await async_db.scalar(select(func.count()).select_from(OpsCommerceAcknowledgement)) == 1
    storefront_audit = await async_db.scalar(
        select(UnitCostAudit).where(UnitCostAudit.source == "storefront")
    )
    assert storefront_audit is not None
    assert storefront_audit.changed_by_user_id is not None
    actor = await async_db.get(User, storefront_audit.changed_by_user_id)
    assert actor is not None and actor.email == "storefront-integration@system.example.com"
    assert actor.is_disabled is True and actor.role == "system"
    from app.services.auth import hash_password

    actor.password_hash = hash_password("known-test-password")
    await async_db.flush()
    rejected_login = await owner_client.post(
        "/api/v1/auth/login",
        json={"email": actor.email, "password": "known-test-password"},
    )
    assert rejected_login.status_code == 400
    from app.services.auth import JWT_COOKIE_NAME
    from tests.conftest import legacy_staff_token

    owner_client.cookies.clear()
    owner_client.headers.pop("Authorization", None)
    actor_token = legacy_staff_token(actor.id, token_version=actor.token_version)
    actor_session = await owner_client.get(
        "/api/v1/auth/me", cookies={JWT_COOKIE_NAME: actor_token}
    )
    assert actor_session.status_code == 401
    assert (
        await async_db.scalar(
            select(func.count())
            .select_from(User)
            .where(User.email == "storefront-integration@system.example.com")
        )
        == 1
    )

    stock = await async_db.scalar(select(LocationStock).where(LocationStock.sku_id == UUID(sku_id)))
    assert stock is not None and stock.on_hand == 1

    imported_payment = await async_db.scalar(
        select(JournalEntry).where(JournalEntry.id == UUID(imported["payment_journal_id"]))
    )
    assert imported_payment is not None
    assert imported_payment.source == "storefront"
    lines = (
        (
            await async_db.execute(
                select(JournalLine).where(JournalLine.entry_id == imported_payment.id)
            )
        )
        .scalars()
        .all()
    )
    balances = {
        account.code: (line.debit_zar, line.credit_zar)
        for line in lines
        for account in [await async_db.get(Account, line.account_id)]
    }
    assert balances["1150"] == (Decimal("1150.00"), Decimal("0.00"))
    assert balances["2300"] == (Decimal("0.00"), Decimal("1150.00"))

    sku = await async_db.get(Sku, UUID(sku_id))
    assert sku is not None
    sku.storefront_published = True
    await async_db.flush()

    published = await owner_client.get(
        "/api/v1/ops-commerce/v1/products",
        headers=ops_headers,
    )
    assert published.status_code == 200
    assert published.json()["products"][0]["available_quantity"] == 1
    assert published.json()["products"][0]["acknowledged_commitment_ids"] == [
        "storefront:order-748-001:line-1"
    ]


@pytest.mark.asyncio
async def test_paid_handoff_stock_conflict_is_durable_and_retry_acknowledges_only_after_commit(
    owner_client: AsyncClient,
    async_db: AsyncSession,
    ops_headers: dict[str, str],
) -> None:
    payload, sku_id = await _paid_order_payload(owner_client)
    payload["company_id"] = ops_headers["X-Ops-Company-ID"]
    await async_db.execute(
        LocationStock.__table__.update()
        .where(LocationStock.sku_id == UUID(sku_id))
        .values(on_hand=0)
    )
    await async_db.execute(
        BinStock.__table__.update().where(BinStock.sku_id == UUID(sku_id)).values(on_hand=0)
    )

    response = await owner_client.post(
        "/api/v1/ops-commerce/v1/orders", json=payload, headers=ops_headers
    )
    assert response.status_code == 202
    handoff = response.json()
    assert handoff["status"] == "stock_conflict"
    assert await async_db.scalar(select(func.count()).select_from(OpsCommerceAcknowledgement)) == 0
    assert await async_db.scalar(select(func.count()).select_from(TaxInvoice)) == 0
    assert await async_db.scalar(select(func.count()).select_from(SalesOrderPayment)) == 0

    # The import invoices this order; staff invoicing it now would break every retry.
    sales_order_id = await async_db.scalar(
        select(OpsCommerceOrder.sales_order_id).where(OpsCommerceOrder.id == UUID(handoff["id"]))
    )
    order_detail = await owner_client.get(f"/api/v1/orders/{sales_order_id}")
    assert order_detail.json()["storefront_handoff_status"] == "stock_conflict"
    manual = await owner_client.post(f"/api/v1/orders/{sales_order_id}/invoice")
    assert manual.status_code == 409
    assert manual.json()["detail"] == (
        "This storefront order is invoiced by its import, which is stock conflict. "
        "Retry the import instead."
    )
    assert await async_db.scalar(select(func.count()).select_from(TaxInvoice)) == 0

    await async_db.execute(
        LocationStock.__table__.update()
        .where(LocationStock.sku_id == UUID(sku_id))
        .values(on_hand=1)
    )
    await async_db.execute(
        BinStock.__table__.update().where(BinStock.sku_id == UUID(sku_id)).values(on_hand=1)
    )
    retried = await owner_client.post(f"/api/v1/storefront/orders/{handoff['id']}/retry")
    assert retried.status_code == 200
    assert retried.json()["status"] == "imported"
    assert await async_db.scalar(select(func.count()).select_from(TaxInvoice)) == 1
    assert await async_db.scalar(select(func.count()).select_from(OpsCommerceAcknowledgement)) == 1
    stock = await async_db.scalar(select(LocationStock).where(LocationStock.sku_id == UUID(sku_id)))
    assert stock is not None and stock.on_hand == 0

    imported_detail = await owner_client.get(f"/api/v1/orders/{sales_order_id}")
    assert imported_detail.json()["storefront_handoff_status"] == "imported"

    repeated = await owner_client.post(f"/api/v1/storefront/orders/{handoff['id']}/retry")
    assert repeated.status_code == 200
    assert repeated.json()["status"] == "imported"
    assert await async_db.scalar(select(func.count()).select_from(TaxInvoice)) == 1
    assert await async_db.scalar(select(func.count()).select_from(OpsCommerceAcknowledgement)) == 1


@pytest.mark.asyncio
async def test_paid_handoff_machine_and_staff_routes_enforce_their_own_permissions(
    owner_client: AsyncClient,
    async_client: AsyncClient,
    async_db: AsyncSession,
    ops_headers: dict[str, str],
) -> None:
    payload, _ = await _paid_order_payload(owner_client)
    payload["company_id"] = ops_headers["X-Ops-Company-ID"]
    route = "/api/v1/ops-commerce/v1/orders"

    wrong_token = await owner_client.post(
        route,
        json=payload,
        headers={**ops_headers, "Authorization": "Bearer wrong-instance-token"},
    )
    assert wrong_token.status_code == 401
    wrong_host = await owner_client.post(
        route,
        json=payload,
        headers={**ops_headers, "Host": "another-instance.test"},
    )
    assert wrong_host.status_code == 403
    wrong_header_company = await owner_client.post(
        route,
        json=payload,
        headers={**ops_headers, "X-Ops-Company-ID": str(UUID(int=1))},
    )
    assert wrong_header_company.status_code == 403
    wrong_body_company = await owner_client.post(
        route,
        json={**payload, "company_id": str(UUID(int=2))},
        headers=ops_headers,
    )
    assert wrong_body_company.status_code == 403
    assert await async_db.scalar(select(func.count()).select_from(OpsCommerceOrder)) == 0
    assert await async_db.scalar(select(func.count()).select_from(SalesOrder)) == 0
    assert await async_db.scalar(select(func.count()).select_from(TaxInvoice)) == 0

    await async_client.post("/api/v1/auth/logout")
    async_client.headers.pop("Authorization", None)
    unauthenticated = await async_client.get("/api/v1/storefront/orders")
    assert unauthenticated.status_code == 401
    books_login = await authenticate_as(async_client, "books@example.com")
    assert books_login.status_code == 200
    refund_read = await async_client.get("/api/v1/storefront/orders")
    assert refund_read.status_code == 200
    forbidden_retry = await async_client.post(
        "/api/v1/storefront/orders/00000000-0000-4000-8000-000000000001/retry"
    )
    assert forbidden_retry.status_code == 403


@pytest.mark.asyncio
async def test_collection_status_is_staff_mutable_idempotent_and_acknowledged_per_company(
    owner_client: AsyncClient,
    async_client: AsyncClient,
    async_db: AsyncSession,
    ops_headers: dict[str, str],
) -> None:
    payload, _ = await _paid_order_payload(owner_client)
    payload["company_id"] = ops_headers["X-Ops-Company-ID"]
    payload["fulfillment"]["type"] = "collection"
    payload["fulfillment_promise"] = {
        "version": 1,
        "kind": "made_to_order",
        "accepted_at": "2026-09-29T10:00:00Z",
        "estimated_from": "2026-10-13",
        "estimated_by": "2026-10-27",
    }
    payload["lines"][0]["fulfillment_promise"] = {
        "kind": "made_to_order",
        "offer_id": "b45f57d9-e635-4686-8efb-29088c544c3e",
        "min_lead_time_days": 14,
        "max_lead_time_days": 28,
        "estimated_from": "2026-10-13",
        "estimated_by": "2026-10-27",
        "expires_at": "2026-10-01T00:00:00Z",
    }
    created = await owner_client.post(
        "/api/v1/ops-commerce/v1/orders", json=payload, headers=ops_headers
    )
    assert created.status_code == 201
    handoff = created.json()
    assert handoff["fulfillment_status"] == "confirmed"
    assert handoff["fulfillment_promise"] == payload["fulfillment_promise"]
    order = await async_db.scalar(
        select(SalesOrder).where(SalesOrder.fulfillment_promise.is_not(None))
    )
    assert order is not None and order.fulfillment_promise == payload["fulfillment_promise"]
    line = await async_db.scalar(
        select(SalesOrderLine).where(SalesOrderLine.sales_order_id == order.id)
    )
    assert (
        line is not None and line.fulfillment_promise == payload["lines"][0]["fulfillment_promise"]
    )

    status_url = f"/api/v1/storefront/orders/{handoff['id']}/collection-status"
    await async_client.post("/api/v1/auth/logout")
    async_client.headers.pop("Authorization", None)
    books_login = await authenticate_as(async_client, "books@example.com")
    assert books_login.status_code == 200
    forbidden_books = await async_client.patch(status_url, json={"status": "ready_for_collection"})
    assert forbidden_books.status_code == 403

    await async_client.post("/api/v1/auth/logout")
    async_client.headers.pop("Authorization", None)
    warehouse_login = await authenticate_as(async_client, "warehouse@example.com")
    assert warehouse_login.status_code == 200
    warehouse_list = await async_client.get("/api/v1/storefront/orders")
    assert warehouse_list.status_code == 200
    assert any(item["id"] == handoff["id"] for item in warehouse_list.json()["items"])
    warehouse_ready = await async_client.patch(status_url, json={"status": "ready_for_collection"})
    assert warehouse_ready.status_code == 200
    assert warehouse_ready.json()["fulfillment_status"] == "ready_for_collection"

    await owner_client.post("/api/v1/auth/logout")
    owner_client.headers.pop("Authorization", None)
    owner_login = await authenticate_as(owner_client, "owner@example.com")
    assert owner_login.status_code == 200

    ready = await owner_client.patch(status_url, json={"status": "ready_for_collection"})
    assert ready.status_code == 200
    assert ready.json()["fulfillment_status"] == "ready_for_collection"
    revision = ready.json()["fulfillment_revision"]
    repeated_ready = await owner_client.patch(status_url, json={"status": "ready_for_collection"})
    assert repeated_ready.status_code == 200
    assert repeated_ready.json()["fulfillment_revision"] == revision
    collected = await owner_client.patch(status_url, json={"status": "collected"})
    assert collected.status_code == 200
    assert collected.json()["fulfillment_status"] == "collected"
    regressed = await owner_client.patch(status_url, json={"status": "ready_for_collection"})
    assert regressed.status_code == 409
    assert await async_db.scalar(select(func.count()).select_from(OpsCommerceFulfillmentEvent)) == 2

    feed_url = "/api/v1/ops-commerce/v1/fulfillment-events"
    feed = await owner_client.get(feed_url, headers=ops_headers)
    assert feed.status_code == 200
    items = feed.json()["items"]
    assert [item["status"] for item in items] == ["ready_for_collection", "collected"]
    assert all(item["fulfillment_promise"] == payload["fulfillment_promise"] for item in items)
    wrong_host = await owner_client.get(
        feed_url, headers={**ops_headers, "Host": "another-instance.test"}
    )
    assert wrong_host.status_code == 403
    wrong_company = await owner_client.get(
        feed_url, headers={**ops_headers, "X-Ops-Company-ID": str(UUID(int=2))}
    )
    assert wrong_company.status_code == 403
    bad_ack = await owner_client.post(
        f"{feed_url}/ack",
        json={"event_ids": [items[0]["event_id"]]},
        headers={**ops_headers, "Authorization": "Bearer wrong-instance-token"},
    )
    assert bad_ack.status_code == 401
    ack = await owner_client.post(
        f"{feed_url}/ack",
        json={"event_ids": [item["event_id"] for item in items]},
        headers=ops_headers,
    )
    assert ack.status_code == 200 and ack.json()["acknowledged"] == 2
    assert (await owner_client.get(feed_url, headers=ops_headers)).json()["items"] == []


@pytest.mark.asyncio
async def test_existing_paid_delivery_can_catch_up_directly_to_completed(
    owner_client: AsyncClient,
    async_db: AsyncSession,
    ops_headers: dict[str, str],
) -> None:
    payload, _ = await _paid_order_payload(owner_client)
    payload["company_id"] = ops_headers["X-Ops-Company-ID"]
    payload["external_order_id"] = "order-753-existing-delivery"
    payload["external_payment_id"] = "payment-753-existing-delivery"
    payload["correlation_id"] = "storefront:order-753-existing-delivery"
    created = await owner_client.post(
        "/api/v1/ops-commerce/v1/orders", json=payload, headers=ops_headers
    )
    assert created.status_code == 201
    handoff = await async_db.get(OpsCommerceOrder, UUID(created.json()["id"]))
    assert handoff is not None and handoff.fulfillment_status == "confirmed"

    # A delivery packed or loaded before the integration was enabled only emits
    # its next status (for example DELIVERED); catching up must not block staff.
    await StorefrontFulfillmentService(async_db).record_delivery_transition(
        handoff.sales_order_id, DeliveryStatus.DELIVERED
    )
    await async_db.refresh(handoff)
    assert handoff.fulfillment_status == "delivered"
    assert handoff.fulfillment_revision == 1
    event = await async_db.scalar(select(OpsCommerceFulfillmentEvent))
    assert event is not None and event.status == "delivered"


@pytest.mark.asyncio
@pytest.mark.parametrize("quantities", [[2], [1, 1]])
async def test_paid_native_rounding_keeps_invoice_capture_and_refund_cents(
    quantities: list[int],
    owner_client: AsyncClient,
    async_db: AsyncSession,
    ops_headers: dict[str, str],
) -> None:
    from app.crud.sales_order import SalesOrderCRUD
    from app.crud.tax_invoice import TaxInvoiceCRUD
    from app.schemas.ops_commerce_order import StorefrontPaidOrder
    from app.services.storefront_refunds import allocate_selected_line_refund

    payload, _ = await _paid_order_payload(owner_client, fixture_tag="money-a")
    payload["company_id"] = ops_headers["X-Ops-Company-ID"]
    # Native Medusa VAT-inclusive totals for R1,000 x2 yield R260.87 VAT.
    # The whole-order cent is allocated by stable line ID rather than lost.
    if quantities == [2]:
        payload["lines"][0].update(
            quantity=2,
            unit_ex_minor_zar=86956,
            unit_ex_remainder_minor_zar=1,
            ex_minor_zar=173913,
            vat_minor_zar=26087,
            total_minor_zar=200000,
        )
    else:
        other, _ = await _paid_order_payload(owner_client, fixture_tag="money-b")
        second = {**other["lines"][0], "external_line_id": "line-2"}
        payload["lines"].append(second)
        payload["lines"][0].update(
            unit_ex_minor_zar=86956,
            ex_minor_zar=86956,
            vat_minor_zar=13044,
            total_minor_zar=100000,
        )
        second.update(
            unit_ex_minor_zar=86957,
            ex_minor_zar=86957,
            vat_minor_zar=13043,
            total_minor_zar=100000,
        )
    payload["totals"].update(
        subtotal_ex_minor_zar=173913,
        tax_minor_zar=26087,
        total_minor_zar=200000,
    )
    payload["payment"]["amount_minor_zar"] = 200000
    request_snapshot = StorefrontPaidOrder.model_validate(payload).model_dump(mode="json")
    first = await owner_client.post(
        "/api/v1/ops-commerce/v1/orders", json=payload, headers=ops_headers
    )
    assert first.status_code == 201, first.text
    repeated = await owner_client.post(
        "/api/v1/ops-commerce/v1/orders", json=payload, headers=ops_headers
    )
    assert repeated.status_code == 200 and repeated.json()["id"] == first.json()["id"]
    handoff = await async_db.get(OpsCommerceOrder, UUID(first.json()["id"]))
    assert handoff is not None and handoff.payload == request_snapshot
    order = await SalesOrderCRUD(async_db).get_by_id(handoff.sales_order_id)
    assert order is not None and order.invoice_id is not None
    invoice = await TaxInvoiceCRUD(async_db).get_by_id(order.invoice_id)
    assert invoice is not None
    assert invoice.total_inc_vat == invoice.amount_paid == Decimal("2000.00")
    assert invoice.subtotal_ex_vat == Decimal("1739.13")
    assert invoice.vat_amount == Decimal("260.87")
    assert [line.unit_ex_vat for line in order.lines] == (
        [Decimal("869.56")] if quantities == [2] else [Decimal("869.56"), Decimal("869.57")]
    )
    assert sorted(line.ex_vat for line in invoice.lines) == sorted(
        Decimal(line["ex_minor_zar"]) / 100 for line in request_snapshot["lines"]
    )
    assert await async_db.scalar(
        select(func.count())
        .select_from(OpsCommerceAcknowledgement)
        .where(
            OpsCommerceAcknowledgement.commitment_id.like(
                f"storefront:{payload['external_order_id']}:%"
            )
        )
    ) == len(quantities)
    amount, allocation = allocate_selected_line_refund(handoff.payload, {"line-1": 1})
    assert amount == 100000 and allocation == {"line-1": 100000}


@pytest.mark.asyncio
@pytest.mark.parametrize("mixed", [False, True])
async def test_later_mto_invoice_preserves_paid_rounding_delivery_and_deposit(
    mixed: bool,
    owner_client: AsyncClient,
    async_db: AsyncSession,
    ops_headers: dict[str, str],
) -> None:
    from app.crud.sales_order import SalesOrderCRUD
    from app.crud.tax_invoice import TaxInvoiceCRUD
    from app.models.unit_cost_audit import UnitCostAuditSource
    from app.services.chart_of_accounts import CODE_AR
    from app.services.stock_movements import StockMovementService
    from f0rge_db.crud import unit_of_work

    payload, stocked_sku_id = await _paid_order_payload(owner_client, fixture_tag="mto-money")
    payload["company_id"] = ops_headers["X-Ops-Company-ID"]
    created = await owner_client.post(
        "/api/v1/skus",
        json={
            "our_ref": "STOREFRONT-MTO-MONEY",
            "our_barcode": "STOREFRONT-MTO-MONEY-BAR",
            "name": "Paid MTO sofa",
            "design": "Paid MTO sofa",
            "fabric": "Linen",
        },
    )
    assert created.status_code == 201
    mto_sku_id = created.json()["id"]
    now = datetime.now(timezone.utc)
    offer = await owner_client.patch(
        f"/api/v1/skus/{mto_sku_id}",
        json={
            "retail_inc_vat": "1000.00",
            "made_to_order_capacity": 3,
            "made_to_order_lead_time_min_days": 28,
            "made_to_order_lead_time_max_days": 42,
            "made_to_order_expires_at": (now + timedelta(days=7)).isoformat(),
        },
    )
    assert offer.status_code == 200
    promise = {
        "kind": "made_to_order",
        "offer_id": offer.json()["made_to_order_offer_id"],
        "min_lead_time_days": 28,
        "max_lead_time_days": 42,
        "estimated_from": (now + timedelta(days=28)).date().isoformat(),
        "estimated_by": (now + timedelta(days=42)).date().isoformat(),
        "expires_at": offer.json()["made_to_order_expires_at"],
    }
    stocked_line = payload["lines"][0]
    stocked_line["fulfillment_promise"] = {
        "kind": "stocked",
        "estimated_from": now.date().isoformat(),
        "estimated_by": now.date().isoformat(),
    }
    mto_line = {
        "external_line_id": "line-mto",
        "source_sku_id": mto_sku_id,
        "sku": "STOREFRONT-MTO-MONEY",
        "title": "Paid MTO sofa",
        "quantity": 2,
        "unit_ex_minor_zar": 86956,
        "unit_ex_remainder_minor_zar": 1,
        "ex_minor_zar": 173913,
        "vat_minor_zar": 26087,
        "total_minor_zar": 200000,
        "fulfillment_promise": promise,
    }
    payload["lines"] = [mto_line, stocked_line] if mixed else [mto_line]
    payload["fulfillment_promise"] = {
        "version": 1,
        "kind": "mixed" if mixed else "made_to_order",
        "accepted_at": now.isoformat(),
        "estimated_from": promise["estimated_from"],
        "estimated_by": promise["estimated_by"],
    }
    payload["fulfillment"].update(
        fee_ex_minor_zar=10000, fee_vat_minor_zar=1500, fee_total_minor_zar=11500
    )
    payload["totals"].update(
        subtotal_ex_minor_zar=173913 + (100000 if mixed else 0),
        tax_minor_zar=27587 + (15000 if mixed else 0),
        delivery_ex_minor_zar=10000,
        delivery_tax_minor_zar=1500,
        delivery_total_minor_zar=11500,
        total_minor_zar=211500 + (115000 if mixed else 0),
    )
    payload["payment"]["amount_minor_zar"] = payload["totals"]["total_minor_zar"]
    imported = await owner_client.post(
        "/api/v1/ops-commerce/v1/orders", json=payload, headers=ops_headers
    )
    assert imported.status_code == 201 and imported.json()["status"] == "imported"
    handoff = await async_db.get(OpsCommerceOrder, UUID(imported.json()["id"]))
    assert handoff is not None
    order = await SalesOrderCRUD(async_db).get_by_id(handoff.sales_order_id)
    assert order is not None and order.invoice_id is None and order.awaiting_stock
    assert order.location_id is not None
    actor_id = await async_db.scalar(select(User.id).where(User.role == "owner"))
    assert actor_id is not None
    async with unit_of_work(async_db):
        await StockMovementService(async_db).apply_incoming_qty(
            sku_id=UUID(mto_sku_id),
            location_id=order.location_id,
            qty=2,
            unit_cost_zar=Decimal("100.00"),
            user_id=actor_id,
            source=UnitCostAuditSource.RECEIVE,
            note="Receive the paid MTO goods",
        )
    from app.services.sales_orders import SalesOrdersService

    # Database relationship order is not a paid line identity.
    order.lines.reverse()
    snapshot = await SalesOrdersService(async_db)._storefront_tax_snapshot(order)
    assert snapshot is not None
    for index, line in enumerate(order.lines):
        expected = mto_line if line.sku_id == UUID(mto_sku_id) else stocked_line
        assert snapshot[index] == tuple(
            Decimal(expected[field]) / 100
            for field in ("ex_minor_zar", "vat_minor_zar", "total_minor_zar")
        )
    mto_order_line = next(line for line in order.lines if line.sku_id == UUID(mto_sku_id))
    async with unit_of_work(async_db):
        mto_order_line.qty = 3
    edited_order = await owner_client.post(f"/api/v1/orders/{order.id}/invoice")
    assert edited_order.status_code == 409
    assert await async_db.scalar(select(func.count()).select_from(TaxInvoice)) == 0
    async with unit_of_work(async_db):
        mto_order_line.qty = 2
    # The accepted money belongs to the order even if the current offer changes.
    changed_price = await owner_client.patch(
        f"/api/v1/skus/{mto_sku_id}", json={"retail_inc_vat": "2300.00"}
    )
    assert changed_price.status_code == 200
    issued = await owner_client.post(f"/api/v1/orders/{order.id}/invoice")
    assert issued.status_code == 200, issued.text
    invoice = await TaxInvoiceCRUD(async_db).get_by_id(UUID(issued.json()["invoice_id"]))
    assert invoice is not None
    assert (
        invoice.total_inc_vat
        == invoice.amount_paid
        == Decimal(payload["payment"]["amount_minor_zar"]) / 100
    )
    assert invoice.subtotal_ex_vat == Decimal(183913 + (100000 if mixed else 0)) / 100
    assert invoice.vat_amount == Decimal(27587 + (15000 if mixed else 0)) / 100
    invoice_by_sku = {line.sku_id: line for line in invoice.lines}
    mto = invoice_by_sku[UUID(mto_sku_id)]
    assert (mto.ex_vat, mto.vat_amount, mto.inc_vat) == (
        Decimal("1739.13"),
        Decimal("260.87"),
        Decimal("2000.00"),
    )
    assert mto.qty == 2 and mto.unit_ex_vat == Decimal("869.56")
    if mixed:
        stocked = invoice_by_sku[UUID(stocked_sku_id)]
        assert (stocked.ex_vat, stocked.vat_amount, stocked.inc_vat) == (
            Decimal("1000.00"),
            Decimal("150.00"),
            Decimal("1150.00"),
        )
    delivery = invoice_by_sku[None]
    assert (delivery.ex_vat, delivery.vat_amount, delivery.inc_vat) == (
        Decimal("100.00"),
        Decimal("15.00"),
        Decimal("115.00"),
    )
    ar_balance = await async_db.scalar(
        select(func.sum(JournalLine.debit_zar - JournalLine.credit_zar))
        .join(Account, Account.id == JournalLine.account_id)
        .join(JournalEntry, JournalEntry.id == JournalLine.entry_id)
        .where(Account.code == CODE_AR, JournalEntry.document_id.in_([order.id, invoice.id]))
    )
    assert ar_balance == Decimal("0.00")
    repeated = await owner_client.post(f"/api/v1/orders/{order.id}/invoice")
    assert repeated.status_code == 409
    assert await async_db.scalar(select(func.count()).select_from(TaxInvoice)) == 1


@pytest.mark.asyncio
async def test_machine_order_receipts_require_scoped_durable_handoff_and_order(
    owner_client: AsyncClient,
    async_db: AsyncSession,
    ops_headers: dict[str, str],
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    from f0rge_db.crud import unit_of_work

    payload, _ = await _paid_order_payload(owner_client, fixture_tag="receipt")
    payload["company_id"] = ops_headers["X-Ops-Company-ID"]
    accepted = await owner_client.post(
        "/api/v1/ops-commerce/v1/orders", json=payload, headers=ops_headers
    )
    assert accepted.status_code == 201 and accepted.json()["status"] == "imported"
    handoff = await async_db.get(OpsCommerceOrder, UUID(accepted.json()["id"]))
    assert handoff is not None
    sales_order_id = handoff.sales_order_id
    immutable_sha = handoff.payload_sha256
    immutable_payload = handoff.payload.copy()
    external_id = payload["external_order_id"]
    path = "/api/v1/ops-commerce/v1/orders/status"
    request = {"external_order_ids": ["order-receipt-missing", external_id]}
    receipts = await owner_client.post(path, json=request, headers=ops_headers)
    assert receipts.status_code == 200, receipts.text
    assert receipts.json() == {
        "items": [
            {"external_order_id": "order-receipt-missing", "status": "missing"},
            {"external_order_id": external_id, "status": "imported"},
        ]
    }
    assert await async_db.scalar(select(func.count()).select_from(SalesOrder)) == 1
    assert await async_db.scalar(select(func.count()).select_from(TaxInvoice)) == 1
    for status, result in [
        ("stock_conflict", "stock_conflict"),
        ("failed", "failed"),
        ("processing", "failed"),
    ]:
        async with unit_of_work(async_db):
            handoff.status = status
        current = await owner_client.post(
            path, json={"external_order_ids": [external_id]}, headers=ops_headers
        )
        assert current.json() == {"items": [{"external_order_id": external_id, "status": result}]}
    await async_db.refresh(handoff)
    assert handoff.payload_sha256 == immutable_sha and handoff.payload == immutable_payload
    duplicate = await owner_client.post(
        path, json={"external_order_ids": [external_id, external_id]}, headers=ops_headers
    )
    assert duplicate.status_code == 422
    oversized = await owner_client.post(
        path, json={"external_order_ids": [f"order-{i}" for i in range(501)]}, headers=ops_headers
    )
    assert oversized.status_code == 422
    unauthenticated = await owner_client.post(path, json=request)
    assert unauthenticated.status_code == 401
    async with unit_of_work(async_db):
        other_company = Team(name="Other receipt company", slug="other-receipt-company")
        async_db.add(other_company)
        await async_db.flush()
    monkeypatch.setattr(settings, "ops_commerce_company_id", str(other_company.id))
    other_headers = {**ops_headers, "X-Ops-Company-ID": str(other_company.id)}
    async with independent_request_sessions(async_db):
        other = await owner_client.post(
            path, json={"external_order_ids": [external_id]}, headers=other_headers
        )
    assert other.json() == {"items": [{"external_order_id": external_id, "status": "missing"}]}
    monkeypatch.setattr(settings, "ops_commerce_company_id", ops_headers["X-Ops-Company-ID"])
    async with unit_of_work(async_db):
        await async_db.delete(handoff)
    surviving_order = await async_db.get(SalesOrder, sales_order_id)
    assert surviving_order is not None
    lost_receipt = await owner_client.post(
        path, json={"external_order_ids": [external_id]}, headers=ops_headers
    )
    assert lost_receipt.json() == {
        "items": [{"external_order_id": external_id, "status": "missing"}]
    }


async def test_maintenance_fence_retries_machine_calls_without_any_business_writes(
    owner_client: AsyncClient,
    async_db: AsyncSession,
    ops_headers: dict[str, str],
) -> None:
    payload, _sku_id = await _paid_order_payload(owner_client, fixture_tag="maintenance")
    payload["company_id"] = ops_headers["X-Ops-Company-ID"]
    observed = (
        OpsCommerceOrder,
        OpsCommerceRefund,
        OpsCommerceRefundEvent,
        OpsCommerceAcknowledgement,
        OpsCommerceFulfillmentEvent,
        SalesOrder,
        TaxInvoice,
        JournalEntry,
    )

    async def counts():
        return [
            await async_db.scalar(select(func.count()).select_from(model)) for model in observed
        ]

    before = await counts()
    team = await async_db.get(Team, UUID(ops_headers["X-Ops-Company-ID"]))
    team.status = "maintenance"
    await async_db.flush()
    base = "/api/v1/ops-commerce/v1"
    requests = [
        ("GET", f"{base}/products", None),
        ("GET", f"{base}/checkout-safety", None),
        ("POST", f"{base}/orders", payload),
        ("GET", f"{base}/refund-commands", None),
        ("POST", f"{base}/refund-commands/{UUID(int=17)}/outcome", {"status": "pending"}),
        ("POST", f"{base}/fulfillment-events/ack", {"event_ids": [str(UUID(int=18))]}),
        (
            "POST",
            f"{base}/refund-events",
            {
                "provider_refund_id": "maintenance-refund",
                "event_source": "webhook",
                "referenced_capture_id": "maintenance-capture",
                "event_timestamp": "2026-11-14T12:00:00Z",
                "amount_minor": 100,
                "currency_code": "ZAR",
                "result_code": "success",
                "outcome": "succeeded",
                "canonical_sha256": "a" * 64,
                "signature_verified": True,
            },
        ),
    ]
    for method, route, body in requests:
        response = await owner_client.request(method, route, headers=ops_headers, json=body)
        assert response.status_code == 503, (route, response.text)
    assert await counts() == before


async def test_late_already_paid_order_is_recorded_after_sku_archive(
    owner_client,
    async_db,
    ops_headers,
):
    payload, sku_id = await _paid_order_payload(owner_client, fixture_tag="archive-late")
    payload["company_id"] = ops_headers["X-Ops-Company-ID"]
    sku = await async_db.get(Sku, UUID(sku_id))
    sku.is_archived = True
    await async_db.flush()
    first = await owner_client.post(
        "/api/v1/ops-commerce/v1/orders", json=payload, headers=ops_headers
    )
    assert first.status_code == 201, first.text
    replay = await owner_client.post(
        "/api/v1/ops-commerce/v1/orders", json=payload, headers=ops_headers
    )
    assert replay.status_code == 200, replay.text
    assert first.json()["id"] == replay.json()["id"]
    assert await async_db.scalar(select(func.count()).select_from(OpsCommerceOrder)) == 1
    await async_db.refresh(sku)
    assert sku.is_archived is True


@pytest.mark.asyncio
async def test_paid_order_captured_in_locked_books_period_is_retryable_and_writes_nothing(
    owner_client,
    async_db,
    ops_headers,
):
    from tests.test_books_periods import _create_books_period

    payload, _ = await _paid_order_payload(owner_client, fixture_tag="books-locked")
    payload["company_id"] = ops_headers["X-Ops-Company-ID"]
    payload["payment"]["captured_at"] = "2026-08-31T22:30:00Z"
    period = await _create_books_period(owner_client, "2026-09-01", "2026-09-30")
    locked = await owner_client.post(f"/api/v1/books-periods/{period['id']}/lock")
    assert locked.status_code == 200

    async def counts() -> tuple[int, int, int]:
        return (
            await async_db.scalar(select(func.count()).select_from(SalesOrder)),
            await async_db.scalar(select(func.count()).select_from(OpsCommerceOrder)),
            await async_db.scalar(select(func.count()).select_from(JournalEntry)),
        )

    before = await counts()
    resp = await owner_client.post(
        "/api/v1/ops-commerce/v1/orders", json=payload, headers=ops_headers
    )
    # 503, not 409: the storefront retries with backoff instead of marking it terminal.
    assert resp.status_code == 503, resp.text
    assert await counts() == before


async def test_paid_order_imports_even_when_its_quantity_breaks_the_selling_rule(
    owner_client,
    async_db,
    ops_headers,
):
    """The shop enforces the rule before payment; a paid order is always recorded."""
    payload, sku_id = await _paid_order_payload(owner_client, fixture_tag="sell-rule")
    payload["company_id"] = ops_headers["X-Ops-Company-ID"]
    sku = await async_db.get(Sku, UUID(sku_id))
    sku.sell_multiple, sku.min_sell_qty = 2, 4
    await async_db.flush()
    imported = await owner_client.post(
        "/api/v1/ops-commerce/v1/orders", json=payload, headers=ops_headers
    )
    assert imported.status_code == 201, imported.text
    line = await async_db.scalar(select(SalesOrderLine).where(SalesOrderLine.sku_id == sku.id))
    assert line is not None and line.qty == 1
