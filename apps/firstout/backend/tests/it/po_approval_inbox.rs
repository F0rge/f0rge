//! PO approval inbox — approve/reject pending purchase orders.

use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{
        ledger::post_empty,
        purchase_orders::{order_line, order_path, raise_order, ship_order},
        purchasing::create_supplier,
        skus::sku,
    },
};

/// Orders above the R100 limit as a buyer, so the order waits for approval.
async fn pending_order(owner: &Client, buyer: &Client) -> Value {
    let limit = json!({"po_approval_threshold_zar": "100.00"});
    owner.patch("/api/v1/settings", limit).await.expect(200);
    let supplier_id = create_supplier(owner, "Inbox Supplier").await;
    let item = sku("INBOX-PO").create(owner).await;
    let lines = json!([order_line(&item, 1, "500.00")]);
    let order = raise_order(buyer, &supplier_id, lines).await;
    assert_eq!(order["status"], "pending_approval");
    order
}

#[actix_web::test]
async fn test_owner_approves_pending_po() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let buyer = app.staff("buyer-po@example.com", "buyer").await;
    let order = pending_order(&owner, &buyer).await;

    let approve = format!("{}/approve", order_path(&order));
    let approved = post_empty(&owner, &approve).await.expect(200);
    assert_eq!(approved["status"], "open");

    ship_order(&owner, &order).await;
}

#[actix_web::test]
async fn test_cannot_approve_after_reject() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let buyer = app.staff("buyer-po@example.com", "buyer").await;
    let path = order_path(&pending_order(&owner, &buyer).await);

    post_empty(&owner, &format!("{path}/reject"))
        .await
        .expect(200);

    let approve = post_empty(&owner, &format!("{path}/approve")).await;
    assert_eq!(approve.status(), 409, "{}", approve.text());
}

#[actix_web::test]
async fn test_buyer_cannot_approve_pending_po() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let buyer = app.staff("buyer-po@example.com", "buyer").await;
    let path = order_path(&pending_order(&owner, &buyer).await);

    let blocked = post_empty(&buyer, &format!("{path}/approve")).await;
    assert_eq!(blocked.status(), 403, "{}", blocked.text());
}
