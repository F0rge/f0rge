use firstout_backend::{application::permissions, domain::error::Error};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, OWNER_EMAIL, Response, TestApp,
    clerk::{Token, unix_now},
    factories::clerk::{
        WEBHOOK_SECRET, person_with, send_webhook, verified_person, webhook_headers,
    },
};

const SIGNUP: &str = "/api/v1/tenant-signup";
const SIGNUP_ME: &str = "/api/v1/tenant-signup/me";
const INVITATIONS: &str = "/api/v1/organisations/current/invitations";
const SETTINGS: &str = "/api/v1/settings";
const SUBJECT: &str = "user_new";
const EMAIL: &str = "new-business-owner@example.com";

/// Python's `signup_enabled` and `provider()`: Clerk knows `SUBJECT`, and hands out
/// `org_new_business`.
async fn signup_app() -> TestApp {
    let app = TestApp::with_config(|config| {
        config.tenant_signup_enabled = true;
        config.public_app_url = "https://app.firstout.co.za".into();
    })
    .await;
    verified_person(&app, SUBJECT, EMAIL);
    app.fakes().clerk.records().next_id = "org_new_business".into();
    app
}

/// Signed in at Clerk, without an organisation.
fn account(app: &TestApp, subject: &str) -> Client {
    app.anonymous().with_bearer(&Token::new(subject).sign())
}

async fn sign_up(app: &TestApp, subject: &str, name: &str, slug: &str) -> Response {
    account(app, subject)
        .post(SIGNUP, json!({"name": name, "slug": slug}))
        .await
}

fn text<'a>(record: &'a Value, field: &str) -> &'a str {
    record[field].as_str().unwrap()
}

/// A session in a business, from what sign-up answered.
fn member(app: &TestApp, subject: &str, business: &Value) -> Client {
    let token =
        Token::new(subject).organisation(text(business, "clerk_org_id"), text(business, "slug"));
    app.anonymous().with_bearer(&token.sign())
}

fn attempt(app: &TestApp, slug: &str) -> Value {
    app.rows(
        "SELECT clerk_user_id, clerk_org_id, result_team_id FROM tenant_provisioning_attempts WHERE slug = $1",
        &[slug],
    )
    .remove(0)
}

#[actix_web::test]
async fn test_no_org_signup_is_idempotent_and_bootstraps_empty_business() {
    let app = signup_app().await;
    let body =
        json!({"name": "New business", "slug": "new-business", "location_name": "My showroom"});
    let person = account(&app, SUBJECT);
    let first = person.post(SIGNUP, body.clone()).await.expect(201);
    let second = person.post(SIGNUP, body).await.expect(201);
    assert_eq!(first, second);
    assert_eq!(app.fakes().clerk.calls_to("ensure_organisation").len(), 1);
    assert_eq!(first["url"], "https://app.firstout.co.za/");

    let team_id = text(&first, "id");
    let count = |table: &str| {
        let query =
            format!("SELECT to_jsonb(count(*)) AS value FROM {table} WHERE team_id = $1::uuid");
        app.value(&query, &[team_id]).as_i64().unwrap()
    };
    assert_eq!(count("roles"), 5);
    assert!(count("accounts") > 20);
    assert_eq!(
        app.rows(
            "SELECT name FROM locations WHERE team_id = $1::uuid",
            &[team_id]
        ),
        [json!({"name": "My showroom"})]
    );
    assert_eq!(
        app.rows(
            "SELECT legal_name, address, vat_number FROM team_settings WHERE team_id = $1::uuid",
            &[team_id]
        ),
        [json!({"legal_name": "New business", "address": "", "vat_number": ""})]
    );
    assert_eq!(
        app.rows(
            "SELECT u.password_hash, m.role FROM users u
             JOIN memberships m ON m.user_id = u.id AND m.team_id = $2::uuid
             WHERE u.clerk_user_id = $1",
            &[SUBJECT, team_id]
        ),
        [json!({"password_hash": "!clerk-only", "role": "owner"})]
    );
}

