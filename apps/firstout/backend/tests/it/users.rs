//! Clerk-linked staff keep local permissions and profile preferences.

use serde_json::json;

use crate::support::{OWNER_EMAIL, TestApp};

const ME: &str = "/api/v1/auth/me";

#[actix_web::test]
async fn test_disabled_home_owner_cannot_count_as_remaining_owner() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let other = app.create_staff("disabled-owner@example.com", "owner");
    let disabled = owner
        .patch(
            &format!("/api/v1/users/{other}"),
            json!({"is_disabled": true}),
        )
        .await
        .expect(200);
    assert_eq!(disabled["is_disabled"], true);
    let me = owner.get(ME).await.expect(200);
    let path = format!("/api/v1/users/{}", me["id"].as_str().unwrap());
    for update in [json!({"is_disabled": true}), json!({"role": "buyer"})] {
        assert_eq!(owner.patch(&path, update).await.status(), 409);
    }
    assert_eq!(owner.get(ME).await.status(), 200);
}

#[actix_web::test]
async fn test_local_identity_credentials_cannot_be_changed() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let identity = || {
        app.rows(
            "SELECT email, password_hash, token_version, clerk_user_id FROM users WHERE email = $1",
            &[OWNER_EMAIL],
        )
    };
    let before = identity();
    let own_path = format!("/api/v1/users/{}", app.person(OWNER_EMAIL));
    for path in ["/api/v1/profile", own_path.as_str()] {
        for (field, value) in [
            ("email", "must-not-change@example.com"),
            ("password", "must-not-change"),
        ] {
            let detail =
                owner.patch(path, json!({field: value})).await.expect(422)["detail"].clone();
            let named = |error: &serde_json::Value| {
                error["loc"].as_array().unwrap().last().unwrap() == field
            };
            assert!(detail.as_array().unwrap().iter().any(named), "{detail}");
            assert_eq!(identity(), before);
            assert_eq!(owner.get(ME).await.status(), 200);
        }
    }
}

#[actix_web::test]
async fn test_profile_self_edit_does_not_require_a_local_password() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let saved = owner
        .patch("/api/v1/profile", json!({"display_name": "Shop Owner"}))
        .await
        .expect(200);
    assert_eq!(saved["display_name"], "Shop Owner");
    assert_eq!(
        owner.get(ME).await.expect(200)["display_name"],
        "Shop Owner"
    );
}

#[actix_web::test]
async fn test_profile_set_and_clear_default_location() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let bedford = app.location_id(&owner, "Bedfordview").await;
    let kramerville = app.location_id(&owner, "Kramerville").await;
    for location in [json!(kramerville), json!(null), json!(bedford)] {
        let saved = owner
            .patch("/api/v1/profile", json!({"default_location_id": location}))
            .await
            .expect(200);
        assert_eq!(saved["default_location_id"], location);
    }
}
