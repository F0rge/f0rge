//! Exact stock movement through real APIs, with deliberate whole-item boundaries.

use chrono::Utc;
use firstout_backend::domain::quantity::Quantity;
use rust_decimal::Decimal;
use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{
        accounts::decimal,
        purchasing::MINIMAL_PDF,
        rows::{column, create, insert},
        skus::sku,
        stock::{average_cost, default_bin, inventory_row},
        transfers::complete_transfer,
    },
    row,
};

/// A SKU with this much opening stock at a location, or without any for `"0"`.
async fn fractional_sku(
    client: &Client,
    quantity: &str,
    suffix: &str,
    location_id: &str,
) -> String {
    let our_ref = format!("FRACTION-{suffix}");
    let mut item = sku(&our_ref)
        .with("our_barcode", our_ref.as_str())
        .with("name", format!("Fractional {suffix}"))
        .with("design", format!("Fractional {suffix}"))
        .with("fabric", "Exact stock");
    if quantity != "0" {
        item = item.opening(location_id, quantity);
    }
    item.create(client).await["id"].as_str().unwrap().to_owned()
}

async fn on_hand(client: &Client, sku_id: &str) -> Option<f64> {
    inventory_row(client, sku_id).await["on_hand"].as_f64()
}

async fn act(client: &Client, path: &str) -> Value {
    client
        .post(&format!("/api/v1/{path}"), Value::Null)
        .await
        .expect(200)
}

#[actix_web::test]
async fn test_fraction_survives_stock_bin_cost_report_and_home_reads() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location_id = app.location_id(&owner, "Kramerville").await;
    let sku_id = fractional_sku(&owner, "0.25", "STOCK", &location_id).await;
    let get = async |path: &str| owner.get(&format!("/api/v1/{path}")).await.expect(200);

    // `as_f64` is `None` for a string: quantities are JSON numbers.
    let stock = inventory_row(&owner, &sku_id).await;
    assert_eq!(stock["on_hand"].as_f64(), Some(0.25));
    assert_eq!(
        stock["locations"][0]["bins"][0]["on_hand"].as_f64(),
        Some(0.25)
    );
    assert_eq!(decimal(&stock["unit_cost_zar"]), Decimal::from(100));
    for table in ["location_stock", "bin_stock"] {
        let stored = app.value(
            &format!(
                "SELECT to_jsonb(on_hand::text) AS value FROM {table} WHERE sku_id = $1::uuid"
            ),
            &[&sku_id],
        );
        assert_eq!(stored, "0.2500", "{table}");
    }
    let by_bin = get("stock/by-bin").await;
    let item = row(&by_bin["items"], "sku_id", &sku_id);
    assert_eq!(item["on_hand"].as_f64(), Some(0.25));
    let valuation = get("reports/stock-valuation").await;
    let line = row(&valuation["lines"], "sku_id", &sku_id);
    assert_eq!(line["on_hand"].as_f64(), Some(0.25));
    assert_eq!(decimal(&line["value_zar"]), Decimal::from(25));
    assert_eq!(get("home").await["on_hand_qty"].as_f64(), Some(0.25));
    let aged = get("reports/aged-stock").await;
    assert_eq!(aged["total_qty"].as_f64(), Some(0.25));
}

#[actix_web::test]
async fn test_fractional_adjustment_adds_exact_delta() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location_id = app.location_id(&owner, "Kramerville").await;
    let sku_id = fractional_sku(&owner, "0.25", "STOCK", &location_id).await;
    let draft = json!({"location_id": location_id, "reason": "opening"});
    let path = format!("adjustments/{}", create(&owner, "adjustments", draft).await);
    let line = owner
        .post(
            &format!("/api/v1/{path}/lines"),
            json!({"sku_id": sku_id, "qty_delta": "0.125", "unit_cost_zar": "100"}),
        )
        .await
        .expect(201);
    assert_eq!(line["current_qty"].as_f64(), Some(0.25));
    assert_eq!(line["new_qty"].as_f64(), Some(0.375));
    let done = act(&owner, &format!("{path}/complete")).await;
    assert_eq!(done["lines"][0]["qty_delta"].as_f64(), Some(0.125));
    assert_eq!(on_hand(&owner, &sku_id).await, Some(0.375));
}

