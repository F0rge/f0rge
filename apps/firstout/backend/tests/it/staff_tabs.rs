//! The staff account belongs to a single browser tab until an explicit handoff.

use futures_util::future::join;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{Client, OWNER_EMAIL, TestApp, clerk::unix_now};

const ROOT: &str = "/api/v1/auth/staff-tab";
const SIGN_OUT: &str = "/api/v1/auth/staff-tab/sign-out";
const ME: &str = "/api/v1/auth/me";
const TAB: &str = "X-Firstout-Tab";

async fn claim(tab: &Client, take_over: bool) -> u16 {
    let body = if take_over {
        json!({"take_over": true})
    } else {
        json!({})
    };
    tab.post(ROOT, body).await.status()
}

/// The owner's client and the same caller from two browser tabs.
async fn tabs(app: &TestApp) -> (Client, Client, Client) {
    let owner = app.owner().await;
    let tab = || owner.clone().with_header(TAB, &Uuid::new_v4().to_string());
    let (first, second) = (tab(), tab());
    (owner, first, second)
}

#[actix_web::test]
async fn test_staff_tab_survives_clerk_token_renewal() {
    let app = TestApp::new().await;
    let (_, tab, other) = tabs(&app).await;
    assert_eq!(claim(&tab, false).await, 204);

    let renewed = app.token_for(OWNER_EMAIL).sign_renewal(unix_now() - 60);
    let tab = tab.with_bearer(&renewed);
    assert_eq!(tab.get(ROOT).await.status(), 204);
    assert_eq!(tab.get(ME).await.status(), 200);
    assert_eq!(other.with_bearer(&renewed).get(ROOT).await.status(), 409);
}

#[actix_web::test]
async fn test_staff_tab_claim_and_takeover_with_same_clerk_session() {
    let app = TestApp::new().await;
    let (owner, first, second) = tabs(&app).await;
    assert_eq!(owner.get(ME).await.status(), 200);
    assert_eq!(claim(&first, false).await, 204);
    assert_eq!(first.get(ME).await.status(), 200);
    assert_eq!(claim(&first, false).await, 204);
    assert_eq!(owner.get(ME).await.status(), 428);

    let denied = second.post(ROOT, json!({})).await;
    assert_eq!(denied.status(), 409);
    assert_eq!(denied.header("X-Firstout-Tab-Status"), Some("blocked"));
    assert_eq!(second.get(ME).await.status(), 409);
    assert_eq!(first.get(ME).await.status(), 200);

    assert_eq!(claim(&second, true).await, 204);
    assert_eq!(first.get(ME).await.status(), 409);
    assert_eq!(first.get(ROOT).await.status(), 409);
    assert_eq!(second.get(ROOT).await.status(), 204);
    assert_eq!(second.get(ME).await.status(), 200);
}

#[actix_web::test]
async fn test_signing_out_is_owner_only_and_cannot_reclaim_old_session() {
    let app = TestApp::new().await;
    let (owner, previous, active) = tabs(&app).await;
    let clerk = &app.fakes().clerk;
    assert_eq!(claim(&previous, false).await, 204);
    assert_eq!(claim(&active, true).await, 204);

    assert_eq!(previous.post(SIGN_OUT, Value::Null).await.status(), 409);
    assert!(clerk.calls_to("revoke_session").is_empty());

    assert_eq!(active.post(SIGN_OUT, Value::Null).await.status(), 204);
    let subject = app.value(
        "SELECT to_jsonb(clerk_user_id) AS value FROM users WHERE email = $1",
        &[OWNER_EMAIL],
    );
    let session = format!("sess_test_{}", subject.as_str().unwrap());
    assert_eq!(
        clerk.calls_to("revoke_session"),
        [format!("revoke_session {session}")]
    );
    assert_eq!(owner.get(ME).await.status(), 428);
    assert_eq!(claim(&active, true).await, 409);

    let new_login = active
        .clone()
        .with_bearer(&app.token_for(OWNER_EMAIL).claim("sid", "sess_new").sign());
    assert_eq!(claim(&new_login, false).await, 204);
    assert_eq!(
        clerk.calls_to("session_active").last().unwrap(),
        "session_active sess_new"
    );
    clerk.records().session_active = false;
    assert_eq!(claim(&active, true).await, 409);
    assert_eq!(new_login.get(ME).await.status(), 200);
    assert_eq!(active.get(ME).await.status(), 409);
}

#[actix_web::test]
async fn test_claim_requires_a_verified_staff_session_and_well_formed_tab() {
    let app = TestApp::new().await;
    let (owner, tab, _) = tabs(&app).await;
    assert_eq!(claim(&owner, false).await, 428);
    assert_eq!(claim(&owner.with_header(TAB, "invalid"), false).await, 428);
    assert_eq!(claim(&tab.with_bearer("bad"), false).await, 401);
}

#[actix_web::test]
async fn test_two_first_claims_serialize_on_the_account_row() {
    let app = TestApp::new().await;
    app.create_staff("staff-tab@example.com", "owner");
    let tab = |session: &str| {
        let token = app
            .token_for("staff-tab@example.com")
            .claim("sid", session)
            .sign();
        app.anonymous()
            .with_bearer(&token)
            .with_header(TAB, &Uuid::new_v4().to_string())
    };
    let (first, second) = (tab("sess_first"), tab("sess_second"));
    let (first_status, second_status) = join(claim(&first, false), claim(&second, false)).await;
    let mut statuses = [first_status, second_status];
    statuses.sort_unstable();
    assert_eq!(statuses, [204, 409]);
    let (winner, loser) = if first_status == 204 {
        (first, second)
    } else {
        (second, first)
    };
    assert_eq!(winner.get(ME).await.status(), 200);
    assert_eq!(loser.get(ME).await.status(), 409);
    assert!(app.fakes().clerk.calls_to("session_active").is_empty());
}

#[actix_web::test]
async fn test_takeover_from_another_clerk_session_requires_live_provider_session() {
    let app = TestApp::new().await;
    let (_, primary, new_tab) = tabs(&app).await;
    assert_eq!(claim(&primary, false).await, 204);
    let other = new_tab.with_bearer(
        &app.token_for(OWNER_EMAIL)
            .claim("sid", "sess_other_device")
            .sign(),
    );
    let clerk = &app.fakes().clerk;
    assert_eq!(claim(&other, false).await, 409);
    assert!(clerk.calls_to("session_active").is_empty());
    clerk.records().session_active = false;
    assert_eq!(claim(&other, true).await, 409);
    assert_eq!(primary.get(ME).await.status(), 200);
    clerk.records().session_active = true;
    assert_eq!(claim(&other, true).await, 204);
    assert_eq!(other.get(ME).await.status(), 200);
    assert_eq!(primary.get(ME).await.status(), 409);
}