#[actix_web::test]
async fn test_new_organisation_can_save_and_clear_optional_business_details() {
    let app = signup_app().await;
    let business = sign_up(&app, SUBJECT, "New business", "settings-business")
        .await
        .expect(201);
    let owner = member(&app, SUBJECT, &business);
    let saved = async || owner.get(SETTINGS).await.expect(200);

    let initial = saved().await;
    assert_eq!(
        (&initial["address"], &initial["vat_number"]),
        (&json!(""), &json!(""))
    );
    let answer = owner
        .patch(
            SETTINGS,
            json!({
                "legal_name": "New legal business",
                "trading_name": "New trading business",
                "address": "Synthetic business address",
                "vat_number": "",
            }),
        )
        .await
        .expect(200);
    assert_eq!(answer["vat_number"], "");
    let persisted = saved().await;
    assert_eq!(persisted["legal_name"], "New legal business");
    assert_eq!(persisted["address"], "Synthetic business address");
    assert_eq!(persisted["vat_number"], "");

    let populated = owner
        .patch(SETTINGS, json!({"vat_number": "4123456789"}))
        .await
        .expect(200);
    assert_eq!(populated["vat_number"], "4123456789");
    owner
        .patch(SETTINGS, json!({"address": "", "vat_number": ""}))
        .await
        .expect(200);
    let persisted = saved().await;
    assert_eq!(persisted["address"], "");
    assert_eq!(persisted["vat_number"], "");
    assert_eq!(persisted["legal_name"], "New legal business");

    let blank_name = owner
        .patch(
            SETTINGS,
            json!({"legal_name": "", "address": "", "vat_number": ""}),
        )
        .await
        .expect(422);
    let faults = blank_name["detail"].as_array().unwrap();
    let places: Vec<&Value> = faults.iter().map(|fault| &fault["loc"]).collect();
    assert_eq!(places, [&json!(["body", "legal_name"])]);
}

#[actix_web::test]
async fn test_signup_rejects_existing_email_without_immutable_clerk_link() {
    let app = signup_app().await;
    verified_person(&app, "user_unlinked", OWNER_EMAIL);
    let refused = sign_up(&app, "user_unlinked", "Attack", "cannot-link-existing").await;
    assert_eq!(refused.status(), 409, "{}", refused.text());
    assert!(refused.detail().contains("existing staff account"));
    assert!(app.fakes().clerk.calls_to("ensure_organisation").is_empty());
    assert_eq!(
        app.rows(
            "SELECT clerk_user_id FROM users WHERE email = $1",
            &[OWNER_EMAIL]
        ),
        [json!({"clerk_user_id": null})]
    );
}

#[actix_web::test]
async fn test_signup_rejects_unverified_primary_email_before_side_effect() {
    let app = signup_app().await;
    person_with(&app, SUBJECT, EMAIL, "unverified");
    let refused = sign_up(&app, SUBJECT, "Unverified", "unverified").await;
    assert_eq!(refused.status(), 400, "{}", refused.text());
    assert!(refused.detail().contains("Verify your primary"));
    assert!(app.fakes().clerk.calls_to("ensure_organisation").is_empty());
}

#[actix_web::test]
async fn test_signup_attempt_is_persisted_before_provider_failure() {
    let app = signup_app().await;
    app.fakes().clerk.fail_next(
        "ensure_organisation",
        Error::internal("synthetic provider timeout"),
    );
    let failed = sign_up(&app, SUBJECT, "Retry", "retry-business").await;
    assert_eq!(failed.status(), 500, "{}", failed.text());
    let reserved = attempt(&app, "retry-business");
    assert_eq!(reserved["clerk_user_id"], SUBJECT);
    assert_eq!(reserved["result_team_id"], Value::Null);

    // Python's provider knows every subject under the same address.
    verified_person(&app, "user_other", EMAIL);
    let refused = sign_up(&app, "user_other", "Retry", "retry-business").await;
    assert_eq!(refused.status(), 409, "{}", refused.text());
    assert!(refused.detail().contains("another signup"));
}

