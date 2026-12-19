//! Quotes accepted into sales orders.

use serde_json::{Value, json};

use super::{customers::create_customer, purchasing::receive, skus::set_retail_price};
use crate::support::{Client, TestApp};

/// Two of a new SKU at Kramerville, one quoted at 1 000.00 and held for an open order, with
/// this EFT deposit. Python's `_open_held_order`; returns the order and the SKU's ID.
pub async fn open_held_order(
    app: &TestApp,
    owner: &Client,
    our_ref: &str,
    deposit: Option<&str>,
) -> (Value, String) {
    let sku = receive(app, owner, our_ref, 2, "Kramerville").await;
    let sku_id = sku["id"].as_str().unwrap().to_owned();
    set_retail_price(owner, &sku_id, "1000.00").await;
    let customer_id = create_customer(owner, &format!("SO {our_ref}")).await;
    let lines = json!([{"sku_id": sku_id, "qty": 1}]);
    let quote = owner
        .post(
            "/api/v1/quotes",
            json!({"customer_id": customer_id, "lines": lines}),
        )
        .await
        .expect(201);
    let location_id = app.location_id(owner, "Kramerville").await;
    let mut body = json!({"location_id": location_id, "hold_stock": true});
    if let Some(amount) = deposit {
        body["deposit"] = json!({"amount": amount, "tender": "eft"});
    }
    let path = format!("/api/v1/quotes/{}/accept", quote["id"].as_str().unwrap());
    (owner.post(&path, body).await.expect(200), sku_id)
}
