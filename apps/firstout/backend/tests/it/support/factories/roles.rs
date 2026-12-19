use serde_json::{Value, json};

use crate::support::Client;

/// A custom role, as the API returns it. Its slug is the name in lower case with hyphens.
pub async fn create_role(client: &Client, name: &str, permissions: &[&str]) -> Value {
    let body = json!({"name": name, "permissions": permissions});
    client.post("/api/v1/roles", body).await.expect(201)
}
