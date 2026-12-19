//! Python's `prepare` and `execute` from `test_record_workspace.py`.

use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::Client;

const PREFIX: &str = "/api/v1/record-workspaces";

pub async fn prepare(client: &Client, resource: &str, body: Value) -> Value {
    client
        .post(&format!("{PREFIX}/{resource}/preflight"), body)
        .await
        .expect(200)
}

pub async fn execute(client: &Client, resource: &str, prepared: &Value) -> Value {
    let body = json!({
        "preflight_token": prepared["preflight_token"],
        "request_id": Uuid::new_v4().to_string(),
    });
    client
        .post(&format!("{PREFIX}/{resource}/execute"), body)
        .await
        .expect(200)
}
