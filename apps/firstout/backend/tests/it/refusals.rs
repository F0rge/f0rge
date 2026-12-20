//! Small edits and refusals: one row per input, so each rule costs a line rather than a test.

use std::collections::{BTreeMap, HashMap};

use actix_web::http::Method;
use chrono::{Days, NaiveDate, Utc};
use firstout_backend::domain::time::shop_date;
use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{rows::create, skus::sku},
    row,
};

const UNKNOWN: &str = "00000000-0000-0000-0000-000000000001";

type Ids = HashMap<&'static str, String>;

fn shop_today() -> NaiveDate {
    shop_date(Utc::now())
}

/// An owner with two SKUs (the second in stock), lists, parties, a quote and a bin.
async fn setup() -> (TestApp, Client, Ids) {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let warehouse = app.location_id(&owner, "Kramerville").await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let bins = format!("locations/{warehouse}/bins");
    let floors = owner.get(&format!("/api/v1/{bins}")).await.expect(200);
    let mut ids = Ids::from([
        ("floor", floors[0]["id"].as_str().unwrap().to_owned()),
        ("warehouse", warehouse),
        ("showroom", showroom.clone()),
    ]);
    for (name, path, body) in [
        (
            "adjustment",
            "adjustments",
            json!({"location_id": showroom, "reason": "damage"}),
        ),
        ("category", "categories", json!({"name": "Chairs"})),
        (
            "supplier",
            "suppliers",
            json!({"name": "Mill", "default_currency": "USD"}),
        ),
        ("customer", "customers", json!({"name": "Naledi"})),
        ("price_list", "price-lists", json!({"name": "Designers"})),
        ("bin", &bins, json!({"row_code": "A", "bay": 1, "level": 1})),
    ] {
        ids.insert(name, create(&owner, path, body).await);
    }
    let sub = json!({"name": "Dining chairs", "parent_id": ids["category"]});
    ids.insert("sub", create(&owner, "categories", sub).await);
    for name in ["plain", "stocked"] {
        let mut item = sku(&format!("REF-{name}"))
            .with("our_barcode", format!("BAR-{name}"))
            .with("name", name)
            .with("design", name)
            .with("fabric", "Oak");
        if name == "stocked" {
            item = item
                .opening(&showroom, 2)
                .with("opening_unit_cost_zar", "9");
        }
        let id = item.create(&owner).await["id"].as_str().unwrap().to_owned();
        owner
            .patch(
                &format!("/api/v1/skus/{id}"),
                json!({"retail_ex_vat": "100"}),
            )
            .await
            .expect(200);
        ids.insert(name, id);
    }
    let quote = json!({
        "customer_id": ids["customer"],
        "lines": [{"description": "Sofa", "sku_id": ids["plain"], "qty": 1}],
    });
    ids.insert("quote", create(&owner, "quotes", quote).await);
    (app, owner, ids)
}

/// Python's `str.format`: `{name}` becomes that record's ID.
fn fill(template: &str, ids: &Ids) -> String {
    ids.iter().fold(template.to_owned(), |text, (name, id)| {
        text.replace(&format!("{{{name}}}"), id)
    })
}

/// `{**base, ...changes}`.
fn with(base: &Value, changes: Value) -> Value {
    let mut merged = base.clone();
    merged
        .as_object_mut()
        .unwrap()
        .extend(changes.as_object().unwrap().clone());
    merged
}

