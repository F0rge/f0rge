//! Trade customers who sign in to the portal.

use serde_json::{Value, json};

use crate::support::{Client, TestApp, clerk::Token};

/// Gives Clerk a person whose verified primary address is `email`.
pub fn verified_person(app: &TestApp, subject: &str, email: &str) {
    app.fakes().clerk.records().users.insert(
        subject.to_owned(),
        json!({
            "id": subject,
            "primary_email_address_id": "email_verified",
            "email_addresses": [{
                "id": "email_verified",
                "email_address": email,
                "verification": {"status": "verified"},
            }],
        }),
    );
}

/// A session of that person outside any organisation.
pub fn personal_client(app: &TestApp, subject: &str) -> Client {
    let token = Token::new(subject).claim("sts", "active").sign();
    app.anonymous().with_bearer(&token)
}

/// The token in the link `POST /customers/{id}/portal-invitations` answers with.
#[track_caller]
pub fn invitation_token(invitation: &Value) -> String {
    let url = reqwest::Url::parse(invitation["invitation_url"].as_str().unwrap()).unwrap();
    assert_eq!(url.query(), None);
    let fragment = url.fragment().unwrap();
    fragment.strip_prefix("token=").unwrap().to_owned()
}

/// Invites `email` for a trade customer, accepts as `subject`, and returns their client.
pub async fn portal_client(
    app: &TestApp,
    staff: &Client,
    customer_id: &str,
    subject: &str,
    email: &str,
) -> Client {
    verified_person(app, subject, email);
    let path = format!("/api/v1/customers/{customer_id}/portal-invitations");
    let invited = staff.post(&path, json!({"email": email})).await.expect(201);
    let personal = personal_client(app, subject);
    let accepted = personal
        .post(
            "/api/v1/portal/invitations/accept",
            json!({"token": invitation_token(&invited)}),
        )
        .await
        .expect(201);
    personal.with_header("X-Firstout-Portal-Access", accepted["id"].as_str().unwrap())
}
