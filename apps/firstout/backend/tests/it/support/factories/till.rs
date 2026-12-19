//! Python's basket helpers from `test_till_basket.py`.

use actix_web::http::Method;
use serde_json::{Value, json};
use uuid::Uuid;

use super::skus::opening_sku;
use crate::support::Client;

pub const BASKET: &str = "/api/v1/till/basket";
pub const HELD: &str = "/api/v1/till/held-sales";
pub const SALES: &str = "/api/v1/till/sales";
pub const PRICE_PREVIEW: &str = "/api/v1/till/price-preview";

/// Python's `_line`.
pub fn line(sku_id: &str, quantity: i64, discount_percent: &str) -> Value {
    json!({"sku_id": sku_id, "qty": quantity, "discount_percent": discount_percent})
}

/// Python's `_stocked`: ten on hand at R40, sold at R100. Returns the ID.
pub async fn stocked(client: &Client, our_ref: &str, location_id: &str) -> String {
    let sku = opening_sku(client, our_ref, location_id, 10, "40.00", Some("100.00")).await;
    sku["id"].as_str().unwrap().to_owned()
}

/// Python's `_get`: the caller's open basket at a location.
pub async fn basket(client: &Client, location_id: &str) -> Value {
    let request = client.request(Method::GET, BASKET);
    request
        .query(&[("location_id", location_id)])
        .send()
        .await
        .expect(200)
}

/// Python's `_fill`: replaces the basket's lines. `extra` adds or overrides body fields.
pub async fn fill_basket(
    client: &Client,
    basket: &Value,
    lines: &[Value],
    extra: &[(&str, &str)],
) -> Value {
    let mut body = json!({
        "version": basket["version"],
        "operation_id": Uuid::new_v4().to_string(),
        "linked_pick_ids": {},
        "lines": lines,
    });
    for (field, value) in extra {
        body[*field] = json!(value);
    }
    let path = format!("{BASKET}/{}", basket["id"].as_str().unwrap());
    client.put(&path, body).await.expect(200)
}
