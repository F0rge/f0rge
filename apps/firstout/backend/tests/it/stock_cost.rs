//! Cost of goods out equals cost restocked back: a stock movement returns what it consumed.
//!
//! Each flow receives stock at a different cost between the stock leaving and coming back,
//! so the location's average moves underneath it. That is the case that booked the wrong
//! cost before.

use rust_decimal::Decimal;
use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{
        accounts::balance,
        rows::{column, create},
        skus::sku,
        stock::{add_receipt, average_cost, on_hand_at},
    },
    row,
};

const COGS: &str = "5000";

/// A SKU at R1000 retail with this stock in the showroom. Returns the SKU and the showroom.
async fn sku_in_showroom(
    app: &TestApp,
    client: &Client,
    our_ref: &str,
    quantity: &str,
    cost: &str,
) -> (String, String) {
    let showroom = app.location_id(client, "Bedfordview").await;
    let item = sku(our_ref).create(client).await;
    let sku_id = item["id"].as_str().unwrap().to_owned();
    client
        .patch(
            &format!("/api/v1/skus/{sku_id}"),
            json!({"retail_ex_vat": "1000.00"}),
        )
        .await
        .expect(200);
    add_receipt(app, &sku_id, &showroom, None, quantity, cost);
    (sku_id, showroom)
}

/// Returns the one line of an invoice to stock. Gives the invoice line's ID.
async fn restock_return(
    app: &TestApp,
    client: &Client,
    invoice_id: &Value,
    location_id: &str,
) -> String {
    let line = app.value(
        "SELECT to_jsonb(id) AS value FROM invoice_lines WHERE invoice_id = $1::uuid",
        &[invoice_id.as_str().unwrap()],
    );
    let returned = create(
        client,
        "returns",
        json!({
            "invoice_id": invoice_id,
            "location_id": location_id,
            "reason": "damaged",
            "disposition": "restock",
            "lines": [{"invoice_line_id": line, "qty": 1}],
        }),
    )
    .await;
    client
        .post(&format!("/api/v1/returns/{returned}/complete"), Value::Null)
        .await
        .expect(200);
    line.as_str().unwrap().to_owned()
}

async fn layby(client: &Client, sku_id: &str, location_id: &str) -> String {
    let customer = create(client, "customers", json!({"name": "Cost Customer"})).await;
    create(
        client,
        "laybys",
        json!({
            "customer_id": customer,
            "location_id": location_id,
            "due_date": "2030-12-31",
            "hold_stock": true,
            "deposit_amount": "1150.00",
            "tender": "cash",
            "lines": [{"sku_id": sku_id, "qty": 1}],
        }),
    )
    .await
}

async fn sell_one(client: &Client, sku_id: &str, location_id: &str) -> Value {
    let line = json!({"sku_id": sku_id, "qty": 1});
    let sale = json!({"location_id": location_id, "lines": [line], "tender": "cash"});
    client.post("/api/v1/till/sales", sale).await.expect(201)
}

/// Python reads the `StockCost` that `apply_outgoing_qty` returns. Here it shows in what a
/// damage adjustment of one unit books: the quantity that left, the cost in the audit row
/// and the amount on cost of goods.
#[actix_web::test]
async fn test_outgoing_returns_the_cost_it_consumed() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (sku_id, showroom) = sku_in_showroom(&app, &owner, "COST-OUT", "3", "10.0050").await;
    let damage = async || {
        let draft = json!({"location_id": showroom, "reason": "damage"});
        let path = format!(
            "/api/v1/adjustments/{}",
            create(&owner, "adjustments", draft).await
        );
        let line = json!({"sku_id": sku_id, "qty_delta": -1});
        owner.post(&format!("{path}/lines"), line).await.expect(201);
        owner.post(&format!("{path}/complete"), Value::Null).await
    };

    let before = balance(&owner, COGS).await;
    damage().await.expect(200);
    assert_eq!(on_hand_at(&owner, &sku_id, &showroom).await, Some(2.0));
    let audit = owner
        .get(&format!("/api/v1/skus/{sku_id}/cost-audit"))
        .await
        .expect(200);
    let taken = row(&audit, "source", "adjustment");
    assert_eq!(taken["old_cost_zar"], "10.0050");
    assert_eq!(taken["new_cost_zar"], "10.0050");
    // Rounded once, half-up to the cent.
    let booked = balance(&owner, COGS).await - before;
    assert_eq!(booked, Decimal::new(1001, 2));
    assert_eq!(average_cost(&app, &sku_id, &showroom), "10.0050");

    app.sql(
        "UPDATE location_stock SET unit_cost_zar = NULL WHERE sku_id = $1::uuid",
        &[&sku_id],
    );
    let refused = damage().await;
    assert_eq!(refused.status(), 400, "{}", refused.text());
    assert!(refused.detail().contains("unit cost required"));
}

