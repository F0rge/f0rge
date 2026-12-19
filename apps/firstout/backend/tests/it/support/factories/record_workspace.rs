//! Python's `prepare` and `execute` from `test_record_workspace.py`.

use crate::support::Client;
use crate::support::TestApp;
use serde_json::Value;
use serde_json::json;
use uuid::Uuid;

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

/// Python's `query`: the rows of a workspace.
pub async fn query(client: &Client, resource: &str, body: Value) -> Value {
    client
        .post(&format!("{PREFIX}/{resource}/query"), body)
        .await
        .expect(200)
}
