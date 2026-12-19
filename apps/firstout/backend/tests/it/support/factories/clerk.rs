//! What Clerk knows and sends: people with a verified address, memberships, webhooks.

use actix_web::http::Method;
use jsonwebtoken::{Algorithm, EncodingKey, crypto};
use serde_json::{Value, json};

use crate::support::{Client, Response, TestApp};

/// Gives Clerk a person with one primary address. Python's `profile(subject, email)`.
pub fn person_with(app: &TestApp, subject: &str, email: &str, verification: &str) {
    let person = json!({
        "id": subject,
        "first_name": "New",
        "last_name": "Owner",
        "primary_email_address_id": "em_verified",
        "email_addresses": [
            {"id": "em_verified", "email_address": email, "verification": {"status": verification}},
        ],
    });
    let mut records = app.fakes().clerk.records();
    records.users.insert(subject.to_owned(), person);
}

pub fn verified_person(app: &TestApp, subject: &str, email: &str) {
    person_with(app, subject, email, "verified");
}

/// Set this as `clerk_webhook_secret`; `send_webhook` signs with the same key.
pub const WEBHOOK_SECRET: &str = "whsec_c3ludGhldGljLXdlYmhvb2sta2V5";
const WEBHOOK_KEY: &[u8] = b"synthetic-webhook-key";

/// The headers of a Svix delivery, Python's `Webhook(secret).sign(...)`.
pub fn webhook_headers(id: &str, timestamp: u64, payload: &str) -> [(&'static str, String); 3] {
    let signed = format!("{id}.{timestamp}.{payload}");
    let key = EncodingKey::from_secret(WEBHOOK_KEY);
    // The same HMAC-SHA256 in URL-safe base64: 32 bytes take 43 digits and one `=`.
    let digest = crypto::sign(signed.as_bytes(), &key, Algorithm::HS256).unwrap();
    let digest = digest.replace('-', "+").replace('_', "/");
    [
        ("svix-id", id.to_owned()),
        ("svix-timestamp", timestamp.to_string()),
        ("svix-signature", format!("v1,{digest}=")),
    ]
}

pub async fn send_webhook(
    client: &Client,
    headers: &[(&'static str, String)],
    payload: &str,
) -> Response {
    let mut request = client
        .request(Method::POST, "/api/v1/webhooks/clerk")
        .bytes("application/json", payload);
    for (name, value) in headers {
        request = request.header(name, value);
    }
    request.send().await
}

/// One of Clerk's records of a membership of `organisation`, as the person's own list has it.
pub fn membership_from_invitation(organisation: &str, invitation_id: &str) -> Value {
    json!({
        "organization": {"id": organisation},
        "public_metadata": {"firstout_invitation_id": invitation_id},
    })
}
