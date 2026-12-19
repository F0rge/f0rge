//! Boot fixtures stay off unless SEED_BOOT_FIXTURES is set.

use firstout_backend::application::startup;
use serde_json::{Value, json};

use crate::support::TestApp;

/// The people and customers startup leaves in an empty database.
async fn started(fixtures: bool) -> (Vec<Value>, Vec<Value>) {
    let app = TestApp::unseeded(|config| config.seed_boot_fixtures = fixtures).await;
    startup::run(app.state()).unwrap();
    let column = |query: &str| {
        app.rows(query, &[])
            .into_iter()
            .map(|row| row["value"].clone())
            .collect()
    };
    (
        column("SELECT email AS value FROM users ORDER BY email"),
        column("SELECT name AS value FROM customers"),
    )
}

#[actix_web::test]
async fn test_boot_fixtures_when_enabled_calls_each_seed() {
    let (people, customers) = started(true).await;
    assert_eq!(
        json!(people),
        json!([
            "books@example.com",
            "buyer@example.com",
            "owner@example.com",
            "storefront-integration@system.example.com",
            "till@example.com",
            "warehouse@example.com",
        ])
    );
    assert_eq!(json!(customers), json!(["Walk-in customer"]));
}

#[actix_web::test]
async fn test_boot_fixtures_default_off() {
    let (people, customers) = started(false).await;
    assert_eq!(json!(people), json!(["owner@example.com"]));
    assert!(customers.is_empty());
}
