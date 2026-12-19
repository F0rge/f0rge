//! Historical session settings never issue or extend a local login session.

use serde_json::json;

use crate::support::{OWNER_EMAIL, TestApp, clerk::unix_now};

const ME: &str = "/api/v1/auth/me";

#[actix_web::test]
async fn test_local_ttl_cannot_extend_an_expired_signed_clerk_token() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let refused = owner
        .patch("/api/v1/settings", json!({"session_ttl_hours": 720}))
        .await;
    assert_eq!(refused.status(), 400);

    let now = unix_now();
    let expired = app
        .token_for(OWNER_EMAIL)
        .claim("iat", now - 120)
        .claim("nbf", now - 120)
        .claim("exp", now - 60);
    let late = owner.clone().with_bearer(&expired.sign());
    assert_eq!(late.get(ME).await.status(), 401);
    assert_eq!(owner.get(ME).await.status(), 200);
}
