//! Sales order hold, cash/EFT deposits on 2300, remainder invoice.

use actix_web::http::Method;
use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{
        accounts::balance,
        customers::retail_customer,
        skus::opening_sku,
        stock::on_hand,
        values::{dec, decimal},
    },
};

pub(crate) struct HeldOrder {
    pub(crate) order: Value,
    pub(crate) sku_id: String,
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

/// Stock a warehouse with the sale fixture, then hold a unit on an accepted quote.
pub(crate) async fn open_held_order(
    app: &TestApp,
    owner: &Client,
    our_ref: &str,
    deposit: Option<&str>,
) -> HeldOrder {
    let location_id = app.location_id(owner, "Kramerville").await;
    let item = opening_sku(owner, our_ref, &location_id, 2, "100.00", Some("1000.00")).await;
    let sku_id = item["id"].as_str().unwrap().to_owned();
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
                "deposit": deposit.map(|amount| json!({"amount": amount, "tender": "eft"})),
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
    let held = open_held_order(&app, &owner, "SO-HOLD", Some("575.00")).await;
    assert_eq!(held.on_hand(&owner).await, 1.0);
    assert_eq!(decimal(&held.order["amount_paid"]), dec("575.00"));
    assert_eq!(decimal(&held.order["balance"]), dec("575.00"));
    assert_eq!(held.order["payments"][0]["tender"], "eft");
}

#[actix_web::test]
async fn test_cancel_restocks_and_refunds_deposits() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let deposits_before = balance(&owner, "2300").await;
    let held = open_held_order(&app, &owner, "SO-CANCEL", Some("575.00")).await;
    let cancelled = owner
        .post(&held.path("cancel"), Value::Null)
        .await
        .expect(200);
    assert_eq!(cancelled["status"], "cancelled");
    assert_eq!(held.on_hand(&owner).await, 2.0);
    assert_eq!(balance(&owner, "2300").await, deposits_before);
}

#[actix_web::test]
async fn test_remainder_invoice_half_ar_held_stock_unchanged() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let deposits_before = balance(&owner, "2300").await;
    let ar_before = balance(&owner, "1200").await;
    let held = open_held_order(&app, &owner, "SO-REMAINDER", Some("575.00")).await;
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
    assert_eq!(decimal(&invoice["total_inc_vat"]), dec("1150.00"));
    assert_eq!(decimal(&invoice["amount_paid"]), dec("575.00"));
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
    assert_eq!(balance(&owner, "2300").await, deposits_before);
    assert_eq!(balance(&owner, "1200").await - ar_before, dec("575.00"));
}

#[actix_web::test]
async fn remainder_invoice_rolls_back_when_the_storefront_callback_refuses() {
    use firstout_backend::{
        application::sales_orders,
        domain::{cost_audit::UnitCostAuditSource, error::Error},
    };
    use uuid::Uuid;

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let held = open_held_order(&app, &owner, "SO-ROLLBACK", Some("575.00")).await;
    let order: Uuid = held.order["id"].as_str().unwrap().parse().unwrap();
    let user = app.create_staff(crate::support::OWNER_EMAIL, "owner");
    let deposits = balance(&owner, "2300").await;
    let receivables = balance(&owner, "1200").await;

    let mut attempted_invoice = None;
    let error = app
        .state()
        .tx(Some(app.team_id()), |tx| {
            sales_orders::create_remainder_invoice(
                tx,
                order,
                user,
                UnitCostAuditSource::Storefront,
                |_, invoice| {
                    attempted_invoice = Some(invoice);
                    Err(Error::conflict("Synthetic storefront handoff refusal"))
                },
            )
        })
        .unwrap_err();
    assert_eq!(error.to_string(), "Synthetic storefront handoff refusal");

    let attempt = attempted_invoice.unwrap();
    let missing = owner.get(&format!("/api/v1/invoices/{attempt}")).await;
    assert_eq!(missing.status(), 404);
    let unchanged = owner
        .get(&format!("/api/v1/orders/{order}"))
        .await
        .expect(200);
    assert_eq!(unchanged["status"], "open");
    assert_eq!(unchanged["invoice_id"], Value::Null);
    assert_eq!(balance(&owner, "2300").await, deposits);
    assert_eq!(balance(&owner, "1200").await, receivables);
    assert_eq!(held.on_hand(&owner).await, 1.0);
}
