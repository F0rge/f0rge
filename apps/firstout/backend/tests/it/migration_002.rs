//! Migrated lowercase roles still authorize through real signed Clerk HTTP.

use firstout_backend::application::startup;

use crate::support::{OWNER_EMAIL, TestApp};

#[actix_web::test]
async fn test_migration_002_seed_stores_lowercase_role() {
    let app = TestApp::unseeded(|_| {}).await;
    startup::run(app.state()).unwrap();
    assert_eq!(
        app.value(
            "SELECT to_jsonb(role) AS value FROM users WHERE email = $1",
            &[OWNER_EMAIL]
        ),
        "owner"
    );
    let me = app
        .client_for(OWNER_EMAIL)
        .get("/api/v1/auth/me")
        .await
        .expect(200);
    assert_eq!(me["role"], "owner");
    assert_eq!(me["email"], OWNER_EMAIL);
}
