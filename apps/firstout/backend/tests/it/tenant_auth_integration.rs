use firstout_backend::application::{permissions, roles};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    OWNER_EMAIL, TestApp,
    clerk::{Token, unix_now},
    factories::clerk::{WEBHOOK_SECRET, send_webhook, webhook_headers},
    row,
};

const ME: &str = "/api/v1/auth/me";

#[actix_web::test]
async fn test_signed_host_mismatch_preserves_permissions() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let before = owner.get(ME).await.expect(200);
    let mismatch = owner
        .clone()
        .with_header("host", "other.app.firstout.co.za")
        .get(ME)
        .await;
    assert_eq!(mismatch.status(), 403);
    let after = owner.get(ME).await.expect(200);
    assert_eq!(before["permissions"], after["permissions"]);
}

#[actix_web::test]
async fn test_clerk_membership_and_bad_bearer_never_falls_back() {
    let app = TestApp::with_config(|config| {
        config.jwt_secret = "test-jwt-secret-for-tests-only-32b".into();
    })
    .await;
    let legacy = Token::new(&app.person(OWNER_EMAIL).to_string())
        .claim("ver", 0)
        .sign_with_secret();
    let owner = app.owner().await.with_cookie("firstout_session", &legacy);
    // The token's coarse org:member claim must preserve the local owner grant.
    let me = owner.get(ME).await.expect(200);
    assert!(
        me["permissions"]
            .as_array()
            .unwrap()
            .contains(&json!("users.manage"))
    );
    assert_eq!(
        owner
            .clone()
            .with_bearer("forged-token")
            .get(ME)
            .await
            .status(),
        401
    );
    assert_eq!(owner.get(ME).await.status(), 200);
}

#[actix_web::test]
async fn test_disabled_user_rejected_by_clerk() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    app.sql(
        "UPDATE users SET is_disabled = true WHERE email = $1",
        &[OWNER_EMAIL],
    );
    assert_eq!(owner.get(ME).await.status(), 401);
}

const STAFF: &str = "cross-org-staff@example.com";

/// A buyer at home who owns another business. Returns their ID, the other business and a
/// token for it.
fn staff_in_two_organisations(app: &TestApp) -> (Uuid, Uuid, String) {
    let staff = app.create_staff(STAFF, "buyer");
    let other = app.add_team("independent-org");
    app.sql(
        "INSERT INTO memberships (id, user_id, team_id, role, permission_source, is_disabled, is_legacy_home, created_at, updated_at)
         VALUES (gen_random_uuid(), $1::uuid, $2::uuid, 'owner', 'legacy', false, false, now(), now())",
        &[&staff.to_string(), &other.to_string()],
    );
    let token = app
        .token_for(STAFF)
        .organisation("org_independent-org", "independent-org")
        .sign();
    (staff, other, token)
}

fn home_membership_disabled(app: &TestApp, staff: Uuid) -> Value {
    app.value(
        "SELECT to_jsonb(is_disabled) AS value FROM memberships WHERE user_id = $1::uuid AND is_legacy_home",
        &[&staff.to_string()],
    )
}

fn person_disabled(app: &TestApp) -> Value {
    app.value(
        "SELECT to_jsonb(is_disabled) AS value FROM users WHERE email = $1",
        &[STAFF],
    )
}

#[actix_web::test]
async fn test_home_disable_preserves_other_org_and_reenable() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (staff, other, other_token) = staff_in_two_organisations(&app);
    let home = app.client_for(STAFF);
    let away = app.anonymous().with_bearer(&other_token);
    let path = format!("/api/v1/users/{staff}");

    assert_eq!(home.get(ME).await.status(), 200);
    let disabled = owner
        .patch(&path, json!({"is_disabled": true}))
        .await
        .expect(200);
    assert_eq!(disabled["is_disabled"], true);
    assert_eq!(home_membership_disabled(&app, staff), true);
    assert_eq!(person_disabled(&app), false);
    assert!(
        app.tx(|tx| permissions::keys_for_user(tx, staff))
            .is_empty()
    );
    assert_eq!(home.get(ME).await.status(), 401);

    let me = away.get(ME).await.expect(200);
    assert_eq!(me["team"]["id"], other.to_string());
    assert!(
        me["permissions"]
            .as_array()
            .unwrap()
            .contains(&json!("users.manage"))
    );
    let others = away.get("/api/v1/users").await.expect(200);
    assert_eq!(row(&others, "id", &staff.to_string())["is_disabled"], false);
    assert_eq!(
        away.patch(&path, json!({"is_disabled": true}))
            .await
            .status(),
        409
    );

    let enabled = owner
        .patch(&path, json!({"is_disabled": false}))
        .await
        .expect(200);
    assert_eq!(enabled["is_disabled"], false);
    assert_eq!(home.get(ME).await.status(), 200);
    assert_eq!(away.get(ME).await.status(), 200);
}

