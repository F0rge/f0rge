use serde_json::{Value, json};

use crate::support::Client;

/// Moves stock between two locations: draft, dispatch, receive. Returns the received
/// transfer. Python's `complete_location_transfer`.
pub async fn complete_transfer(
    client: &Client,
    from: &str,
    to: &str,
    sku_id: &str,
    quantity: i64,
) -> Value {
    let draft = client
        .post(
            "/api/v1/transfers",
            json!({
                "from_location_id": from,
                "to_location_id": to,
                "lines": [{"sku_id": sku_id, "qty": quantity}],
            }),
        )
        .await
        .expect(201);
    let path = format!("/api/v1/transfers/{}", draft["id"].as_str().unwrap());
    let dispatched = client
        .post(&format!("{path}/dispatch"), Value::Null)
        .await
        .expect(200);
    let received: Vec<Value> = dispatched["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| json!({"line_id": line["id"], "qty_received": line["qty_dispatched"]}))
        .collect();
    client
        .post(&format!("{path}/receive"), json!({"lines": received}))
        .await
        .expect(200)
}
