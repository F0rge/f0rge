//! Unified audit hub.

use std::collections::HashSet;

use serde_json::json;

use crate::support::{
    TestApp,
    factories::{
        customers::create_customer,
        invoices::create_invoice,
        ledger::{id_of, list},
        skus::sku,
    },
};

const EVENTS: &str = "/api/v1/audit/events";

#[actix_web::test]
async fn test_till_user_does_not_see_cost_rows() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let warehouse_id = app.location_id(&owner, "Kramerville").await;
    let item = sku("AUDIT-COST")
        .with("name", "Audit cost SKU")
        .with("design", "Audit")
        .with("fabric", "Fabric")
        .with("opening_location_id", warehouse_id.as_str())
        .with("opening_qty", 1)
        .with("opening_unit_cost_zar", "100.00")
        .create(&owner)
        .await;
    owner
        .patch(
            &format!("/api/v1/skus/{}/unit-cost", id_of(&item)),
            json!({"location_id": warehouse_id, "unit_cost_zar": "110.00", "note": "audit hub test"}),
        )
        .await
        .expect(200);

    let till = app.sign_in("till@example.com").await;
    let till_view = till.get(EVENTS).await.expect(200);
    assert!(
        list(&till_view["items"])
            .iter()
            .all(|row| row["source"] != "cost")
    );

    let customer = create_customer(&owner, "Invoice Customer").await;
    let invoice = create_invoice(&owner, &customer, "2026-09-01", "50.00", "Audit merge").await;

    let owner_view = owner.get(EVENTS).await.expect(200);
    let sources: HashSet<&str> = list(&owner_view["items"])
        .iter()
        .map(|row| row["source"].as_str().unwrap())
        .collect();
    assert!(sources.contains("books"));
    assert!(sources.contains("cost"));

    let invoice_id = id_of(&invoice);
    let matched = owner
        .get(&format!("{EVENTS}?source=books&q={invoice_id}&limit=1"))
        .await
        .expect(200);
    assert!(matched["total"].as_i64().unwrap() >= 1);
    assert_eq!(
        matched["items"][0]["href"],
        format!("/invoices/{invoice_id}")
    );
    let costs = owner
        .get(&format!("{EVENTS}?source=cost&q=correction"))
        .await
        .expect(200);
    assert!(costs["total"].as_i64().unwrap() >= 1);
    assert!(
        list(&costs["items"])
            .iter()
            .all(|row| row["source"] == "cost")
    );
}