#[actix_web::test]
async fn test_layby_hold_complete_return_books_the_hold_cost() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (sku_id, showroom) = sku_in_showroom(&app, &owner, "COST-LAYBY", "1", "100.00").await;
    let layby_id = layby(&owner, &sku_id, &showroom).await;
    let held = app.value(
        "SELECT to_jsonb(hold_unit_cost_zar::text) AS value FROM layby_lines WHERE layby_id = $1::uuid",
        &[&layby_id],
    );
    assert_eq!(held, "100.0000");

    // The shelf is empty after the hold; the next unit costs three times as much.
    add_receipt(&app, &sku_id, &showroom, None, "1", "300.00");
    let before = balance(&owner, COGS).await;
    let completed = owner
        .post(&format!("/api/v1/laybys/{layby_id}/complete"), Value::Null)
        .await
        .expect(200);
    assert_eq!(balance(&owner, COGS).await - before, Decimal::from(100));

    let before = balance(&owner, COGS).await;
    let line = restock_return(&app, &owner, &completed["invoice_id"], &showroom).await;
    assert_eq!(
        column(&app, "invoice_lines", "unit_cost_zar", &line),
        "100.0000"
    );
    assert_eq!(balance(&owner, COGS).await - before, Decimal::from(-100));
    // One unit at 300 and the returned one at the 100 it left at.
    assert_eq!(average_cost(&app, &sku_id, &showroom), "200.0000");
}

#[actix_web::test]
async fn test_layby_cancel_restocks_at_the_hold_cost() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (sku_id, showroom) =
        sku_in_showroom(&app, &owner, "COST-LAYBY-CANCEL", "1", "100.00").await;
    let layby_id = layby(&owner, &sku_id, &showroom).await;
    add_receipt(&app, &sku_id, &showroom, None, "1", "300.00");

    owner
        .post(&format!("/api/v1/laybys/{layby_id}/cancel"), Value::Null)
        .await
        .expect(200);
    assert_eq!(average_cost(&app, &sku_id, &showroom), "200.0000");
}

#[actix_web::test]
async fn test_till_sale_return_restocks_at_the_cost_the_sale_booked() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (sku_id, showroom) = sku_in_showroom(&app, &owner, "COST-TILL", "1", "100.00").await;
    let before = balance(&owner, COGS).await;
    let sale = sell_one(&owner, &sku_id, &showroom).await;
    assert_eq!(balance(&owner, COGS).await - before, Decimal::from(100));

    add_receipt(&app, &sku_id, &showroom, None, "1", "300.00");
    let before = balance(&owner, COGS).await;
    let line = restock_return(&app, &owner, &sale["invoice_id"], &showroom).await;
    assert_eq!(
        column(&app, "invoice_lines", "unit_cost_zar", &line),
        "100.0000"
    );
    assert_eq!(balance(&owner, COGS).await - before, Decimal::from(-100));
    assert_eq!(average_cost(&app, &sku_id, &showroom), "200.0000");
}

/// Deferred one release so a rolled-back image can read "till"; the follow-up flips this.
#[actix_web::test]
async fn test_till_sale_writes_no_cost_audit_row_yet() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (sku_id, showroom) = sku_in_showroom(&app, &owner, "COST-TILL-AUDIT", "1", "100.00").await;
    sell_one(&owner, &sku_id, &showroom).await;

    let audit = owner
        .get(&format!("/api/v1/skus/{sku_id}/cost-audit"))
        .await
        .expect(200);
    let rows = audit.as_array().unwrap();
    assert!(rows.iter().all(|row| row["source"] != "till"), "{audit}");
}
