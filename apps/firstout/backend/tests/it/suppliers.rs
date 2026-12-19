//! S3 catalogue suppliers API tests.

use serde_json::json;

use crate::support::TestApp;

#[actix_web::test]
async fn test_create_supplier_defaults_currency_to_usd() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let body = owner
        .post("/api/v1/suppliers", json!({"name": "Acme Imports"}))
        .await
        .expect(201);
    assert_eq!(body["name"], "Acme Imports");
    assert_eq!(body["default_currency"], "USD");
}
