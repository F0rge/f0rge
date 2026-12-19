//! V2-S10 customers CRM tests.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{
        customers::create_customer,
        invoices::{free_line, issue_invoice},
        laybys::layby_payload,
        parties::create_party,
        stock::stocked_at_bedfordview,
        values::{day, dec, decimal, text},
    },
};

const TILL: &str = "till-s10-crm@example.com";

async fn detail(client: &Client, customer_id: &str) -> Value {
    let path = format!("/api/v1/customers/{customer_id}");
    client.get(&path).await.expect(200)
}

/// One chair at 575.00 including VAT.
async fn chair_invoice(client: &Client, customer_id: &str, issue_date: &str) -> Value {
    let lines = json!([free_line("Chair", 1, "500.00")]);
    issue_invoice(client, customer_id, issue_date, lines).await
}

#[actix_web::test]
async fn test_overdue_uses_custom_customer_terms() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let body = json!({"name": "CRM Custom Terms Customer", "payment_terms_days": 7});
    let customer = create_party(&owner, "customers", body).await;
    let customer_id = text(&customer["id"]);
    let lines = json!([free_line("Sofa", 1, "1000.00")]);
    issue_invoice(&owner, customer_id, &day(-10), lines).await;

    let body = detail(&owner, customer_id).await;
    assert_eq!(body["overdue_invoices_count"], 1);
    assert_eq!(decimal(&body["overdue_invoices_zar"]), dec("1150.00"));
}

#[actix_web::test]
async fn test_overdue_invoice_increments_overdue_count() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer_id = create_customer(&owner, "CRM Overdue Customer S10").await;
    let overdue_date = day(-31);
    chair_invoice(&owner, &customer_id, &overdue_date).await;

    let body = detail(&owner, &customer_id).await;
    assert_eq!(body["open_invoices_count"], 1);
    assert_eq!(decimal(&body["open_invoices_zar"]), dec("575.00"));
    assert_eq!(body["overdue_invoices_count"], 1);
    assert_eq!(decimal(&body["overdue_invoices_zar"]), dec("575.00"));
    assert_eq!(body["last_purchase_date"], overdue_date);
}

fn null_due_date(app: &TestApp, invoice: &Value) {
    let changed = app.sql(
        "UPDATE tax_invoices SET due_date = NULL WHERE id = $1::uuid",
        &[text(&invoice["id"])],
    );
    assert_eq!(changed, 1);
}

#[actix_web::test]
async fn test_legacy_null_due_date_due_today_is_not_overdue() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer_id = create_customer(&owner, "CRM Legacy Due Today").await;
    let invoice = chair_invoice(&owner, &customer_id, &day(-30)).await;
    null_due_date(&app, &invoice);

    let body = detail(&owner, &customer_id).await;
    assert_eq!(body["open_invoices_count"], 1);
    assert_eq!(body["overdue_invoices_count"], 0);
}

#[actix_web::test]
async fn test_legacy_null_due_date_past_30_is_overdue() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer_id = create_customer(&owner, "CRM Legacy Past Due").await;
    let invoice = chair_invoice(&owner, &customer_id, &day(-31)).await;
    null_due_date(&app, &invoice);

    let body = detail(&owner, &customer_id).await;
    assert_eq!(body["overdue_invoices_count"], 1);
    assert_eq!(decimal(&body["overdue_invoices_zar"]), dec("575.00"));
}

#[actix_web::test]
async fn test_open_layby_increments_active_laybys_count() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (sku_id, bedford_id) = stocked_at_bedfordview(&app, &owner, "CRM-LB-S10", 2).await;
    let customer_id = create_customer(&owner, "CRM Layby Customer S10").await;

    let till = app.staff(TILL, "till").await;
    let mut layby = layby_payload(&customer_id, &bedford_id, &sku_id, "100.00");
    layby["hold_stock"] = json!(false);
    till.post("/api/v1/laybys", layby).await.expect(201);

    let body = detail(&owner, &customer_id).await;
    assert_eq!(body["active_laybys_count"], 1);
    assert_eq!(decimal(&body["active_laybys_zar"]), dec("1050.00"));
}

#[actix_web::test]
async fn test_patch_customer_name_and_type() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let body = json!({"name": "CRM Patch Before S10", "customer_type": "retail"});
    let created = create_party(&owner, "customers", body).await;

    let path = format!("/api/v1/customers/{}", text(&created["id"]));
    let change = json!({"name": "CRM Patch After S10", "customer_type": "trade"});
    let body = owner.patch(&path, change).await.expect(200);
    assert_eq!(body["name"], "CRM Patch After S10");
    assert_eq!(body["customer_type"], "trade");
}

#[actix_web::test]
async fn test_overdue_clears_after_payment() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer_id = create_customer(&owner, "CRM Overdue Pay Clear F6").await;
    let overdue_date = day(-31);
    let invoice = chair_invoice(&owner, &customer_id, &overdue_date).await;

    let payment = json!({
        "direction": "in",
        "invoice_id": invoice["id"],
        "amount": "575.00",
        "currency": "ZAR",
        "paid_on": day(0),
    });
    owner.post("/api/v1/payments", payment).await.expect(201);

    let body = detail(&owner, &customer_id).await;
    assert_eq!(body["open_invoices_count"], 0);
    assert_eq!(body["overdue_invoices_count"], 0);
    assert_eq!(decimal(&body["overdue_invoices_zar"]), dec("0.00"));
    assert_eq!(body["last_purchase_date"], overdue_date);
}

