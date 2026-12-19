use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{OWNER_EMAIL, TestApp, clerk::Token, factories::clerk::verified_person};

const ME: &str = "/api/v1/auth/me";
const RETIRED_COOKIE: &str = "firstout_session";
/// The key `sign_with_secret` uses, so that only the retired format can be the reason.
const RETIRED_KEY: &str = "test-jwt-secret-for-tests-only-32b";

fn credentials(app: &TestApp) -> Value {
    app.rows(
        "SELECT password_hash, token_version FROM users WHERE email = $1",
        &[OWNER_EMAIL],
    )
    .remove(0)
}

/// Python's `legacy_staff_token`: the retired local format.
fn legacy_token(app: &TestApp) -> String {
    Token::new(&app.person(OWNER_EMAIL).to_string())
        .claim("ver", 0)
        .sign_with_secret()
}

#[actix_web::test]
async fn test_staff_password_and_old_sessions_are_never_authentication() {
    let app = TestApp::with_config(|config| config.jwt_secret = RETIRED_KEY.into()).await;
    let client = app.anonymous();
    let before = credentials(&app);
    for (path, body) in [
        (
            "/api/v1/auth/login",
            json!({"email": OWNER_EMAIL, "password": "change-me-owner"}),
        ),
        (
            "/api/v1/auth/forgot-password",
            json!({"email": OWNER_EMAIL}),
        ),
        (
            "/api/v1/auth/reset-password",
            json!({"token": "owned-old-token", "password": "new-password", "password_confirm": "new-password"}),
        ),
    ] {
        let response = client.post(path, body).await;
        assert_eq!(response.status(), 400);
        assert!(response.detail().contains("Clerk"));
        assert!(response.header("set-cookie").is_none());
    }
    let old = legacy_token(&app);
    let client = client.with_cookie(RETIRED_COOKIE, &old);
    assert_eq!(client.get(ME).await.status(), 401);
    assert_eq!(client.with_bearer(&old).get(ME).await.status(), 401);
    assert_eq!(credentials(&app), before);
}

#[actix_web::test]
async fn test_clerk_unavailable_does_not_restore_legacy_login() {
    let app = TestApp::with_config(|config| {
        config.clerk_enabled = false;
        config.jwt_secret = RETIRED_KEY.into();
    })
    .await;
    let old = legacy_token(&app);
    let client = app.anonymous().with_cookie(RETIRED_COOKIE, &old);
    assert_eq!(client.get(ME).await.status(), 401);
    assert_eq!(client.clone().with_bearer(&old).get(ME).await.status(), 401);
    let login = json!({"email": OWNER_EMAIL, "password": "change-me-owner"});
    assert_eq!(client.post("/api/v1/auth/login", login).await.status(), 400);
}

#[actix_web::test]
async fn test_clerk_subject_preserves_local_owner_without_email_authority() {
    let app = TestApp::new().await;
    // A coarse provider role and an unrelated token email cannot rewrite or transfer the
    // exact subject link or the existing local owner grants.
    let token = app
        .token_for(OWNER_EMAIL)
        .claim("email", "changed-at-provider@example.com");
    let me = app
        .anonymous()
        .with_bearer(&token.sign())
        .get(ME)
        .await
        .expect(200);
    assert!(
        me["permissions"]
            .as_array()
            .unwrap()
            .contains(&json!("users.manage"))
    );
    let unknown = app
        .token_for(OWNER_EMAIL)
        .claim("sub", format!("user_unlinked_{}", Uuid::new_v4().simple()))
        .claim("email", OWNER_EMAIL);
    assert_eq!(
        app.anonymous()
            .with_bearer(&unknown.sign())
            .get(ME)
            .await
            .status(),
        401
    );
}

#[actix_web::test]
async fn test_only_active_no_org_sessions_can_reach_onboarding() {
    let app = TestApp::with_config(|config| config.tenant_signup_enabled = true).await;
    let subject = "user_onboarding";
    verified_person(&app, subject, "onboarding@example.com");
    let person = |status: &str| {
        let token = Token::new(subject).claim("sts", status).sign();
        app.anonymous().with_bearer(&token)
    };
    let path = "/api/v1/tenant-signup/me";
    assert_eq!(person("pending").get(path).await.status(), 401);
    assert!(app.fakes().clerk.calls_to("user").is_empty());
    let me = person("active").get(path).await.expect(200);
    assert_eq!(me["organisations"], json!([]));
}