#[actix_web::test]
async fn test_fractional_count_completes_exact_difference() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location_id = app.location_id(&owner, "Kramerville").await;
    let sku_id = fractional_sku(&owner, "0.25", "STOCK", &location_id).await;
    let started = owner
        .post("/api/v1/stocktakes", json!({"location_id": location_id}))
        .await
        .expect(201);
    let line = row(&started["lines"], "sku_id", &sku_id);
    assert_eq!(line["expected_qty"].as_f64(), Some(0.25));
    let path = format!("stocktakes/{}", started["id"].as_str().unwrap());
    let counted = owner
        .patch(
            &format!("/api/v1/{path}/lines/{}", line["id"].as_str().unwrap()),
            json!({"counted_qty": "0.375"}),
        )
        .await
        .expect(200);
    assert_eq!(counted["variance"].as_f64(), Some(0.125));
    act(&owner, &format!("{path}/complete")).await;
    assert_eq!(on_hand(&owner, &sku_id).await, Some(0.375));
}

#[actix_web::test]
async fn test_fractional_transfer_preserves_sum_and_bin_rollups() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let from = app.location_id(&owner, "Kramerville").await;
    let to = app.location_id(&owner, "Bedfordview").await;
    let sku_id = fractional_sku(&owner, "0.25", "STOCK", &from).await;
    let draft = json!({
        "from_location_id": from,
        "to_location_id": to,
        "lines": [{"sku_id": sku_id, "qty": "0.125"}],
    });
    let path = format!("transfers/{}", create(&owner, "transfers", draft).await);
    let dispatched = act(&owner, &format!("{path}/dispatch")).await;
    let line = &dispatched["lines"][0];
    assert_eq!(line["qty_dispatched"].as_f64(), Some(0.125));
    owner
        .post(
            &format!("/api/v1/{path}/receive"),
            json!({"lines": [{"line_id": line["id"], "qty_received": "0.125"}]}),
        )
        .await
        .expect(200);
    let stock = inventory_row(&owner, &sku_id).await;
    assert_eq!(stock["on_hand"].as_f64(), Some(0.25));
    let places = stock["locations"].as_array().unwrap();
    assert_eq!(places.len(), 2);
    for location_id in [&from, &to] {
        let place = row(&stock["locations"], "location_id", location_id);
        assert_eq!(place["on_hand"].as_f64(), Some(0.125));
        let bins = place["bins"].as_array().unwrap().iter();
        let total: f64 = bins.map(|bin| bin["on_hand"].as_f64().unwrap()).sum();
        assert_eq!(total, 0.125); // exact in binary
    }
}

#[actix_web::test]
async fn test_real_po_receipt_preserves_unknown_existing_cost_but_prices_fresh_stock() {
    for old_unknown in [true, false] {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let location_id = app.location_id(&owner, "Kramerville").await;
        let opening = if old_unknown { "3" } else { "0" };
        let sku_id = fractional_sku(&owner, opening, "RECEIPT-COST", &location_id).await;
        if old_unknown {
            app.sql(
                "UPDATE location_stock SET unit_cost_zar = NULL WHERE sku_id = $1::uuid",
                &[&sku_id],
            );
        }
        let supplier = json!({"name": "Receipt source supplier", "default_currency": "ZAR"});
        let supplier_id = create(&owner, "suppliers", supplier).await;
        let order = json!({
            "supplier_id": supplier_id,
            "lines": [{"sku_id": sku_id, "qty": 1, "factory_unit_amount": "100"}],
        });
        let order_id = create(&owner, "purchase-orders", order).await;
        act(&owner, &format!("purchase-orders/{order_id}/on-water")).await;
        // Python lands 100 + 0 + 0. Production refuses a landing bill of zero
        // (`ck_landing_bills_amount`), so the same R100 is split over the three.
        let landing = [
            ("fx_to_zar", "1"),
            ("factory_invoice_number", "F"),
            ("factory_amount", "98"),
            ("factory_currency", "ZAR"),
            ("freight_invoice_number", "FR"),
            ("freight_amount", "1"),
            ("freight_currency", "ZAR"),
            ("clearance_invoice_number", "CL"),
            ("clearance_amount", "1"),
            ("clearance_currency", "ZAR"),
        ];
        let files = ["factory_file", "freight_file", "clearance_file"]
            .map(|name| (name, "fixture.pdf", "application/pdf", MINIMAL_PDF));
        owner
            .request(
                actix_web::http::Method::POST,
                &format!("/api/v1/purchase-orders/{order_id}/land"),
            )
            .multipart(&landing, &files)
            .send()
            .await
            .expect(200);
        let receipt = json!({"purchase_order_id": order_id, "location_id": location_id});
        owner.post("/api/v1/receive", receipt).await.expect(200);

        let inventory = inventory_row(&owner, &sku_id).await;
        let stored = average_cost(&app, &sku_id, &location_id);
        if old_unknown {
            assert_eq!(inventory["on_hand"].as_f64(), Some(4.0));
            assert_eq!(stored, Value::Null);
            assert_eq!(inventory.get("unit_cost_zar"), Some(&Value::Null));
        } else {
            assert_eq!(inventory["on_hand"].as_f64(), Some(1.0));
            assert_eq!(stored, "100.0000");
            assert_eq!(decimal(&inventory["unit_cost_zar"]), Decimal::from(100));
        }
    }
}