#[actix_web::test]
async fn test_bootstrap_failure_keeps_external_org_for_safe_retry() {
    let app = signup_app().await;
    verified_person(&app, "user_bootstrap", "retry-bootstrap@example.com");
    // A real uniqueness failure after the remote side effect succeeds: another business
    // already has the organisation Clerk is about to hand out.
    app.sql(
        "INSERT INTO teams (id, name, slug, clerk_org_id, status, created_at, updated_at)
         VALUES (gen_random_uuid(), 'Synthetic conflicting mapping', 'conflicting-mapping', 'org_new_business', 'active', now(), now())",
        &[],
    );
    let failed = sign_up(&app, "user_bootstrap", "Bootstrap", "retry-bootstrap").await;
    assert_eq!(failed.status(), 500, "{}", failed.text());
    let kept = attempt(&app, "retry-bootstrap");
    assert_eq!(kept["clerk_org_id"], "org_new_business");
    assert_eq!(kept["result_team_id"], Value::Null);
    let created = || app.rows("SELECT id FROM teams WHERE slug = 'retry-bootstrap'", &[]);
    assert!(created().is_empty());

    app.sql("DELETE FROM teams WHERE slug = 'conflicting-mapping'", &[]);
    let result = sign_up(&app, "user_bootstrap", "Bootstrap", "retry-bootstrap")
        .await
        .expect(201);
    assert_eq!(result["clerk_org_id"], "org_new_business");
    assert_eq!(app.fakes().clerk.calls_to("ensure_organisation").len(), 1);
}

#[actix_web::test]
async fn test_invitation_cap_role_validation_revoke_and_idempotency() {
    let app = signup_app().await;
    let owner = app.owner().await;
    let invite = async |role: &str| {
        let body = json!({"email": "staff-new@example.com", "role": role});
        let refused = owner.post(INVITATIONS, body).await;
        assert_eq!(refused.status(), 400, "{}", refused.text());
        refused.detail()
    };
    assert!(
        invite("unknown-role")
            .await
            .contains("existing Firstout role")
    );
    // Role seed has five existing role accounts plus owner: cap must refuse.
    let members = (0..5).map(|index| json!({"id": index.to_string()}));
    app.fakes()
        .clerk
        .records()
        .members
        .insert(app.clerk_org_id(), members.collect());
    assert!(invite("till").await.contains("supports 5 staff"));
}

#[actix_web::test]
async fn test_business_apis_still_reject_unknown_clerk_subject() {
    let app = TestApp::new().await;
    let token = Token::new("unknown_new")
        .organisation("org_new", "new")
        .sign();
    assert_eq!(
        app.anonymous()
            .with_bearer(&token)
            .get("/api/v1/locations")
            .await
            .status(),
        401
    );
}

/// Python writes the business, its owner and its roles as rows; signing up makes the same.
#[actix_web::test]
async fn test_revoked_invite_can_be_reissued_with_a_new_marker_and_role() {
    let app = signup_app().await;
    let clerk = &app.fakes().clerk;
    clerk.records().next_id = "org_lifecycle".into();
    let business = sign_up(&app, SUBJECT, "Invite lifecycle", "invite-lifecycle")
        .await
        .expect(201);
    let owner = member(&app, SUBJECT, &business);
    clerk.records().next_id = "orginv_new".into();

    let invite = async |role: &str| {
        let body = json!({"email": "new-invite@example.com", "role": role});
        owner.post(INVITATIONS, body).await.expect(201)
    };
    let first = invite("till").await;
    assert_eq!(invite("till").await, first);
    assert_eq!(clerk.calls_to("invite").len(), 1);

    let path = format!("{INVITATIONS}/{}", text(&first, "id"));
    owner.delete(&path).await.expect(204);
    // The port takes no requester: Clerk is asked with the server's own authority.
    assert_eq!(
        clerk.calls_to("revoke_invitation"),
        ["revoke_invitation org_lifecycle orginv_new"]
    );
    let second = invite("buyer").await;
    assert_ne!(second["id"], first["id"]);
    assert_eq!(second["role"], "buyer");
    assert_eq!(second["status"], "pending");
    assert_eq!(
        app.rows(
            "SELECT status FROM tenant_invitations WHERE id = $1::uuid",
            &[text(&first, "id")]
        ),
        [json!({"status": "revoked"})]
    );
    assert_eq!(clerk.calls_to("invite").len(), 2);
}

