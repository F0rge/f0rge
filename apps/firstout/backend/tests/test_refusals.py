"""Small edits and refusals: one row per input, so each rule costs a line rather than a test."""

from __future__ import annotations

import datetime
import uuid

import pytest

from app.shop_dates import shop_today
from tests.test_purchase_orders import _location_id_by_name

UNKNOWN = str(uuid.UUID(int=1))


async def _created(client, path: str, **body) -> str:
    response = await client.post(f"/api/v1/{path}", json=body)
    assert response.status_code == 201, response.text
    return response.json()["id"]


@pytest.fixture
async def ids(owner_client, async_db) -> dict[str, str]:
    """An owner with two SKUs (the second in stock), lists, parties, a quote and a bin."""
    await async_db.commit()
    warehouse = await _location_id_by_name(owner_client, "Kramerville")
    showroom = await _location_id_by_name(owner_client, "Bedfordview")
    floors = (await owner_client.get(f"/api/v1/locations/{warehouse}/bins")).json()
    ids = {
        "warehouse": warehouse,
        "showroom": showroom,
        "floor": floors[0]["id"],
        "adjustment": await _created(
            owner_client, "adjustments", location_id=showroom, reason="damage"
        ),
        "category": await _created(owner_client, "categories", name="Chairs"),
        "supplier": await _created(owner_client, "suppliers", name="Mill", default_currency="USD"),
        "customer": await _created(owner_client, "customers", name="Naledi"),
        "price_list": await _created(owner_client, "price-lists", name="Designers"),
        "bin": await _created(
            owner_client, f"locations/{warehouse}/bins", row_code="A", bay=1, level=1
        ),
    }
    ids["sub"] = await _created(
        owner_client, "categories", name="Dining chairs", parent_id=ids["category"]
    )
    for name, extra in (
        ("plain", {}),
        ("stocked", dict(opening_qty=2, opening_location_id=showroom, opening_unit_cost_zar="9")),
    ):
        ids[name] = await _created(
            owner_client,
            "skus",
            our_ref=f"REF-{name}",
            our_barcode=f"BAR-{name}",
            name=name,
            design=name,
            fabric="Oak",
            **extra,
        )
        priced = await owner_client.patch(
            f"/api/v1/skus/{ids[name]}", json={"retail_ex_vat": "100"}
        )
        assert priced.status_code == 200, priced.text
    ids["quote"] = await _created(
        owner_client,
        "quotes",
        customer_id=ids["customer"],
        lines=[{"description": "Sofa", "sku_id": ids["plain"], "qty": 1}],
    )
    return ids


