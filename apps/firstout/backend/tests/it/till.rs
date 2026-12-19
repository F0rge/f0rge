//! S9 till sale tests.

use actix_web::http::Method;
use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{
        customers::create_customer,
        ledger::account_balances,
        purchasing::create_supplier,
        rows::create,
        skus::{id, set_retail_price, sku},
        stock::{on_hand, stocked_at_bedfordview},
        till::SALES,
        till_baskets::CASHIER,
        values::{dec, text},
    },
    row,
};

/// Python's `_ready_showroom_sale`: this many received, priced and moved to Bedfordview.
/// Returns the SKU's and the showroom's ID.
async fn ready(
    app: &TestApp,
    owner: &Client,
    our_ref: &str,
    quantity: i64,
    retail_ex_vat: &str,
) -> (String, String) {
    let (sku_id, showroom) = stocked_at_bedfordview(app, owner, our_ref, quantity).await;
    set_retail_price(owner, &sku_id, retail_ex_vat).await;
    (sku_id, showroom)
}

/// One unit at this showroom. Add fields on the body.
fn one(location_id: &str, sku_id: &str, tender: &str) -> Value {
    json!({
        "location_id": location_id,
        "lines": [{"sku_id": sku_id, "qty": 1}],
        "tender": tender,
    })
}

/// A customer with these fields changed afterwards, as Python does. Returns the ID.
async fn edited_customer(owner: &Client, name: &str, changes: Value) -> String {
    let customer_id = create_customer(owner, name).await;
    let path = format!("/api/v1/customers/{customer_id}");
    owner.patch(&path, changes).await.expect(200);
    customer_id
}

#[actix_web::test]
async fn test_till_cash_sale_decrements_bedfordview_stock() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (sku_id, bedford) = ready(&app, &owner, "TILL-CASH", 2, "1000.00").await;
    let till = app.staff(CASHIER, "till").await;

    // Already the 11th in the shop.
    app.fakes().clock.freeze("2026-12-10T22:30:00Z");
    let body = till.post(SALES, one(&bedford, &sku_id, "cash")).await;
    let body = body.expect(201);
    assert_eq!(body["tender"], "cash");
    assert!(text(&body["invoice_number"]).starts_with("INV-"));
    assert!(text(&body["payment_number"]).starts_with("PAY-"));
    assert_eq!(body["vat_amount"], "150.00");
    assert_eq!(body["subtotal_ex_vat"], "1000.00");
    assert_eq!(body["total_inc_vat"], "1150.00");
    assert_eq!(body["location"]["on_hand"], 1.0);

    assert_eq!(on_hand(&owner, &sku_id, &bedford).await, 1.0);

    let invoice = format!("/api/v1/invoices/{}", text(&body["invoice_id"]));
    let invoice = owner.get(&invoice).await.expect(200);
    assert_eq!(invoice["issue_date"], "2026-12-11");
    assert_eq!(invoice["balance"], "0.00");
    assert_eq!(invoice["lines"][0]["sku_id"], sku_id);
}

/// A sale with this tender, and its payment in the payment list.
async fn assert_payment_tender(our_ref: &str, tender: &str) {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (sku_id, bedford) = ready(&app, &owner, our_ref, 1, "500.00").await;
    let till = app.staff(CASHIER, "till").await;
    let sale = till.post(SALES, one(&bedford, &sku_id, tender)).await;
    let sale = sale.expect(201);
    assert_eq!(sale["tender"], tender);

    let payments = owner.get("/api/v1/payments").await.expect(200);
    let payment = row(&payments["items"], "id", text(&sale["payment_id"]));
    assert_eq!(payment["tender"], tender);
}

#[actix_web::test]
async fn test_till_card_sale_records_tender() {
    assert_payment_tender("TILL-CARD", "card").await;
}

#[actix_web::test]
async fn test_till_cannot_sell_on_water() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier_id = create_supplier(&owner, "Till Water Supplier").await;
    let item = sku("TILL-WATER").create(&owner).await;
    set_retail_price(&owner, id(&item), "100.00").await;
    let bedford = app.location_id(&owner, "Bedfordview").await;

    let lines = json!([{"sku_id": item["id"], "qty": 1, "factory_unit_amount": "50.00"}]);
    let order = json!({"supplier_id": supplier_id, "lines": lines});
    let order = create(&owner, "purchase-orders", order).await;
    owner
        .post(
            &format!("/api/v1/purchase-orders/{order}/on-water"),
            Value::Null,
        )
        .await
        .expect(200);

    let till = app.staff(CASHIER, "till").await;
    let sale = till.post(SALES, one(&bedford, id(&item), "cash")).await;
    assert_eq!(sale.status(), 409, "{}", sale.text());

    let invoices = owner.get("/api/v1/invoices").await.expect(200);
    assert_eq!(invoices["items"], json!([]));
    assert_eq!(invoices["total"], 0);
}

