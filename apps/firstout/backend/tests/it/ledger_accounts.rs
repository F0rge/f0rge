//! S6 ledger chart of accounts tests.

use serde_json::json;

use crate::support::{TestApp, factories::ledger::id_of, row};

#[actix_web::test]
async fn test_patch_account_name() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let accounts = owner.get("/api/v1/accounts").await.expect(200);
    let bank = row(&accounts, "code", "1100");
    let renamed = owner
        .patch(
            &format!("/api/v1/accounts/{}", id_of(bank)),
            json!({"name": "Main Bank"}),
        )
        .await
        .expect(200);
    assert_eq!(renamed["name"], "Main Bank");
}