async def test_refused_inputs_name_their_reason(owner_client, ids):
    sku, bins = "PATCH skus/{stocked}", "locations/{warehouse}/bins"
    kit = "PUT skus/{plain}/bom"
    new = {"our_ref": "NEW", "name": "New", "design": "New", "fabric": "Oak"}
    new |= {"opening_location_id": ids["warehouse"], "opening_unit_cost_zar": "9"}
    line = {"sku_id": ids["stocked"], "qty": 1}
    sale = {"location_id": ids["showroom"], "lines": [line], "tender": "cash"}
    layby = {**sale, "customer_id": ids["customer"], "due_date": "2030-01-01", "hold_stock": True}
    yesterday = (shop_today() - datetime.timedelta(days=1)).isoformat()
    on_account = {**sale, "tender": "statement", "customer_id": ids["customer"]}
    top, under = "PATCH categories/{category}", "PATCH categories/{sub}"
    rows = [
        (sku, {"our_ref": "REF-plain"}, 409, "our_ref already exists"),
        (sku, {"our_barcode": "BAR-plain"}, 409, "our_barcode already exists"),
        (sku, {"design": "PLAIN"}, 409, "design"),
        (sku, {"wholesale_ex_vat": "1", "wholesale_inc_vat": "2"}, 400, "Cannot set both"),
        (sku, {"wholesale_ex_vat": "-1"}, 400, "must not be negative"),
        (sku, {"stockist_ex_vat": "1", "stockist_inc_vat": "2"}, 400, "Cannot set both stockist"),
        (sku, {"retail_ex_vat": "-1"}, 400, "retail_ex_vat must not be negative"),
        (sku, {"swatch_hex": "red"}, 422, "swatch_hex"),
        ("POST skus", {**new, "opening_qty": 0}, 422, "opening_qty"),
        ("POST skus", {**new, "carton_count": 0}, 422, "carton_count"),
        ("POST skus", {**new, "swatch_hex": "#12"}, 422, "swatch_hex"),
        (sku, {"storefront_hidden": None}, 400, "storefront_hidden must not be null"),
        (sku, {"is_sellable": None}, 400, "is_sellable must not be null"),
        (sku, {"carton_count": 0}, 422, "carton_count"),
        (sku, {"preferred_supplier_id": UNKNOWN}, 404, "Supplier not found"),
        (sku, {"category": "Nope"}, 422, "Nope"),
        (sku, {"category_id": UNKNOWN}, 422, "Category not found"),
        (sku, {"category_id": ids["sub"]}, 422, "is a sub-category"),
        (sku, {"subcategory_id": ids["sub"]}, 422, "Choose a category before"),
        ("DELETE skus/{stocked}", None, 409, "Cannot delete a SKU that has stock"),
        (kit, {"lines": [{"component_sku_id": ids["plain"], "qty": 1}]}, 400, "parent SKU"),
        (kit, {"lines": [{"component_sku_id": ids["stocked"], "qty": 1}] * 2}, 400, "Duplicate"),
        (kit, {"lines": [{"component_sku_id": UNKNOWN, "qty": 1}]}, 404, "SKU not found"),
        ("PATCH settings", {}, 400, "No settings fields"),
        ("PATCH settings", {"max_till_discount_percent": "101"}, 422, "equal to 100"),
        ("PATCH settings", {"default_receive_location_id": ids["showroom"]}, 400, "warehouse"),
        ("PATCH settings", {"till_hold_hours": 0}, 422, "till_hold_hours"),
        ("PATCH settings", {"till_hold_hours": 25}, 422, "till_hold_hours"),
        ("PATCH settings", {"till_hold_hours": True}, 422, "till_hold_hours"),
        ("PATCH settings", {"session_ttl_hours": 0}, 422, "session_ttl_hours"),
        ("PATCH settings", {"session_ttl_hours": 721}, 422, "session_ttl_hours"),
        ("PATCH settings", {"session_ttl_hours": 24}, 400, "Clerk"),
        ("POST categories", {"name": " "}, 422, "name"),
        ("POST categories", {"name": "x" * 200}, 422, "name"),
        ("PATCH customers/{customer}", {"price_classification": None}, 400, "cannot be null"),
        ("PATCH customers/{customer}", {"on_hold": None}, 400, "cannot be null"),
        ("PATCH customers/{customer}", {"price_list_id": UNKNOWN}, 404, "not found"),
        ("POST price-lists", {"name": "Designers"}, 409, "already exists"),
        (f"POST {bins}", dict(row_code="A", bay=1, level=1), 409, "already exists"),
        (f"PATCH {bins}/{{floor}}", {"is_archived": True}, 409, "default bin"),
        ("PUT quotes/{quote}", {"lines": []}, 422, "lines"),
        ("POST quotes", {"lines": [{**line, "unit_ex_vat": "0"}]}, 422, "unit_ex_vat"),
        ("POST quotes/{quote}/accept", {"deposit": {"tender": "card"}}, 422, "tender"),
        ("GET skus/{stocked}/photo?size=huge", None, 422, "size"),
        ("POST stocktakes", {"location_id": ids["warehouse"], "category": "Lamps"}, 409, "No SKUs"),
        (
            "POST transfers",
            {
                "from_location_id": ids["warehouse"],
                "to_location_id": ids["warehouse"],
                "lines": [line],
            },
            400,
            "must differ",
        ),
        ("POST till/sales", {**sale, "location_id": ids["warehouse"]}, 409, "showroom"),
        ("POST till/sales", {**sale, "lines": [{**line, "qty": 3}]}, 409, "Insufficient"),
        ("POST till/sales", {**on_account, "due_date": yesterday}, 400, "before the issue date"),
        (
            "POST till/sales",
            {**sale, "lines": [{**line, "discount_percent": "100"}]},
            400,
            "Sale total must be positive",
        ),
        ("POST laybys", {**layby, "deposit_amount": "1200"}, 400, "Deposit cannot exceed"),
        ("POST adjustments/{adjustment}/lines", {**line, "qty_delta": 1}, 400, "negative"),
        (top, {"shop_category": "kitchens"}, 422, "Unknown shop section 'kitchens'."),
        (top, {"parent_id": ids["sub"]}, 409, "cannot move"),
        (under, {"shop_category": "bedroom"}, 422, "Only a top-level category"),
        (under, {"parent_id": None}, 409, "cannot move"),
    ]
    wrong = {}
    for request, body, status, reason in rows:
        method, path = request.format(**ids).split()
        response = await owner_client.request(method, f"/api/v1/{path}", json=body)
        if response.status_code != status or reason not in response.text:
            wrong[f"{request} {body}"] = (response.status_code, response.text[:300])
    assert wrong == {}


