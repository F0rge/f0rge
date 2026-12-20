//! V2-S7 home hub KPI tests.

use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{customers::create_customer, invoices::create_invoice, skus::sku},
    row,
};

async fn home(client: &Client) -> Value {
    client.get("/api/v1/home").await.expect(200)
}

#[actix_web::test]
async fn test_draft_return_increments_open_returns_count() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer_id = create_customer(&owner, "Home KPI Return Customer").await;
    let invoice = create_invoice(&owner, &customer_id, "2026-09-01", "500.00", "Consulting").await;
    let bedford = app.location_id(&owner, "Bedfordview").await;

    assert_eq!(home(&owner).await["open_returns_count"], 0);

    let body = json!({
        "invoice_id": invoice["id"],
        "location_id": bedford,
        "reason": "damaged",
        "disposition": "write_off",
        "lines": [{"invoice_line_id": invoice["lines"][0]["id"], "qty": 1}],
    });
    let created = owner.post("/api/v1/returns", body).await.expect(201);
    assert_eq!(created["status"], "draft");

    assert_eq!(home(&owner).await["open_returns_count"], 1);
}

#[actix_web::test]
async fn test_low_stock_attention_order_links_to_reorder() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location_id = app.location_id(&owner, "Kramerville").await;
    sku("HOME-ORDER-REF")
        .opening(&location_id, 2)
        .with("opening_unit_cost_zar", "50.00")
        .create(&owner)
        .await;

    let home = home(&owner).await;
    let low = row(&home["needs_attention"], "kind", "low_stock");
    assert_eq!(low["href"], "/reorder");
    assert_eq!(low["status"], "2.0000 on hand");
}