#[actix_web::test]
async fn test_clerk_only_home_staff_role_and_disabled_changes_are_membership_scoped() {
    let app = signup_app().await;
    let business = sign_up(&app, SUBJECT, "Role business", "role-business")
        .await
        .expect(201);
    let owner = member(&app, SUBJECT, &business);
    let team_id: Uuid = text(&business, "id").parse().unwrap();
    let staff = Uuid::new_v4();
    app.sql(
        "INSERT INTO users (id, team_id, email, clerk_user_id, password_hash, role, is_disabled, token_version, created_at, updated_at)
         VALUES ($1::uuid, $2::uuid, 'role-staff@example.com', 'user_role_staff', '!clerk-only', 'buyer', false, 0, now(), now())",
        &[&staff.to_string(), &team_id.to_string()],
    );
    app.sql(
        "INSERT INTO memberships (id, user_id, team_id, role, permission_source, is_disabled, is_legacy_home, created_at, updated_at)
         VALUES (gen_random_uuid(), $1::uuid, $2::uuid, 'buyer', 'legacy', false, false, now(), now())",
        &[&staff.to_string(), &team_id.to_string()],
    );
    let keys = || {
        app.state()
            .tx(Some(team_id), |tx| permissions::keys_for_user(tx, staff))
            .unwrap()
    };
    let holds = |key: &str| keys().contains(key);
    let membership = || {
        app.rows(
            "SELECT m.role, m.is_disabled, u.is_disabled AS person_disabled
             FROM memberships m JOIN users u ON u.id = m.user_id WHERE u.id = $1::uuid",
            &[&staff.to_string()],
        )
        .remove(0)
    };
    let path = format!("/api/v1/users/{staff}");

    assert!(holds("po.raise"));
    owner
        .patch(&path, json!({"role": "till"}))
        .await
        .expect(200);
    assert_eq!(membership()["role"], "till");
    assert!(!holds("po.raise"));
    assert!(holds("till.sell"));
    owner
        .patch(&path, json!({"is_disabled": true}))
        .await
        .expect(200);
    assert_eq!(membership()["is_disabled"], true);
    // One business cannot disable the global identity.
    assert_eq!(membership()["person_disabled"], false);
    assert!(keys().is_empty());
}

#[actix_web::test]
async fn test_clerk_enabled_legacy_create_user_cannot_bypass_verified_invitation() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let body = json!({"email": "unverified-reservation@example.com", "password": "synthetic-password", "role": "buyer"});
    let response = owner.post("/api/v1/users", body).await;
    assert_eq!(response.status(), 400);
    assert!(response.detail().contains("Invite staff"));
}

#[actix_web::test]
async fn test_no_org_me_route_accepts_only_signed_identity_boundary() {
    let app = signup_app().await;
    let token = Token::new(SUBJECT).claim("sts", "active").sign();
    let me = app
        .anonymous()
        .with_bearer(&token)
        .get(SIGNUP_ME)
        .await
        .expect(200);
    assert_eq!(me["email"], EMAIL);
    assert_eq!(me["organisations"], json!([]));
    assert_eq!(app.anonymous().get(SIGNUP_ME).await.status(), 401);
}

#[actix_web::test]
async fn test_existing_org_selection_works_when_creation_is_disabled() {
    for billing_disabled in [true, false] {
        let app = TestApp::with_config(|config| {
            config.tenant_signup_enabled = false;
            config.billing_disabled = billing_disabled;
        })
        .await;
        let subject = "user_existing_selection";
        app.sql(
            "UPDATE users SET clerk_user_id = $1 WHERE email = $2",
            &[subject, OWNER_EMAIL],
        );
        app.sql(
            "UPDATE teams SET clerk_org_id = 'org_existing_selection' WHERE id = $1::uuid",
            &[&app.team_id().to_string()],
        );
        verified_person(&app, subject, OWNER_EMAIL);
        let token = Token::new(subject).claim("sts", "active").sign();
        let person = app.anonymous().with_bearer(&token);

        let me = person.get(SIGNUP_ME).await.expect(200);
        assert_eq!(me["organisations"][0]["id"], app.team_id().to_string());
        assert_eq!(app.anonymous().get(SIGNUP_ME).await.status(), 401);
        for path in [SIGNUP, "/api/v1/tenant-signup/preview"] {
            let body = json!({"name": "Blocked business", "slug": "blocked-business"});
            let blocked = person.post(path, body).await;
            assert_eq!(blocked.status(), 400, "{path}: {}", blocked.text());
        }
        assert!(app.fakes().clerk.calls_to("ensure_organisation").is_empty());

        person_with(&app, subject, OWNER_EMAIL, "unverified");
        assert_eq!(person.get(SIGNUP_ME).await.status(), 400);
        verified_person(&app, subject, OWNER_EMAIL);
        app.sql(
            "UPDATE users SET is_disabled = true WHERE email = $1",
            &[OWNER_EMAIL],
        );
        assert_eq!(person.get(SIGNUP_ME).await.status(), 401);
    }
}