async def test_accepted_edits_are_returned(owner_client, ids):
    for path, body in (
        (
            "skus/{plain}",
            {
                "our_ref": "REF-new",
                "our_barcode": "BAR-new",
                "name": "New name",
                "design": "New design",
                "carton_count": 3,
                "swatch_hex": "#9b9592",
                "storefront_hidden": True,
                "preferred_supplier_id": ids["supplier"],
                "supplier_ref": "MILL-7",
                "lead_time_days": 21,
                "category_id": ids["category"],
                "subcategory_id": ids["sub"],
            },
        ),
        ("skus/{plain}", {"preferred_supplier_id": None, "supplier_ref": None}),
        ("skus/{plain}", {"lead_time_days": None, "category_id": None}),
        ("settings", {"legal_name": "L", "trading_name": "T", "address": "A", "vat_number": "4"}),
        ("settings", {"till_hold_hours": 5}),
        ("categories/{category}", {"shop_category": "dining-room"}),
        ("categories/{category}", {"shop_category": None}),
        ("customers/{customer}", {"price_classification": "Wholesale"}),
        ("customers/{customer}", {"on_hold": True, "on_hold_reason": "Late"}),
    ):
        response = await owner_client.patch(f"/api/v1/{path.format(**ids)}", json=body)
        assert response.status_code == 200, response.text
        assert {key: response.json()[key] for key in body} == body
    assert (await owner_client.delete(f"/api/v1/quotes/{ids['quote']}")).status_code == 204
    assert (await owner_client.delete(f"/api/v1/skus/{ids['plain']}")).status_code == 204
    assert (await owner_client.get(f"/api/v1/skus/{ids['plain']}")).status_code == 404


async def test_sent_and_cancelled_quotes_cannot_go_back(owner_client, ids):
    for action, status, state in (
        ("mark-sent", 200, "sent"),
        ("cancel", 200, "cancelled"),
        ("mark-sent", 409, None),
        ("cancel", 409, None),
    ):
        response = await owner_client.post(f"/api/v1/quotes/{ids['quote']}/{action}")
        assert response.status_code == status, response.text
        assert state is None or response.json()["status"] == state


async def test_stocktake_barcode_lookup_and_cancel_leave_stock_alone(owner_client, ids):
    started = await owner_client.post("/api/v1/stocktakes", json={"location_id": ids["showroom"]})
    path = f"/api/v1/stocktakes/{started.json()['id']}"
    found = await owner_client.post(f"{path}/lookup", json={"barcode": "BAR-stocked"})
    assert found.json()["sku_id"] == ids["stocked"], found.text
    missing = await owner_client.post(f"{path}/lookup", json={"barcode": "BAR-none"})
    assert missing.status_code == 404
    cancelled = await owner_client.post(f"{path}/cancel")
    assert cancelled.json()["status"] == "cancelled"
    # The location is free again.
    await _created(owner_client, "stocktakes", location_id=ids["showroom"])
    rows = (await owner_client.get("/api/v1/inventory")).json()
    assert [row["on_hand"] for row in rows if row["sku_id"] == ids["stocked"]] == [2]


async def test_price_list_price_is_invoiced_and_paid_once(owner_client, ids):
    listed = await owner_client.put(
        f"/api/v1/price-lists/{ids['price_list']}/items",
        json={"sku_id": ids["plain"], "unit_ex_vat": "80"},
    )
    assert listed.status_code == 200, listed.text
    customer = await _created(
        owner_client, "customers", name="Zanele", price_list_id=ids["price_list"]
    )
    invoice = await _created(
        owner_client,
        "invoices",
        customer_id=customer,
        issue_date=shop_today().isoformat(),
        lines=[{"description": "Sofa", "sku_id": ids["plain"], "qty": 1}],
    )
    payment = {
        "direction": "in",
        "invoice_id": invoice,
        "amount": "92.00",
        "currency": "ZAR",
        "paid_on": shop_today().isoformat(),
    }
    await _created(owner_client, "payments", **payment)  # R80 at 15% VAT, not R100 retail.
    again = await owner_client.post("/api/v1/payments", json=payment)
    assert again.status_code == 400 and "fully paid" in again.text
    in_use = await owner_client.delete(f"/api/v1/price-lists/{ids['price_list']}")
    assert in_use.status_code == 409, in_use.text


async def test_cost_correction_replaces_the_stock_cost_and_is_audited(owner_client, ids):
    path = f"/api/v1/skus/{ids['stocked']}"
    correction = {"location_id": ids["showroom"], "unit_cost_zar": "12.5000"}
    corrected = await owner_client.patch(f"{path}/unit-cost", json=correction)
    assert corrected.status_code == 200, corrected.text
    assert corrected.json()["source"] == "correction"
    audit = (await owner_client.get(f"{path}/cost-audit")).json()
    assert [row["new_cost_zar"] for row in audit if row["source"] == "correction"] == ["12.5000"]
