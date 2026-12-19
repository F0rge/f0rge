//! Migration 120 kept its own copy of the default materials, and the baseline still inserts
//! them. Sign-up gives a new business the live list: changing that must be deliberate.

use serde_json::json;

use crate::support::{TestApp, clerk::Token, factories::clerk::verified_person};

#[actix_web::test]
async fn test_frozen_materials_match_the_model_at_this_revision() {
    // Unseeded: the test template deletes what the migrations inserted.
    let app = TestApp::unseeded(|config| {
        config.tenant_signup_enabled = true;
        config.public_app_url = "https://app.firstout.co.za".into();
    })
    .await;
    let materials = |team_id: &str| {
        app.rows(
            "SELECT name, family, is_archived FROM materials WHERE team_id = $1::uuid ORDER BY name",
            &[team_id],
        )
    };
    let migrated = materials(&app.team_id().to_string());
    assert_eq!(migrated.len(), 18);

    verified_person(&app, "user_materials", "materials@example.com");
    app.fakes().clerk.records().next_id = "org_materials".into();
    let person = app
        .anonymous()
        .with_bearer(&Token::new("user_materials").sign());
    let business = person
        .post(
            "/api/v1/tenant-signup",
            json!({"name": "Materials", "slug": "materials"}),
        )
        .await
        .expect(201);
    assert_eq!(materials(business["id"].as_str().unwrap()), migrated);
}
