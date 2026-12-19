use serde_json::json;

use crate::support::{TestApp, clerk::Token};

#[actix_web::test]
async fn test_business_apis_still_reject_unknown_clerk_subject() {
    let app = TestApp::new().await;
    let token = Token::new("unknown_new")
        .organisation("org_new", "new")
        .sign();
    assert_eq!(
        app.anonymous()
            .with_bearer(&token)
            .get("/api/v1/locations")
            .await
            .status(),
        401
    );
}

#[actix_web::test]
async fn test_clerk_enabled_legacy_create_user_cannot_bypass_verified_invitation() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let body = json!({"email": "unverified-reservation@example.com", "password": "synthetic-password", "role": "buyer"});
    let response = owner.post("/api/v1/users", body).await;
    assert_eq!(response.status(), 400);
    assert!(response.detail().contains("Invite staff"));
}
