//! Customers and suppliers.

use serde_json::{Value, json};

use crate::support::{Client, Response};

/// Creates a customer or supplier; `kind` is `customers` or `suppliers`.
pub async fn create_party(client: &Client, kind: &str, body: Value) -> Value {
    client
        .post(&format!("/api/v1/{kind}"), body)
        .await
        .expect(201)
}

/// The ID of a supplier who bills in rand.
pub async fn create_zar_supplier(client: &Client, name: &str) -> String {
    let body = json!({"name": name, "default_currency": "ZAR"});
    let supplier = create_party(client, "suppliers", body).await;
    supplier["id"].as_str().unwrap().to_owned()
}

/// Archives or restores a party. The caller checks the answer.
pub async fn archive_party(client: &Client, kind: &str, id: &str, archived: bool) -> Response {
    let path = format!("/api/v1/{kind}/{id}/archive");
    client.patch(&path, json!({"is_archived": archived})).await
}