#[actix_web::test]
async fn test_real_known_cost_transfer_into_unknown_balance_keeps_cost_unknown() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let from = app.location_id(&owner, "Kramerville").await;
    let to = app.location_id(&owner, "Bedfordview").await;
    let sku_id = fractional_sku(&owner, "2", "TRANSFER-UNKNOWN", &from).await;
    let stock_id = insert(
        &app,
        "location_stock",
        json!({"sku_id": sku_id, "location_id": to, "on_hand": 3, "unit_cost_zar": null}),
    );
    insert(
        &app,
        "bin_stock",
        json!({"sku_id": sku_id, "bin_id": default_bin(&app, &to), "on_hand": 3}),
    );
    complete_transfer(&owner, &from, &to, &sku_id, 1).await;
    assert_eq!(
        column(&app, "location_stock", "on_hand", &stock_id),
        "4.0000"
    );
    assert_eq!(average_cost(&app, &sku_id, &to), Value::Null);
}

#[actix_web::test]
async fn test_stock_write_apis_reject_precision_and_nonfinite_without_mutation() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location_id = app.location_id(&owner, "Kramerville").await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let sku_id = fractional_sku(&owner, "0.25", "STOCK", &location_id).await;
    for value in ["0.12345", "NaN", "Infinity", "-Infinity", "10000000000"] {
        let stocktake = owner
            .post("/api/v1/stocktakes", json!({"location_id": location_id}))
            .await
            .expect(201);
        let path = format!("stocktakes/{}", stocktake["id"].as_str().unwrap());
        let line = row(&stocktake["lines"], "sku_id", &sku_id)["id"]
            .as_str()
            .unwrap();
        let count = json!({"counted_qty": value});
        owner
            .patch(&format!("/api/v1/{path}/lines/{line}"), count)
            .await
            .expect(422);
        act(&owner, &format!("{path}/cancel")).await;

        let draft = json!({"location_id": location_id, "reason": "opening"});
        let adjustment = create(&owner, "adjustments", draft).await;
        owner
            .post(
                &format!("/api/v1/adjustments/{adjustment}/lines"),
                json!({"sku_id": sku_id, "qty_delta": value, "unit_cost_zar": "100"}),
            )
            .await
            .expect(422);
        owner
            .post(
                "/api/v1/transfers",
                json!({
                    "from_location_id": location_id,
                    "to_location_id": showroom,
                    "lines": [{"sku_id": sku_id, "qty": value}],
                }),
            )
            .await
            .expect(422);
        assert_eq!(on_hand(&owner, &sku_id).await, Some(0.25), "{value}");
    }
}

#[actix_web::test]
async fn test_fractional_overdraw_rolls_back_and_nonnegative_count_is_enforced() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location_id = app.location_id(&owner, "Kramerville").await;
    let sku_id = fractional_sku(&owner, "0.25", "STOCK", &location_id).await;
    let draft = json!({"location_id": location_id, "reason": "damage"});
    let path = format!(
        "/api/v1/adjustments/{}",
        create(&owner, "adjustments", draft).await
    );
    let line = json!({"sku_id": sku_id, "qty_delta": "-0.375"});
    owner.post(&format!("{path}/lines"), line).await.expect(201);
    let failed = owner.post(&format!("{path}/complete"), Value::Null).await;
    assert_eq!(failed.status(), 409);
    assert_eq!(on_hand(&owner, &sku_id).await, Some(0.25));
    let stocktake = owner
        .post("/api/v1/stocktakes", json!({"location_id": location_id}))
        .await
        .expect(201);
    let line = row(&stocktake["lines"], "sku_id", &sku_id)["id"]
        .as_str()
        .unwrap();
    let negative = owner
        .patch(
            &format!(
                "/api/v1/stocktakes/{}/lines/{line}",
                stocktake["id"].as_str().unwrap()
            ),
            json!({"counted_qty": "-0.125"}),
        )
        .await;
    assert_eq!(negative.status(), 422);
}