#[actix_web::test]
async fn test_till_sale_posts_ledger_entries() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (sku_id, bedford) = ready(&app, &owner, "TILL-LEDGER", 1, "1000.00").await;
    let before = account_balances(&owner).await;

    let till = app.staff(CASHIER, "till").await;
    let sale = till.post(SALES, one(&bedford, &sku_id, "cash")).await;
    sale.expect(201);

    let after = account_balances(&owner).await;
    assert!(dec(&after["1100"]) > dec(&before["1100"]));
    assert!(dec(&after["4000"]) < dec(&before["4000"]));
    assert!(dec(&after["2200"]) < dec(&before["2200"]));
}

#[actix_web::test]
async fn test_till_line_discount_reduces_subtotal() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (sku_id, bedford) = ready(&app, &owner, "TILL-DISC", 1, "1000.00").await;

    let till = app.staff(CASHIER, "till").await;
    let mut sale = one(&bedford, &sku_id, "cash");
    sale["lines"][0]["discount_percent"] = json!("10");
    let body = till.post(SALES, sale).await.expect(201);
    assert_eq!(body["subtotal_ex_vat"], "900.00");
    assert_eq!(body["vat_amount"], "135.00");
    assert_eq!(body["total_inc_vat"], "1035.00");
}

#[actix_web::test]
async fn test_till_deposit_tender_records_payment_tender() {
    assert_payment_tender("TILL-DEP", "deposit").await;
}

#[actix_web::test]
async fn test_till_eft_sale_records_tender() {
    assert_payment_tender("TILL-EFT", "eft").await;
}

#[actix_web::test]
async fn test_till_on_hold_customer_conflicts() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (sku_id, bedford) = ready(&app, &owner, "TILL-HOLD-F6", 1, "1000.00").await;
    let on_hold = json!({"on_hold": true, "on_hold_reason": "collections"});
    let customer_id = edited_customer(&owner, "Till Hold Customer F6", on_hold).await;

    let till = app.staff(CASHIER, "till").await;
    let mut sale = one(&bedford, &sku_id, "cash");
    sale["customer_id"] = json!(customer_id);
    let refused = till.post(SALES, sale).await.expect(409);
    assert_eq!(
        refused["detail"],
        json!({"code": "customer_credit_blocked", "message": "Customer is on hold"})
    );
}

#[actix_web::test]
async fn test_till_over_credit_limit_conflicts() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (sku_id, bedford) = ready(&app, &owner, "TILL-LIMIT-F6", 1, "1000.00").await;
    let limited = json!({"credit_limit": "100.00"});
    let customer_id = edited_customer(&owner, "Till Limit Customer F6", limited).await;

    let till = app.staff(CASHIER, "till").await;
    let mut sale = one(&bedford, &sku_id, "cash");
    sale["customer_id"] = json!(customer_id);
    let refused = till.post(SALES, sale).await.expect(409);
    assert_eq!(
        refused["detail"],
        json!({"code": "customer_credit_blocked", "message": "Customer exceeds credit limit"})
    );
}

#[actix_web::test]
async fn test_till_credit_override_owner_records_books_note() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (sku_id, bedford) = ready(&app, &owner, "TILL-OVR-F6", 1, "1000.00").await;
    let blocked = json!({"on_hold": true, "credit_limit": "50.00"});
    let customer_id = edited_customer(&owner, "Till Override Customer F6", blocked).await;

    let mut sale = one(&bedford, &sku_id, "cash");
    sale["customer_id"] = json!(customer_id);
    sale["credit_override"] = json!(true);
    sale["credit_override_reason"] = json!("manager approved");
    let sale = owner.post(SALES, sale).await.expect(201);

    let events = owner
        .request(Method::GET, "/api/v1/books-events")
        .query(&[
            ("document_type", "invoice"),
            ("document_id", text(&sale["invoice_id"])),
        ])
        .send()
        .await
        .expect(200);
    let created = row(&events, "action", "created");
    assert_eq!(created["note"], "credit override: manager approved");
}

#[actix_web::test]
async fn test_till_role_cannot_credit_override() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (sku_id, bedford) = ready(&app, &owner, "TILL-OVR403-F6", 1, "1000.00").await;
    let on_hold = json!({"on_hold": true});
    let customer_id = edited_customer(&owner, "Till Override Block F6", on_hold).await;

    let till = app.staff(CASHIER, "till").await;
    let mut sale = one(&bedford, &sku_id, "cash");
    sale["customer_id"] = json!(customer_id);
    sale["credit_override"] = json!(true);
    let mut with_reason = sale.clone();
    with_reason["credit_override_reason"] = json!("please");
    assert_eq!(till.post(SALES, with_reason).await.status(), 403);

    let missing_reason = till.post(SALES, sale).await;
    assert_eq!(
        missing_reason.expect(400)["detail"],
        "credit_override_reason is required"
    );
}