#[actix_web::test]
async fn test_org_reenable_cannot_clear_global_disabled_identity() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (staff, _, other_token) = staff_in_two_organisations(&app);
    app.sql(
        "UPDATE users SET is_disabled = true WHERE id = $1::uuid",
        &[&staff.to_string()],
    );
    app.sql(
        "UPDATE memberships SET is_disabled = true WHERE user_id = $1::uuid AND is_legacy_home",
        &[&staff.to_string()],
    );

    let enabled = owner
        .patch(
            &format!("/api/v1/users/{staff}"),
            json!({"is_disabled": false}),
        )
        .await
        .expect(200);
    assert_eq!(enabled["is_disabled"], true);
    assert_eq!(person_disabled(&app), true);
    assert_eq!(home_membership_disabled(&app, staff), false);
    assert!(
        app.tx(|tx| permissions::keys_for_user(tx, staff))
            .is_empty()
    );
    assert_eq!(app.client_for(STAFF).get(ME).await.status(), 401);
    assert_eq!(
        app.anonymous()
            .with_bearer(&other_token)
            .get(ME)
            .await
            .status(),
        401
    );
}

#[actix_web::test]
async fn test_signed_delete_webhook_is_idempotent_and_preserves_home() {
    let app =
        TestApp::with_config(|config| config.clerk_webhook_secret = WEBHOOK_SECRET.into()).await;
    let owner = app.owner().await;
    let home = || {
        app.rows(
            "SELECT id FROM memberships WHERE user_id = $1::uuid AND is_legacy_home",
            &[&app.person(OWNER_EMAIL).to_string()],
        )
    };
    let before = home();
    assert_eq!(before.len(), 1);
    let payload =
        json!({"type": "organizationMembership.deleted", "data": {"id": "om_fake"}}).to_string();
    let headers = webhook_headers("msg_synthetic_delete", unix_now(), &payload);
    send_webhook(&owner, &headers, &payload).await.expect(200);
    let second = send_webhook(&owner, &headers, &payload).await;
    assert_eq!(second.json()["status"], "duplicate");
    assert_eq!(home(), before);
    assert_eq!(owner.get(ME).await.status(), 200);
    let forged = send_webhook(&owner, &headers, &format!("{payload} ")).await;
    assert_eq!(forged.status(), 400);
    let event = app.rows(
        "SELECT svix_id FROM clerk_webhook_events WHERE svix_id = 'msg_synthetic_delete'",
        &[],
    );
    assert_eq!(event.len(), 1);
}

#[actix_web::test]
async fn test_legacy_trade_cookie_and_hs_bearer_are_rejected() {
    // The key the retired token is signed with, so that only its format can be the reason.
    let app = TestApp::with_config(|config| {
        config.jwt_secret = "test-jwt-secret-for-tests-only-32b".into();
    })
    .await;
    let owner = app.owner().await;
    let customer = owner
        .post(
            "/api/v1/customers",
            json!({"name": "Synthetic retired trade", "customer_type": "trade"}),
        )
        .await
        .expect(201);
    let portal_user = Uuid::new_v4().to_string();
    app.sql(
        "INSERT INTO customer_portal_users (id, customer_id, email, password_hash, is_disabled, created_at, updated_at)
         VALUES ($1::uuid, $2::uuid, 'legacy-trade@example.com', 'retained-unused-digest', false, now(), now())",
        &[&portal_user, customer["id"].as_str().unwrap()],
    );
    let token = Token::new(&portal_user)
        .claim("typ", "customer")
        .claim("team_id", app.team_id().to_string())
        .sign_with_secret();
    let portal_me = "/api/v1/portal/me";
    let cookie = app
        .anonymous()
        .with_cookie("firstout_customer_session", &token);
    assert_eq!(cookie.get(portal_me).await.status(), 401);
    assert_eq!(cookie.get(ME).await.status(), 401);
    let bearer = app.anonymous().with_bearer(&token);
    assert_eq!(bearer.get(portal_me).await.status(), 401);
}

#[actix_web::test]
async fn test_role_seed_does_not_reduce_existing_grants() {
    let app = TestApp::new().await;
    app.sql(
        "INSERT INTO role_permissions (role_id, key) SELECT id, 'till.sell' FROM roles WHERE slug = 'buyer'",
        &[],
    );
    app.tx(roles::seed);
    let kept = app.rows(
        "SELECT p.key FROM role_permissions p JOIN roles r ON r.id = p.role_id WHERE r.slug = 'buyer' ORDER BY p.key",
        &[],
    );
    assert!(kept.contains(&json!({"key": "till.sell"})), "{kept:?}");
}

#[actix_web::test]
async fn test_unknown_clerk_subject_cannot_link_existing_email() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let subject = || {
        app.value(
            "SELECT to_jsonb(clerk_user_id) AS value FROM users WHERE email = $1",
            &[OWNER_EMAIL],
        )
    };
    let original = subject();
    let unknown = app
        .token_for(OWNER_EMAIL)
        .claim("sub", "user_unknown_subject")
        .claim("email", OWNER_EMAIL);
    assert_eq!(
        app.anonymous()
            .with_bearer(&unknown.sign())
            .get(ME)
            .await
            .status(),
        401
    );
    assert_eq!(subject(), original);
    assert_eq!(owner.get(ME).await.status(), 200);
}
