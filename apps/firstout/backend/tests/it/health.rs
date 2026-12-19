use serde_json::json;

use crate::support::TestApp;

#[actix_web::test]
async fn test_health_returns_ok() {
    let app = TestApp::new().await;
    let response = app.anonymous().get("/api/v1/health").await;
    assert_eq!(response.expect(200), json!({"status": "ok"}));
    assert_eq!(response.header("cache-control"), Some("no-store"));
}

#[actix_web::test]
async fn test_readiness_without_build_revision_is_public_and_unavailable() {
    let app = TestApp::new().await;
    let response = app.anonymous().get("/api/v1/ready").await;
    assert_eq!(response.expect(503), json!({"status": "unavailable"}));
    assert_eq!(response.header("cache-control"), Some("no-store"));
}
