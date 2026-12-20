//! The storage rules themselves are unit tests in `src/infrastructure/storage.rs`.

use firstout_backend::{application::ports::Storage, infrastructure::storage::LocalStorage};

use crate::support::TestApp;

/// `save` takes the tenant as an argument, so only a transaction without one can ask.
#[actix_web::test]
async fn test_storage_requires_tenant() {
    let app = TestApp::new().await;
    let storage = LocalStorage::new("/nonexistent/firstout");
    let saved = app.state().tx(None, |tx| {
        storage.save(tx.team_id()?, "logo.png", b"synthetic")
    });
    assert_eq!(saved.unwrap_err().to_string(), "Tenant context required");
}
