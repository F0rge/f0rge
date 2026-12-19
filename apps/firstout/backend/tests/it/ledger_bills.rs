//! S6 supplier bill tests.

use serde_json::json;

use crate::support::{TestApp, factories::ledger::account_balances};

#[actix_web::test]
async fn test_create_bill_posts_inventory_and_ap() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = owner
        .post(
            "/api/v1/suppliers",
            json!({"name": "Bill Supplier", "default_currency": "USD"}),
        )
        .await
        .expect(201);
    let body = owner
        .post(
            "/api/v1/bills",
            json!({
                "supplier_id": supplier["id"],
                "supplier_ref": "FAC-88",
                "issue_date": "2026-09-01",
                "currency": "USD",
                "fx_to_zar": "18.00",
                "lines": [{"description": "Factory invoice", "qty": 1, "unit_amount": "100.00"}],
            }),
        )
        .await
        .expect(201);
    assert_eq!(body["bill_number"], "BILL-0001");
    assert_eq!(body["amount_foreign"], "100.00");
    assert_eq!(body["amount_zar"], "1800.00");

    let balances = account_balances(&owner).await;
    assert_eq!(balances["1300"], "1800.00");
    assert_eq!(balances["2100"], "-1800.00");
}
