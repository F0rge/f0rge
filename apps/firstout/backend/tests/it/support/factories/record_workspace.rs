//! Python's `prepare` and `execute` from `test_record_workspace.py`.

use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{Client, TestApp};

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

/// The app with a key that signs preflight tokens. Python's tests always have one.
// harness: proposed `jwt_secret` in `support::app::test_config`, then this is `TestApp::new`.
pub async fn app_with_signing_key() -> TestApp {
    TestApp::with_config(|config| config.jwt_secret = "test-jwt-secret-for-tests-only-32b".into())
        .await
}