#[actix_web::test]
async fn test_canonical_webhook_state_wins_over_event_order_and_preserves_home() {
    let app = TestApp::with_config(|config| {
        config.clerk_webhook_secret = WEBHOOK_SECRET.into();
        config.clerk_webhook_reconcile_enabled = true;
    })
    .await;
    let subject = "user_webhook";
    let person = app.person(OWNER_EMAIL).to_string();
    app.sql(
        "UPDATE users SET clerk_user_id = $1 WHERE id = $2::uuid",
        &[subject, &person],
    );
    app.sql(
        "UPDATE teams SET clerk_org_id = 'org_webhook_home' WHERE id = $1::uuid",
        &[&app.team_id().to_string()],
    );
    let other = app.add_team("webhook-other").to_string();
    let other_org = "org_webhook-other";
    app.sql(
        "INSERT INTO memberships (id, user_id, team_id, role, permission_source, is_disabled, is_legacy_home, created_at, updated_at)
         VALUES (gen_random_uuid(), $1::uuid, $2::uuid, 'buyer', 'legacy', false, false, now(), now())",
        &[&person, &other],
    );
    let disabled = |team: &str| {
        app.value(
            "SELECT to_jsonb(is_disabled) AS value FROM memberships WHERE user_id = $1::uuid AND team_id = $2::uuid",
            &[&person, team],
        )
    };
    let client = app.anonymous();
    let send = async |event_id: &str, kind: &str, organisation: &str| {
        let payload = json!({
            "type": format!("organizationMembership.{kind}"),
            "data": {
                "organization": {"id": organisation},
                "public_user_data": {"user_id": subject},
            },
        })
        .to_string();
        let headers = webhook_headers(event_id, unix_now(), &payload);
        let answer = send_webhook(&client, &headers, &payload).await.expect(200);
        text(&answer, "status").to_owned()
    };

    let live = json!({"id": "om_live", "public_user_data": {"user_id": subject}});
    let clerk = &app.fakes().clerk;
    clerk
        .records()
        .members
        .insert(other_org.into(), vec![live.clone()]);
    clerk
        .records()
        .members
        .insert("org_webhook_home".into(), vec![live]);
    assert_eq!(
        send("msg_old_delete", "deleted", other_org).await,
        "processed"
    );
    // Stale deletion cannot revoke an existing provider membership.
    assert_eq!(disabled(&other), false);

    clerk.records().members.clear();
    send("msg_new_delete", "updated", other_org).await;
    assert_eq!(disabled(&other), true);

    send("msg_home_delete", "deleted", "org_webhook_home").await;
    let home = app.rows(
        "SELECT is_legacy_home, is_disabled FROM memberships WHERE user_id = $1::uuid AND team_id = $2::uuid",
        &[&person, &app.team_id().to_string()],
    );
    assert_eq!(
        home,
        [json!({"is_legacy_home": true, "is_disabled": false})]
    );
    assert_eq!(
        send("msg_home_delete", "deleted", "org_webhook_home").await,
        "duplicate"
    );
    assert_eq!(
        app.rows(
            "SELECT is_disabled FROM users WHERE id = $1::uuid",
            &[&person]
        ),
        [json!({"is_disabled": false})]
    );
}
