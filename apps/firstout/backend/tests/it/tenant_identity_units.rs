use serde_json::{Value, json};

use crate::support::{
    TestApp,
    clerk::{Token, unix_now},
    factories::clerk::{WEBHOOK_SECRET, send_webhook, webhook_headers},
};

/// Verifies a token with the settings of production: only the main application's origin.
fn verify(app: &TestApp, token: &str, needs: SessionNeeds) -> Result<ClerkSession> {
    app.state().ports().sessions.verify(token, needs)
}

use firstout_backend::domain::{
    error::{Kind, Result},
    identity::{ClerkSession, SessionNeeds},
};

async fn production_origins() -> TestApp {
    TestApp::with_config(|config| {
        config.clerk_authorized_parties = vec!["https://app.firstout.co.za".into()]
    })
    .await
}

fn synthetic(subject: &str) -> Token {
    Token::new(subject)
        .claim("sid", "sess_synthetic")
        .claim("azp", "https://app.firstout.co.za")
}

#[actix_web::test]
async fn test_signed_clerk_jwt_and_bad_signature() {
    let app = production_origins().await;
    for status in [Value::Null, json!("active")] {
        let token = synthetic("user_synthetic")
            .organisation("org_synthetic", "firstout")
            .claim("sts", status);
        let session = verify(&app, &token.sign(), SessionNeeds::Organisation).unwrap();
        assert_eq!(
            (session.org_id.as_str(), session.session_id.as_str()),
            ("org_synthetic", "sess_synthetic")
        );

        let without_session = token.clone().claim("sid", Value::Null);
        let refused =
            verify(&app, &without_session.sign(), SessionNeeds::Organisation).unwrap_err();
        assert!(refused.to_string().contains("Clerk session ID required"));

        let tenant_origin = token
            .clone()
            .claim("azp", "https://firstout.app.firstout.co.za");
        let session = verify(&app, &tenant_origin.sign(), SessionNeeds::Organisation).unwrap();
        assert_eq!(session.org_slug, "firstout");
        for origin in [
            "https://other.app.firstout.co.za",
            "https://firstout.app.firstout.co.za.evil.example",
            "https://firstout.app.firstout.co.za:444",
            "https://evil.example",
        ] {
            let foreign = token.clone().claim("azp", origin);
            assert!(
                verify(&app, &foreign.sign(), SessionNeeds::Organisation).is_err(),
                "{origin}"
            );
        }
        assert!(verify(&app, &token.sign_with_secret(), SessionNeeds::Organisation).is_err());
        let mut tampered = token.sign();
        tampered.replace_range(tampered.len() - 8.., "AAAAAAAA");
        assert!(verify(&app, &tampered, SessionNeeds::Organisation).is_err());
    }
}

#[actix_web::test]
async fn test_renewed_clerk_session_verifies_the_signed_header_and_current_claims() {
    let app = production_origins().await;
    let issued = unix_now() - 60;
    let personal = synthetic("user_synthetic");
    let token = personal.sign_renewal(issued);
    let session = verify(&app, &token, SessionNeeds::ActiveSession).unwrap();
    assert_eq!(session.user_id, "user_synthetic");
    assert!(verify(&app, &token, SessionNeeds::Organisation).is_err());

    let staff = personal.organisation("org_synthetic", "firstout");
    let token = staff.sign_renewal(issued);
    let session = verify(&app, &token, SessionNeeds::Organisation).unwrap();
    assert_eq!(session.session_id, "sess_synthetic");
    let changed = staff.sign_renewal(issued - 1);
    let header = changed.split_once('.').unwrap().0;
    let rest = token.split_once('.').unwrap().1;
    let tampered = format!("{header}.{rest}");
    for rejected in [
        tampered,
        staff.clone().claim("exp", issued).sign_renewal(issued),
        staff
            .clone()
            .claim("azp", "https://evil.example")
            .sign_renewal(issued),
        staff.claim("sts", "pending").sign_renewal(issued),
    ] {
        assert!(verify(&app, &rejected, SessionNeeds::ActiveSession).is_err());
        assert!(verify(&app, &rejected, SessionNeeds::Organisation).is_err());
    }
}

#[actix_web::test]
async fn test_pending_token_is_rejected_for_identity_and_business() {
    let app = production_origins().await;
    for has_org in [false, true] {
        let mut token = synthetic("user_pending").claim("sts", "pending");
        if has_org {
            token = token.organisation("org_synthetic", "firstout");
        }
        let pending = verify(&app, &token.sign(), SessionNeeds::ActiveSession).unwrap_err();
        assert_eq!(pending.kind(), Some(Kind::Unauthorized));
        let pending = verify(&app, &token.sign(), SessionNeeds::Organisation).unwrap_err();
        assert!(pending.to_string().contains("Invalid Clerk session"));

        let active = token.claim("sts", "active");
        let session = verify(&app, &active.sign(), SessionNeeds::ActiveSession).unwrap();
        assert_eq!(session.user_id, "user_pending");
        let untrusted = active.claim("azp", "https://untrusted.example");
        assert!(verify(&app, &untrusted.sign(), SessionNeeds::ActiveSession).is_err());
    }
}

/// Python calls `verify_webhook` and reads the event's type; the route stores it.
#[actix_web::test]
async fn test_svix_signature_and_replay_window() {
    let app =
        TestApp::with_config(|config| config.clerk_webhook_secret = WEBHOOK_SECRET.into()).await;
    let client = app.anonymous();
    let payload = json!({"type": "organizationMembership.deleted", "data": {}}).to_string();
    let mut headers = webhook_headers("msg_test", unix_now(), &payload);
    send_webhook(&client, &headers, &payload).await.expect(200);
    let events = || app.rows("SELECT svix_id, event_type FROM clerk_webhook_events", &[]);
    let stored = [json!({"svix_id": "msg_test", "event_type": "organizationMembership.deleted"})];
    assert_eq!(events(), stored);

    let changed = format!("{payload} ");
    assert_eq!(
        send_webhook(&client, &headers, &changed).await.status(),
        400
    );
    headers[1].1 = "1".into();
    assert_eq!(
        send_webhook(&client, &headers, &payload).await.status(),
        400
    );
    // An old timestamp is refused also when the signature covers it.
    let replayed = webhook_headers("msg_replayed", 1, &payload);
    assert_eq!(
        send_webhook(&client, &replayed, &payload).await.status(),
        400
    );
    assert_eq!(events(), stored);
}
