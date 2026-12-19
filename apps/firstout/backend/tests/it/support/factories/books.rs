//! Books periods.

use serde_json::{Value, json};

use crate::support::Client;

/// Creates a books period and locks it. Returns the locked period.
pub async fn lock_period(client: &Client, from: &str, to: &str) -> Value {
    let body = json!({"period_from": from, "period_to": to});
    let period = client.post("/api/v1/books-periods", body).await.expect(201);
    let path = format!(
        "/api/v1/books-periods/{}/lock",
        period["id"].as_str().unwrap()
    );
    client.post(&path, Value::Null).await.expect(200)
}
