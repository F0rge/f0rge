//! Sales order hold, cash/EFT deposits on 2300, remainder invoice.

use actix_web::http::Method;
use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{
        customers::retail_customer,
        ledger::{account_balance, d, decimal},
        purchasing::receive,
        skus::set_retail_price,
        stock::on_hand,
    },
};

struct HeldOrder {
    order: Value,
    sku_id: String,
    location_id: String,
}

impl HeldOrder {
    fn path(&self, action: &str) -> String {
        format!(
            "/api/v1/orders/{}/{action}",
            self.order["id"].as_str().unwrap()
        )
    }

    async fn on_hand(&self, client: &Client) -> f64 {
        on_hand(client, &self.sku_id, &self.location_id).await
    }
}

/// Two received at Kramerville, one of them held by an accepted quote with an EFT deposit.
async fn open_held_order(app: &TestApp, owner: &Client, our_ref: &str, deposit: &str) -> HeldOrder {
    let item = receive(app, owner, our_ref, 2, "Kramerville").await;
    let sku_id = item["id"].as_str().unwrap().to_owned();
    set_retail_price(owner, &sku_id, "1000.00").await;
    let location_id = app.location_id(owner, "Kramerville").await;
    let customer_id = retail_customer(owner, &format!("SO {our_ref}")).await;
    let quote = owner
        .post(
            "/api/v1/quotes",
            json!({"customer_id": customer_id, "lines": [{"sku_id": sku_id, "qty": 1}]}),
        )
        .await
        .expect(201);
    let order = owner
        .post(
            &format!("/api/v1/quotes/{}/accept", quote["id"].as_str().unwrap()),
            json!({
                "location_id": location_id,
                "hold_stock": true,
                "deposit": {"amount": deposit, "tender": "eft"},
            }),
        )
        .await
        .expect(200);
    HeldOrder {
        order,
        sku_id,
        location_id,
    }
}

#[actix_web::test]
async fn test_accept_eft_drops_warehouse_on_hand() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let held = open_held_order(&app, &owner, "SO-HOLD", "575.00").await;
    assert_eq!(held.on_hand(&owner).await, 1.0);
    assert_eq!(decimal(&held.order["amount_paid"]), d("575.00"));
    assert_eq!(decimal(&held.order["balance"]), d("575.00"));
    assert_eq!(held.order["payments"][0]["tender"], "eft");
}

#[actix_web::test]
async fn test_cancel_restocks_and_refunds_deposits() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let deposits_before = account_balance(&owner, "2300").await;
    let held = open_held_order(&app, &owner, "SO-CANCEL", "575.00").await;
    let cancelled = owner
        .post(&held.path("cancel"), Value::Null)
        .await
        .expect(200);
    assert_eq!(cancelled["status"], "cancelled");
    assert_eq!(held.on_hand(&owner).await, 2.0);
    assert_eq!(account_balance(&owner, "2300").await, deposits_before);
}

#[actix_web::test]
async fn test_remainder_invoice_half_ar_held_stock_unchanged() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let deposits_before = account_balance(&owner, "2300").await;
    let ar_before = account_balance(&owner, "1200").await;
    let held = open_held_order(&app, &owner, "SO-REMAINDER", "575.00").await;
    let on_hand_held = held.on_hand(&owner).await;
    let body = owner
        .post(&held.path("invoice"), Value::Null)
        .await
        .expect(200);
    assert_eq!(body["status"], "invoiced");
    let invoice_id = body["invoice_id"].as_str().unwrap();
    let invoice = owner
        .get(&format!("/api/v1/invoices/{invoice_id}"))
        .await
        .expect(200);
    assert_eq!(decimal(&invoice["total_inc_vat"]), d("1150.00"));
    assert_eq!(decimal(&invoice["amount_paid"]), d("575.00"));
    let events = owner
        .request(Method::GET, "/api/v1/books-events")
        .query(&[("document_type", "invoice"), ("document_id", invoice_id)])
        .send()
        .await
        .json();
    let actions: Vec<&Value> = events
        .as_array()
        .unwrap()
        .iter()
        .map(|row| &row["action"])
        .collect();
    assert_eq!(actions, ["created"]);
    assert_eq!(held.on_hand(&owner).await, on_hand_held);
    assert_eq!(account_balance(&owner, "2300").await, deposits_before);
    assert_eq!(
        account_balance(&owner, "1200").await - ar_before,
        d("575.00")
    );
}
