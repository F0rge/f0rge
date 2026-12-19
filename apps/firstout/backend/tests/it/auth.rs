//! HTTP staff authentication uses signed Clerk sessions only.

use serde_json::json;

use crate::support::{OWNER_EMAIL, TestApp};

const ME: &str = "/api/v1/auth/me";
const RETIRED_COOKIE: &str = "firstout_session";

#[actix_web::test]
async fn test_signed_clerk_me_returns_preserved_team_role_and_permissions() {
    let app = TestApp::new().await;
    let response = app.client_for(OWNER_EMAIL).get(ME).await;
    let body = response.expect(200);
    assert_eq!(body["email"], OWNER_EMAIL);
    assert_eq!(body["role"], "owner");
    assert_eq!(body["team"]["name"], "Firstout");
    assert!(body["team"]["id"].is_string());
    assert!(body.get("default_location_id").is_some());
    let permissions = body["permissions"].as_array().unwrap();
    assert!(
        permissions.contains(&json!("users.manage")) && permissions.contains(&json!("till.sell"))
    );
    assert!(
        response
            .header("set-cookie")
            .is_none_or(|cookie| !cookie.contains(RETIRED_COOKIE))
    );
}

#[actix_web::test]
async fn test_logout_only_deletes_stale_cookie_and_clerk_signout_clears_bearer() {
    let app = TestApp::new().await;
    let owner = app
        .owner()
        .await
        .with_cookie(RETIRED_COOKIE, "stale-local-cookie");
    let response = owner.post("/api/v1/auth/logout", json!(null)).await;
    assert_eq!(response.status(), 204);
    assert!(response.header("set-cookie").unwrap().contains("Max-Age=0"));
    // The local endpoint cannot invalidate an externally issued Clerk token.
    assert_eq!(owner.get(ME).await.status(), 200);
    assert_eq!(
        owner.without_header("Authorization").get(ME).await.status(),
        401
    );
}

#[actix_web::test]
async fn test_disabled_member_cannot_use_a_signed_clerk_session() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let user = app.create_staff("disabled@example.com", "buyer");
    let disabled = owner
        .patch(
            &format!("/api/v1/users/{user}"),
            json!({"is_disabled": true}),
        )
        .await
        .expect(200);
    assert_eq!(disabled["is_disabled"], true);
    assert_eq!(
        app.client_for("disabled@example.com")
            .get(ME)
            .await
            .status(),
        401
    );
}