async fn names(client: &Client, filter: &str) -> BTreeSet<String> {
    let path = format!("/api/v1/customers?{filter}");
    let listed = client.get(&path).await.expect(200);
    let listed = listed.as_array().unwrap().iter();
    listed.map(|row| text(&row["name"]).to_owned()).collect()
}

#[actix_web::test]
async fn test_list_filters_overdue_active_layby_on_hold() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let overdue = create_customer(&owner, "CRM Filter Overdue F6").await;
    let held = create_customer(&owner, "CRM Filter Hold F6").await;
    let layby_customer = create_customer(&owner, "CRM Filter Layby F6").await;
    let lines = json!([free_line("Ottoman", 1, "200.00")]);
    issue_invoice(&owner, &overdue, &day(-31), lines).await;
    let hold = json!({"on_hold": true, "on_hold_reason": "account review"});
    owner
        .patch(&format!("/api/v1/customers/{held}"), hold)
        .await
        .expect(200);

    let (sku_id, bedford_id) = stocked_at_bedfordview(&app, &owner, "CRM-FILT-LB-F6", 2).await;
    let till = app.staff(TILL, "till").await;
    let mut layby = layby_payload(&layby_customer, &bedford_id, &sku_id, "100.00");
    layby["hold_stock"] = json!(false);
    till.post("/api/v1/laybys", layby).await.expect(201);

    // httpx writes `True` as `true`.
    let overdue_names = names(&till, "overdue=true").await;
    assert!(overdue_names.contains("CRM Filter Overdue F6"));
    assert!(!overdue_names.contains("CRM Filter Hold F6"));
    assert!(!overdue_names.contains("CRM Filter Layby F6"));

    let hold_names = names(&till, "on_hold=true").await;
    assert_eq!(
        hold_names,
        BTreeSet::from(["CRM Filter Hold F6".to_owned()])
    );

    let layby_names = names(&till, "active_layby=true").await;
    assert!(layby_names.contains("CRM Filter Layby F6"));
    assert!(!layby_names.contains("CRM Filter Overdue F6"));

    let both = till
        .get("/api/v1/customers?overdue=true&on_hold=true")
        .await;
    assert_eq!(both.expect(200), json!([]));
}

#[actix_web::test]
async fn test_till_cannot_patch_credit_limit() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer_id = create_customer(&owner, "CRM Till Credit Block F6").await;
    let path = format!("/api/v1/customers/{customer_id}");

    let till = app.staff(TILL, "till").await;
    let profile = till
        .patch(&path, json!({"phone": "+27112223333"}))
        .await
        .expect(200);
    assert_eq!(profile["phone"], "+27112223333");

    let credit = till.patch(&path, json!({"credit_limit": "5000.00"})).await;
    assert_eq!(credit.status(), 403);
}

#[actix_web::test]
async fn test_owner_and_buyer_can_patch_credit_fields() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer_id = create_customer(&owner, "CRM Credit Patch F6").await;
    let path = format!("/api/v1/customers/{customer_id}");

    let change = json!({
        "credit_limit": "2500.00",
        "on_hold": true,
        "on_hold_reason": "terms review",
    });
    let body = owner.patch(&path, change).await.expect(200);
    assert_eq!(decimal(&body["credit_limit"]), dec("2500.00"));
    assert_eq!(body["on_hold"], true);
    assert_eq!(body["on_hold_reason"], "terms review");

    let buyer = app.staff("buyer-s10-crm@example.com", "buyer").await;
    let change = json!({"on_hold": false, "on_hold_reason": null, "credit_limit": "3000.00"});
    let body = buyer.patch(&path, change).await.expect(200);
    assert_eq!(body["on_hold"], false);
    assert_eq!(body.get("on_hold_reason"), Some(&Value::Null));
    assert_eq!(decimal(&body["credit_limit"]), dec("3000.00"));

    let name_blocked = buyer
        .patch(&path, json!({"name": "Buyer Cannot Rename F6"}))
        .await;
    assert_eq!(name_blocked.status(), 403);
}

#[actix_web::test]
async fn test_books_invoice_on_hold_conflicts() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer_id = create_customer(&owner, "CRM Invoice Hold F6").await;
    let path = format!("/api/v1/customers/{customer_id}");
    owner
        .patch(&path, json!({"on_hold": true}))
        .await
        .expect(200);

    let body = json!({
        "customer_id": customer_id,
        "issue_date": day(0),
        "lines": [free_line("Lamp", 1, "100.00")],
    });
    let invoice = owner.post("/api/v1/invoices", body).await;
    assert_eq!(invoice.status(), 409);
    assert_eq!(
        invoice.json()["detail"],
        json!({"code": "customer_credit_blocked", "message": "Customer is on hold"})
    );
}
