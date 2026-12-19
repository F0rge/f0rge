use serde_json::json;

use crate::support::Client;

/// A customer with only a name. Returns the ID.
pub async fn create_customer(client: &Client, name: &str) -> String {
    let customer = client
        .post("/api/v1/customers", json!({"name": name}))
        .await
        .expect(201);
    customer["id"].as_str().unwrap().to_owned()
}
