//! Role user seed tests.

use firstout_backend::application::{locations, users};

use crate::support::TestApp;

#[actix_web::test]
async fn test_role_user_seed_backfills_null_till_default() {
    let app = TestApp::new().await;
    app.tx(locations::seed_if_empty);
    app.sql(
        "UPDATE users SET default_location_id = NULL WHERE email = 'till@example.com'",
        &[],
    );
    let bedford = app.value(
        "SELECT to_jsonb(id) AS value FROM locations WHERE name = 'Bedfordview'",
        &[],
    );
    assert!(bedford.is_string());

    app.tx(users::seed_role_users);

    let default = app.value(
        "SELECT to_jsonb(default_location_id) AS value FROM users WHERE email = 'till@example.com'",
        &[],
    );
    assert_eq!(default, bedford);
}
