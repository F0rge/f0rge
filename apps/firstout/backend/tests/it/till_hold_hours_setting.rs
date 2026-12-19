//! Sale hold time setting (`till_hold_hours`), spec #979 / ticket #982.

use serde_json::json;

use crate::support::TestApp;

#[actix_web::test]
async fn test_books_cannot_change_till_hold_hours() {
    let app = TestApp::new().await;
    let books = app.sign_in("books@example.com").await;
    let refused = books
        .patch("/api/v1/settings", json!({"till_hold_hours": 5}))
        .await;
    assert_eq!(refused.status(), 403);
}
