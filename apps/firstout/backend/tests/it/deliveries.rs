//! Outbound deliveries: what may be delivered, and the steps to delivered.

use serde_json::{Value, json};

use crate::support::{
    Client, Response, TestApp,
    factories::{
        customers::create_customer,
        fulfilment::{fully_held_order, invoice_delivery, paid_till_sale},
        invoices::create_invoice,
        ledger::{id_of, list, post_empty},
        rows::create,
        values::decimal,
    },
};

async fn act(client: &Client, delivery_id: &str, action: &str) -> Response {
    post_empty(
        client,
        &format!("/api/v1/deliveries/{delivery_id}/{action}"),
    )
    .await
}

/// A draft delivery of a paid till sale. Returns its ID.
async fn draft_delivery(app: &TestApp, owner: &Client, our_ref: &str) -> String {
    let sale = paid_till_sale(app, owner, our_ref).await;
    let body = invoice_delivery(&sale.invoice_id, &sale.location_id);
    create(owner, "deliveries", body).await
}

#[actix_web::test]
async fn test_create_from_paid_invoice() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sale = paid_till_sale(&app, &owner, "DLV-PAID").await;

    let payload = invoice_delivery(&sale.invoice_id, &sale.location_id);
    let body = owner.post("/api/v1/deliveries", payload).await.expect(201);
    assert_eq!(body["delivery_number"], "DLV-0001");
    assert_eq!(body["status"], "draft");
    assert_eq!(body["source_type"], "invoice");
    assert_eq!(list(&body["lines"]).len(), list(&sale.body["lines"]).len());
    assert_eq!(body["lines"][0]["qty"], sale.body["lines"][0]["qty"]);
}

#[actix_web::test]
async fn test_unpaid_invoice_rejected() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = create_customer(&owner, "Unpaid Delivery Customer").await;
    let invoice = create_invoice(&owner, &customer, "2026-09-01", "500.00", "Consulting").await;
    let bedford = app.location_id(&owner, "Bedfordview").await;

    let refused = owner
        .post(
            "/api/v1/deliveries",
            invoice_delivery(id_of(&invoice), &bedford),
        )
        .await
        .expect(400);
    assert_eq!(refused["detail"], "Invoice is not fully paid");
}

#[actix_web::test]
async fn test_second_active_delivery_same_invoice_conflicts() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sale = paid_till_sale(&app, &owner, "DLV-DUP").await;
    let payload = invoice_delivery(&sale.invoice_id, &sale.location_id);

    owner
        .post("/api/v1/deliveries", payload.clone())
        .await
        .expect(201);
    let second = owner.post("/api/v1/deliveries", payload).await.expect(409);
    assert_eq!(second["detail"], "Delivery already exists for this invoice");
}

#[actix_web::test]
async fn test_pack_then_complete_sets_delivered_and_date() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let delivery = draft_delivery(&app, &owner, "DLV-COMPLETE").await;

    let packed = act(&owner, &delivery, "pack").await.expect(200);
    assert_eq!(packed["status"], "packed");

    let completed = owner
        .post(
            &format!("/api/v1/deliveries/{delivery}/complete"),
            json!({"delivery_date": "2026-09-15"}),
        )
        .await
        .expect(200);
    assert_eq!(completed["status"], "delivered");
    assert_eq!(completed["delivery_date"], "2026-09-15");
}

#[actix_web::test]
async fn test_cancel_packed_rejected() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let delivery = draft_delivery(&app, &owner, "DLV-NOCANCEL").await;

    act(&owner, &delivery, "pack").await.expect(200);
    let cancelled = act(&owner, &delivery, "cancel").await.expect(409);
    assert_eq!(cancelled["detail"], "Delivery is not a draft");
}

#[actix_web::test]
async fn test_complete_from_draft_rejected() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let delivery = draft_delivery(&app, &owner, "DLV-SKIPPACK").await;

    let completed = owner
        .post(
            &format!("/api/v1/deliveries/{delivery}/complete"),
            json!({}),
        )
        .await
        .expect(409);
    assert_eq!(completed["detail"], "Delivery is not packed");
}

#[actix_web::test]
async fn test_unpaid_sales_order_delivery_pack_load_tracking() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (order, _) = fully_held_order(&app, &owner, "DLV-SO", Some("200.00")).await;
    let delivery = owner
        .post(
            "/api/v1/deliveries",
            json!({
                "source_type": "sales_order",
                "sales_order_id": order["id"],
                "location_id": app.location_id(&owner, "Kramerville").await,
            }),
        )
        .await
        .expect(201);
    assert_eq!(delivery["source_type"], "sales_order");
    assert_eq!(delivery["sales_order_id"], order["id"]);
    assert!(decimal(&order["amount_paid"]) < decimal(&order["total_inc_vat"]));
    let path = format!("/api/v1/deliveries/{}", id_of(&delivery));

    let packed = owner
        .post(&format!("{path}/pack"), json!({"carton_count": 2}))
        .await
        .expect(200);
    assert_eq!(packed["status"], "packed");
    assert_eq!(packed["carton_count"], 2);

    let loaded = act(&owner, id_of(&delivery), "load").await.expect(200);
    assert_eq!(loaded["status"], "loaded");
    assert_ne!(loaded["loaded_at"], Value::Null);

    let tracked = owner
        .patch(
            &format!("{path}/tracking"),
            json!({"tracking_number": "TRK-1", "carrier": "The Courier Guy"}),
        )
        .await
        .expect(200);
    assert_eq!(tracked["tracking_number"], "TRK-1");

    let completed = owner
        .post(
            &format!("{path}/complete"),
            json!({"carrier": "The Courier Guy"}),
        )
        .await
        .expect(200);
    assert_eq!(completed["status"], "delivered");
}

#[actix_web::test]
async fn test_pack_and_complete_default_missing_or_null_bodies_and_reject_malformed_json() {
    use actix_web::http::Method;

    let app = TestApp::new().await;
    let owner = app.owner().await;
    for action in ["pack", "complete"] {
        let path = format!("/api/v1/deliveries/{}/{action}", uuid::Uuid::nil());
        let absent = post_empty(&owner, &path).await.expect(404);
        assert_eq!(absent["detail"], "Delivery not found", "{action}");
        let null = owner.post(&path, Value::Null).await.expect(404);
        assert_eq!(null["detail"], "Delivery not found", "{action}");
        let malformed = owner
            .request(Method::POST, &path)
            .bytes("application/json", b"{")
            .send()
            .await
            .expect(422);
        assert_eq!(malformed["detail"][0]["type"], "json_invalid", "{action}");
    }
}