#[actix_web::test]
async fn test_whole_till_sale_consumes_one_and_retains_fraction() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location_id = app.location_id(&owner, "Bedfordview").await;
    let sku_id = fractional_sku(&owner, "1.25", "STOCK", &location_id).await;
    owner
        .patch(
            &format!("/api/v1/skus/{sku_id}"),
            json!({"retail_inc_vat": "115"}),
        )
        .await
        .expect(200);
    let sale = |quantity: Value| {
        let line = json!({"sku_id": sku_id, "qty": quantity});
        let body = json!({"location_id": location_id, "tender": "cash", "lines": [line]});
        owner.post("/api/v1/till/sales", body)
    };
    let sold = sale(json!(1)).await.expect(201);
    assert_eq!(sold["location"]["on_hand"].as_f64(), Some(0.25));
    assert_eq!(on_hand(&owner, &sku_id).await, Some(0.25));
    assert_eq!(sale(json!("0.25")).await.status(), 422);
}

#[actix_web::test]
async fn test_fractional_purchase_history_responses_reload_without_truncation() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let get = async |path: String| owner.get(&format!("/api/v1/{path}")).await.expect(200);
    let supplier = json!({"name": "Fraction archive supplier", "default_currency": "ZAR"});
    let supplier_id = create(&owner, "suppliers", supplier).await;
    let order = owner
        .post(
            "/api/v1/purchase-orders",
            json!({
                "supplier_id": supplier_id,
                "lines": [{"description": "Fraction source", "qty": 1, "factory_unit_amount": "100"}],
            }),
        )
        .await
        .expect(201);
    let bill = owner
        .post(
            "/api/v1/bills",
            json!({
                "supplier_id": supplier_id,
                "supplier_ref": "FRACTION-HISTORY",
                "issue_date": Utc::now().date_naive(),
                "currency": "ZAR",
                "lines": [{"description": "Fraction history", "qty": 1, "unit_amount": "100"}],
            }),
        )
        .await
        .expect(201);
    let id = |record: &Value| record["id"].as_str().unwrap().to_owned();
    for (document, lines, record, quantity) in [
        ("purchase_orders", "po_lines", &order, "4.576"),
        ("bills", "bill_lines", &bill, "-3.125"),
    ] {
        app.sql(
            &format!("UPDATE {document} SET is_archive = true WHERE id = $1::uuid"),
            &[&id(record)],
        );
        app.sql(
            &format!("UPDATE {lines} SET qty = $2::numeric WHERE id = $1::uuid"),
            &[&id(&record["lines"][0]), quantity],
        );
    }
    let stored = |table: &str, record: &Value| column(&app, table, "qty", &id(&record["lines"][0]));
    assert_eq!(stored("po_lines", &order), "4.5760");
    assert_eq!(stored("bill_lines", &bill), "-3.1250");
    let order = get(format!("purchase-orders/{}", id(&order))).await;
    assert_eq!(order["lines"][0]["qty"].as_f64(), Some(4.576));
    let reloaded = get(format!("bills/{}", id(&bill))).await;
    assert_eq!(reloaded["lines"][0]["qty"].as_f64(), Some(-3.125));
    let history = get("history/purchases".into()).await;
    let entry = row(&history["items"], "bill_id", bill["id"].as_str().unwrap());
    assert_eq!(entry["qty"].as_f64(), Some(-3.125));
}

#[test]
fn test_quantity_totals_accept_multiple_maximum_cells_and_keep_json_numbers() {
    let cell: Decimal = "9999999999.9999".parse().unwrap();
    let total = cell + cell;
    assert_eq!(total, "19999999999.9998".parse().unwrap());
    let json = serde_json::to_string(&Quantity(total)).unwrap();
    assert_eq!(json.parse::<Decimal>().unwrap(), total);
}
