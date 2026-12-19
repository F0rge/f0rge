//! F7 actual lead-time stamps and supplier/SKU reports.

use chrono::{DateTime, Days, NaiveDateTime, Utc};
use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{
        ledger::{list, post_empty},
        purchase_orders::{
            land_order, landing_form, order_line, order_path, raise_order, receive_order,
            ship_order,
        },
        purchasing::create_supplier,
        skus::sku,
        values::text,
    },
    row,
};

const BY_SUPPLIER: &str = "/api/v1/reports/supplier-lead-times";
const BY_SKU: &str = "/api/v1/reports/sku-lead-times";

async fn land(client: &Client, order: &Value) {
    let form = landing_form(
        "18.50",
        ["F", "100.00", "USD"],
        ["FR", "10.00", "ZAR"],
        ["CL", "5.00", "USD"],
    );
    land_order(client, order, &form).await.expect(200);
}

async fn receive(app: &TestApp, client: &Client, order: &Value) -> Value {
    let location_id = app.location_id(client, "Kramerville").await;
    receive_order(client, order, &location_id).await.expect(200)
}

/// An open order for one new SKU from a new supplier. Returns the order, SKU and supplier ID.
async fn open_order(client: &Client, supplier: &str, our_ref: &str) -> (Value, Value, String) {
    let supplier_id = create_supplier(client, supplier).await;
    let item = sku(our_ref).create(client).await;
    let order = order_one(client, &supplier_id, &item).await;
    (order, item, supplier_id)
}

async fn order_one(client: &Client, supplier_id: &str, item: &Value) -> Value {
    raise_order(client, supplier_id, json!([order_line(item, 1, "40.00")])).await
}

/// Ships, lands and receives an order. Returns it as received.
async fn complete(app: &TestApp, client: &Client, order: &Value) -> Value {
    ship_order(client, order).await;
    land(client, order).await;
    receive(app, client, order).await
}

fn noon(date: &str) -> DateTime<Utc> {
    format!("{date}T12:00:00Z").parse().unwrap()
}

/// Says the order was placed this many days before it arrived, and forgets when it landed.
fn set_clock(
    app: &TestApp,
    order: &Value,
    days: u64,
    received: DateTime<Utc>,
    water: Option<DateTime<Utc>>,
) {
    let ordered = received - Days::new(days);
    let changed = app.sql(
        "UPDATE purchase_orders SET ordered_at = $2::timestamptz, received_at = $3::timestamptz,
                on_water_at = nullif($4, '')::timestamptz, landed_at = NULL
         WHERE id = $1::uuid",
        &[
            text(&order["id"]),
            &ordered.to_rfc3339(),
            &received.to_rfc3339(),
            &water.map(|at| at.to_rfc3339()).unwrap_or_default(),
        ],
    );
    assert_eq!(changed, 1);
}

/// The time without its zone: every one of them is UTC.
fn instant(value: &Value) -> NaiveDateTime {
    let words = text(value);
    let naive = words.strip_suffix('Z').unwrap_or(words);
    naive
        .parse()
        .unwrap_or_else(|cause| panic!("{cause}: {words}"))
}

#[actix_web::test]
async fn test_create_on_water_land_receive_stores_four_timestamps() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (order, ..) = open_order(&owner, "Lead Stamp Supplier", "LEAD-STAMP").await;
    let body = complete(&app, &owner, &order).await;
    for stamp in ["ordered_at", "on_water_at", "landed_at", "received_at"] {
        assert!(body[stamp].is_string(), "{stamp}: {body}");
    }
    assert_eq!(instant(&body["ordered_at"]), instant(&body["created_at"]));
}

#[actix_web::test]
async fn test_first_write_wins_second_receive_409() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (order, ..) = open_order(&owner, "Lead First Write", "LEAD-FIRST").await;
    let path = order_path(&order);
    let stamped_water = ship_order(&owner, &order).await["on_water_at"].clone();
    let second_water = post_empty(&owner, &format!("{path}/on-water")).await;
    assert_eq!(second_water.status(), 409);
    let still_water = owner.get(&path).await.json();
    assert_eq!(still_water["on_water_at"], stamped_water);

    land(&owner, &order).await;
    let stamped_received = receive(&app, &owner, &order).await["received_at"].clone();
    let location_id = app.location_id(&owner, "Kramerville").await;
    let again = receive_order(&owner, &order, &location_id).await;
    assert_eq!(again.status(), 409);
    let after = owner.get(&path).await.json();
    assert_eq!(after["received_at"], stamped_received);
}