#[actix_web::test]
async fn test_refused_inputs_name_their_reason() {
    let (_app, owner, ids) = setup().await;
    let id = |name: &str| ids[name].as_str();
    let sku = "PATCH skus/{stocked}";
    let kit = "PUT skus/{plain}/bom";
    let new = json!({
        "our_ref": "NEW", "name": "New", "design": "New", "fabric": "Oak",
        "opening_location_id": id("warehouse"), "opening_unit_cost_zar": "9",
    });
    let line = json!({"sku_id": id("stocked"), "qty": 1});
    let sale = json!({"location_id": id("showroom"), "lines": [line], "tender": "cash"});
    let layby = with(
        &sale,
        json!({"customer_id": id("customer"), "due_date": "2030-01-01", "hold_stock": true}),
    );
    let yesterday = shop_today() - Days::new(1);
    let on_account = with(
        &sale,
        json!({"tender": "statement", "customer_id": id("customer")}),
    );
    let (top, under) = ("PATCH categories/{category}", "PATCH categories/{sub}");
    let settings = "PATCH settings";
    let customer = "PATCH customers/{customer}";
    let component = |sku_id: &str| json!({"component_sku_id": sku_id, "qty": 1});
    let twice = [component(id("stocked")), component(id("stocked"))];
    let rows: Vec<(&str, Value, u16, &str)> = vec![
        (
            sku,
            json!({"our_ref": "REF-plain"}),
            409,
            "our_ref already exists",
        ),
        (
            sku,
            json!({"our_barcode": "BAR-plain"}),
            409,
            "our_barcode already exists",
        ),
        (sku, json!({"design": "PLAIN"}), 409, "design"),
        (
            sku,
            json!({"wholesale_ex_vat": "1", "wholesale_inc_vat": "2"}),
            400,
            "Cannot set both",
        ),
        (
            sku,
            json!({"wholesale_ex_vat": "-1"}),
            400,
            "must not be negative",
        ),
        (
            sku,
            json!({"stockist_ex_vat": "1", "stockist_inc_vat": "2"}),
            400,
            "Cannot set both stockist",
        ),
        (
            sku,
            json!({"retail_ex_vat": "-1"}),
            400,
            "retail_ex_vat must not be negative",
        ),
        (sku, json!({"swatch_hex": "red"}), 422, "swatch_hex"),
        (
            "POST skus",
            with(&new, json!({"opening_qty": 0})),
            422,
            "opening_qty",
        ),
        (
            "POST skus",
            with(&new, json!({"carton_count": 0})),
            422,
            "carton_count",
        ),
        (
            "POST skus",
            with(&new, json!({"swatch_hex": "#12"})),
            422,
            "swatch_hex",
        ),
        (
            sku,
            json!({"storefront_hidden": null}),
            400,
            "storefront_hidden must not be null",
        ),
        (
            sku,
            json!({"is_sellable": null}),
            400,
            "is_sellable must not be null",
        ),
        (sku, json!({"carton_count": 0}), 422, "carton_count"),
        (
            sku,
            json!({"preferred_supplier_id": UNKNOWN}),
            404,
            "Supplier not found",
        ),
        (sku, json!({"category": "Nope"}), 422, "Nope"),
        (
            sku,
            json!({"category_id": UNKNOWN}),
            422,
            "Category not found",
        ),
        (
            sku,
            json!({"category_id": id("sub")}),
            422,
            "is a sub-category",
        ),
        (
            sku,
            json!({"subcategory_id": id("sub")}),
            422,
            "Choose a category before",
        ),
        (
            "DELETE skus/{stocked}",
            Value::Null,
            409,
            "Cannot delete a SKU that has stock",
        ),
        (
            kit,
            json!({"lines": [component(id("plain"))]}),
            400,
            "parent SKU",
        ),
        (kit, json!({"lines": twice}), 400, "Duplicate"),
        (
            kit,
            json!({"lines": [component(UNKNOWN)]}),
            404,
            "SKU not found",
        ),
        (settings, json!({}), 400, "No settings fields"),
        (
            settings,
            json!({"max_till_discount_percent": "101"}),
            422,
            "equal to 100",
        ),
        (
            settings,
            json!({"default_receive_location_id": id("showroom")}),
            400,
            "warehouse",
        ),
        (
            settings,
            json!({"till_hold_hours": 0}),
            422,
            "till_hold_hours",
        ),
        (
            settings,
            json!({"till_hold_hours": 25}),
            422,
            "till_hold_hours",
        ),
        (
            settings,
            json!({"till_hold_hours": true}),
            422,
            "till_hold_hours",
        ),
        (
            settings,
            json!({"session_ttl_hours": 0}),
            422,
            "session_ttl_hours",
        ),
        (
            settings,
            json!({"session_ttl_hours": 721}),
            422,
            "session_ttl_hours",
        ),
        (settings, json!({"session_ttl_hours": 24}), 400, "Clerk"),
        ("POST categories", json!({"name": " "}), 422, "name"),
        (
            "POST categories",
            json!({"name": "x".repeat(200)}),
            422,
            "name",
        ),
        (
            customer,
            json!({"price_classification": null}),
            400,
            "cannot be null",
        ),
        (customer, json!({"on_hold": null}), 400, "cannot be null"),
        (
            customer,
            json!({"price_list_id": UNKNOWN}),
            404,
            "not found",
        ),
        (
            "POST price-lists",
            json!({"name": "Designers"}),
            409,
            "already exists",
        ),
        (
            "POST locations/{warehouse}/bins",
            json!({"row_code": "A", "bay": 1, "level": 1}),
            409,
            "already exists",
        ),
        (
            "PATCH locations/{warehouse}/bins/{floor}",
            json!({"is_archived": true}),
            409,
            "default bin",
        ),
        ("PUT quotes/{quote}", json!({"lines": []}), 422, "lines"),
        (
            "POST quotes",
            json!({"lines": [with(&line, json!({"unit_ex_vat": "0"}))]}),
            422,
            "unit_ex_vat",
        ),
        (
            "POST quotes/{quote}/accept",
            json!({"deposit": {"tender": "card"}}),
            422,
            "tender",
        ),
        (
            "GET skus/{stocked}/photo?size=huge",
            Value::Null,
            422,
            "size",
        ),
        (
            "POST stocktakes",
            json!({"location_id": id("warehouse"), "category": "Lamps"}),
            409,
            "No SKUs",
        ),
        (
            "POST transfers",
            json!({"from_location_id": id("warehouse"), "to_location_id": id("warehouse"), "lines": [line]}),
            400,
            "must differ",
        ),
        (
            "POST till/sales",
            with(&sale, json!({"location_id": id("warehouse")})),
            409,
            "showroom",
        ),
        (
            "POST till/sales",
            with(&sale, json!({"lines": [with(&line, json!({"qty": 3}))]})),
            409,
            "Insufficient",
        ),
        (
            "POST till/sales",
            with(&on_account, json!({"due_date": yesterday})),
            400,
            "before the issue date",
        ),
        (
            "POST till/sales",
            with(
                &sale,
                json!({"lines": [with(&line, json!({"discount_percent": "100"}))]}),
            ),
            400,
            "Sale total must be positive",
        ),
        (
            "POST laybys",
            with(&layby, json!({"deposit_amount": "1200"})),
            400,
            "Deposit cannot exceed",
        ),
        (
            "POST adjustments/{adjustment}/lines",
            with(&line, json!({"qty_delta": 1})),
            400,
            "negative",
        ),
        (
            top,
            json!({"shop_category": "kitchens"}),
            422,
            "Unknown shop section 'kitchens'.",
        ),
        (top, json!({"parent_id": id("sub")}), 409, "cannot move"),
        (
            under,
            json!({"shop_category": "bedroom"}),
            422,
            "Only a top-level category",
        ),
        (under, json!({"parent_id": null}), 409, "cannot move"),
    ];
    let mut wrong = BTreeMap::new();
    for (request, body, status, reason) in rows {
        let filled = fill(request, &ids);
        let (method, path) = filled.split_once(' ').unwrap();
        let mut call = owner.request(
            method.parse::<Method>().unwrap(),
            &format!("/api/v1/{path}"),
        );
        if !body.is_null() {
            call = call.json(body.clone());
        }
        let response = call.send().await;
        if response.status() != status || !response.text().contains(reason) {
            let text: String = response.text().chars().take(300).collect();
            wrong.insert(format!("{request} {body}"), (response.status(), text));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[actix_web::test]
async fn test_accepted_edits_are_returned() {
    let (_app, owner, ids) = setup().await;
    for (path, body) in [
        (
            "skus/{plain}",
            json!({
                "our_ref": "REF-new",
                "our_barcode": "BAR-new",
                "name": "New name",
                "design": "New design",
                "carton_count": 3,
                "swatch_hex": "#9b9592",
                "storefront_hidden": true,
                "preferred_supplier_id": ids["supplier"],
                "supplier_ref": "MILL-7",
                "lead_time_days": 21,
                "category_id": ids["category"],
                "subcategory_id": ids["sub"],
            }),
        ),
        (
            "skus/{plain}",
            json!({"preferred_supplier_id": null, "supplier_ref": null}),
        ),
        (
            "skus/{plain}",
            json!({"lead_time_days": null, "category_id": null}),
        ),
        (
            "settings",
            json!({"legal_name": "L", "trading_name": "T", "address": "A", "vat_number": "4"}),
        ),
        ("settings", json!({"till_hold_hours": 5})),
        (
            "categories/{category}",
            json!({"shop_category": "dining-room"}),
        ),
        ("categories/{category}", json!({"shop_category": null})),
        (
            "customers/{customer}",
            json!({"price_classification": "Wholesale"}),
        ),
        (
            "customers/{customer}",
            json!({"on_hold": true, "on_hold_reason": "Late"}),
        ),
    ] {
        let edited = owner
            .patch(&format!("/api/v1/{}", fill(path, &ids)), body.clone())
            .await
            .expect(200);
        for (field, value) in body.as_object().unwrap() {
            assert_eq!(edited.get(field), Some(value), "{path} {field}");
        }
    }
    let quote = format!("/api/v1/quotes/{}", ids["quote"]);
    assert_eq!(owner.delete(&quote).await.status(), 204);
    let plain = format!("/api/v1/skus/{}", ids["plain"]);
    assert_eq!(owner.delete(&plain).await.status(), 204);
    assert_eq!(owner.get(&plain).await.status(), 404);
}

#[actix_web::test]
async fn test_sent_and_cancelled_quotes_cannot_go_back() {
    let (_app, owner, ids) = setup().await;
    for (action, status, state) in [
        ("mark-sent", 200, Some("sent")),
        ("cancel", 200, Some("cancelled")),
        ("mark-sent", 409, None),
        ("cancel", 409, None),
    ] {
        let path = format!("/api/v1/quotes/{}/{action}", ids["quote"]);
        let answer = owner.post(&path, Value::Null).await.expect(status);
        if let Some(state) = state {
            assert_eq!(answer["status"], state);
        }
    }
}

#[actix_web::test]
async fn test_stocktake_barcode_lookup_and_cancel_leave_stock_alone() {
    let (_app, owner, ids) = setup().await;
    let count = json!({"location_id": ids["showroom"]});
    let started = create(&owner, "stocktakes", count.clone()).await;
    let path = format!("/api/v1/stocktakes/{started}");
    let lookup = async |barcode: &str| {
        let path = format!("{path}/lookup");
        owner.post(&path, json!({"barcode": barcode})).await
    };
    assert_eq!(
        lookup("BAR-stocked").await.expect(200)["sku_id"],
        ids["stocked"]
    );
    assert_eq!(lookup("BAR-none").await.status(), 404);
    let cancelled = owner
        .post(&format!("{path}/cancel"), Value::Null)
        .await
        .expect(200);
    assert_eq!(cancelled["status"], "cancelled");
    // The location is free again.
    create(&owner, "stocktakes", count).await;
    let inventory = owner.get("/api/v1/inventory").await.expect(200);
    let found: Vec<_> = inventory
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["sku_id"] == ids["stocked"])
        .map(|row| row["on_hand"].as_f64())
        .collect();
    assert_eq!(found, [Some(2.0)]);
}

#[actix_web::test]
async fn test_price_list_price_is_invoiced_and_paid_once() {
    let (_app, owner, ids) = setup().await;
    let price_list = format!("/api/v1/price-lists/{}", ids["price_list"]);
    owner
        .put(
            &format!("{price_list}/items"),
            json!({"sku_id": ids["plain"], "unit_ex_vat": "80"}),
        )
        .await
        .expect(200);
    let customer = json!({"name": "Zanele", "price_list_id": ids["price_list"]});
    let customer = create(&owner, "customers", customer).await;
    let invoice = create(
        &owner,
        "invoices",
        json!({
            "customer_id": customer,
            "issue_date": shop_today(),
            "lines": [{"description": "Sofa", "sku_id": ids["plain"], "qty": 1}],
        }),
    )
    .await;
    let payment = json!({
        "direction": "in",
        "invoice_id": invoice,
        "amount": "92.00",
        "currency": "ZAR",
        "paid_on": shop_today(),
    });
    create(&owner, "payments", payment.clone()).await; // R80 at 15% VAT, not R100 retail.
    let again = owner.post("/api/v1/payments", payment).await;
    assert_eq!(again.status(), 400);
    assert!(again.text().contains("fully paid"), "{}", again.text());
    let in_use = owner.delete(&price_list).await;
    assert_eq!(in_use.status(), 409, "{}", in_use.text());
}

#[actix_web::test]
async fn test_cost_correction_replaces_the_stock_cost_and_is_audited() {
    let (_app, owner, ids) = setup().await;
    let path = format!("/api/v1/skus/{}", ids["stocked"]);
    let corrected = owner
        .patch(
            &format!("{path}/unit-cost"),
            json!({"location_id": ids["showroom"], "unit_cost_zar": "12.5000"}),
        )
        .await
        .expect(200);
    assert_eq!(corrected["source"], "correction");
    let audit = owner.get(&format!("{path}/cost-audit")).await.expect(200);
    let rows = audit.as_array().unwrap().iter();
    assert_eq!(rows.filter(|row| row["source"] == "correction").count(), 1);
    assert_eq!(
        row(&audit, "source", "correction")["new_cost_zar"],
        "12.5000"
    );
}