#[actix_web::test]
async fn test_median_10_20_100_via_reports() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (first, item, supplier_id) = open_order(&owner, "Lead Median Supplier", "LEAD-MED-A").await;
    complete(&app, &owner, &first).await;
    let second = order_one(&owner, &supplier_id, &item).await;
    complete(&app, &owner, &second).await;
    let third = order_one(&owner, &supplier_id, &item).await;
    complete(&app, &owner, &third).await;
    for (order, days, received) in [
        (&first, 100, "2026-01-10"),
        (&second, 20, "2026-02-10"),
        (&third, 10, "2026-03-10"),
    ] {
        let received = noon(received);
        let water = received - Days::new(days - 2);
        set_clock(&app, order, days, received, Some(water));
    }

    let report = owner.get(BY_SUPPLIER).await.expect(200);
    let line = row(&report["lines"], "supplier_id", &supplier_id);
    assert_eq!(line["n"], 3);
    assert_eq!(line["median_days"].as_f64(), Some(20.0));
    assert_eq!(line["median_last_3_days"].as_f64(), Some(20.0));
    assert_eq!(line["median_water_days"].as_f64(), Some(18.0));
    assert!(line["p90_days"].is_number(), "{line}");

    let report = owner.get(BY_SKU).await.expect(200);
    let sku_id = text(&item["id"]);
    let line = row(&report["lines"], "sku_id", sku_id);
    assert_eq!(line["n"], 3);
    assert_eq!(line["median_days"].as_f64(), Some(20.0));
    let one = owner.get(&format!("{BY_SKU}?sku_id={sku_id}")).await;
    assert_eq!(one.json(), json!({"lines": [line]}));
}

#[actix_web::test]
async fn test_median_last_3_uses_newest_three() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (first, item, supplier_id) = open_order(&owner, "Lead Last3 Supplier", "LEAD-L3-A").await;
    complete(&app, &owner, &first).await;
    let mut orders = vec![first];
    for _ in 0..3 {
        let order = order_one(&owner, &supplier_id, &item).await;
        complete(&app, &owner, &order).await;
        orders.push(order);
    }
    let clocks = [
        (100, "2026-01-10"),
        (40, "2026-02-10"),
        (20, "2026-03-10"),
        (10, "2026-04-10"),
    ];
    for (order, (days, received)) in orders.iter().zip(clocks) {
        set_clock(&app, order, days, noon(received), None);
    }

    let report = owner.get(BY_SUPPLIER).await.json();
    let line = row(&report["lines"], "supplier_id", &supplier_id);
    assert_eq!(line["n"], 4);
    assert_eq!(line["median_days"].as_f64(), Some(30.0));
    assert_eq!(line["median_last_3_days"].as_f64(), Some(20.0));
    assert_eq!(line.get("median_water_days"), Some(&Value::Null));
}

#[actix_web::test]
async fn test_incomplete_and_missing_received_at_omitted() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (_, open_sku, open_supplier) =
        open_order(&owner, "Lead Incomplete Open", "LEAD-OPEN").await;
    let (water, _, water_supplier) =
        open_order(&owner, "Lead Incomplete Water", "LEAD-WATER").await;
    ship_order(&owner, &water).await;
    let (historic, historic_sku, historic_supplier) =
        open_order(&owner, "Lead Incomplete Historic", "LEAD-HIST").await;
    complete(&app, &owner, &historic).await;
    let changed = app.sql(
        "UPDATE purchase_orders SET received_at = NULL WHERE id = $1::uuid",
        &[text(&historic["id"])],
    );
    assert_eq!(changed, 1);

    let report = owner.get(BY_SUPPLIER).await.expect(200);
    for line in list(&report["lines"]) {
        for supplier in [&open_supplier, &water_supplier, &historic_supplier] {
            assert_ne!(text(&line["supplier_id"]), supplier);
        }
    }
    let report = owner.get(BY_SKU).await.json();
    for line in list(&report["lines"]) {
        for item in [&open_sku, &historic_sku] {
            assert_ne!(line["sku_id"], item["id"]);
        }
    }
}

#[actix_web::test]
async fn test_warehouse_can_read_lead_time_reports() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (order, ..) = open_order(&owner, "Lead Warehouse Supplier", "LEAD-WH").await;
    complete(&app, &owner, &order).await;

    let warehouse = app.sign_in("warehouse@example.com").await;
    warehouse.get(BY_SUPPLIER).await.expect(200);
    let csv = warehouse.get(&format!("{BY_SKU}/csv")).await;
    assert_eq!(csv.status(), 200, "{}", csv.text());
    assert!(csv.header("content-type").unwrap().starts_with("text/csv"));
    assert!(csv.text().contains("manual_lead_time_days"));
}

#[actix_web::test]
async fn test_sku_lead_time_queries_are_constant_when_received_rows_grow() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (first, _, supplier) =
        open_order(&owner, "Lead Report Growth Supplier", "LEAD-GROW-01").await;
    complete(&app, &owner, &first).await;
    app.take_statements();
    let before = owner.get(BY_SKU).await.expect(200);
    let first_count = app.take_statements().len();
    assert_eq!(list(&before["lines"]).len(), 1);
    for n in 2..=6 {
        let item = sku(&format!("LEAD-GROW-{n:02}")).create(&owner).await;
        let order = order_one(&owner, &supplier, &item).await;
        complete(&app, &owner, &order).await;
    }
    app.take_statements();
    let after = owner.get(BY_SKU).await.expect(200);
    let grown_count = app.take_statements().len();
    assert_eq!(list(&after["lines"]).len(), 6);
    assert!(list(&after["lines"]).iter().all(|line| line["n"] == 1));
    if std::env::var_os("FO_BRIDGE").is_none() {
        assert!(first_count > 0);
        assert_eq!(grown_count, first_count);
    }
}
