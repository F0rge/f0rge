//! Directory tables have no row-level security, so the code must ask for a business.

use firstout_backend::{
    application::users::{self, StaffChange},
    domain::error::{Error, Kind, Result},
    infrastructure::db::{Tx, directory},
};
use uuid::Uuid;

use crate::support::{OWNER_EMAIL, TestApp};

type Call = fn(&mut Tx<'_>) -> Result<()>;

#[track_caller]
fn refused(result: Result<()>, words: &str) {
    let error = result.expect_err("expected a refusal");
    assert_eq!(error.kind(), Some(Kind::Unauthorized), "{error}");
    assert!(error.to_string().contains(words), "{error}");
}

#[actix_web::test]
async fn test_directory_crud_without_context_fails_before_database() {
    let app = TestApp::new().await;
    let calls: [(&str, Call); 6] = [
        ("list", |tx| users::list(tx).map(drop)),
        ("list_by_ids", |tx| {
            users::list_by_ids(tx, &[Uuid::new_v4()]).map(drop)
        }),
        ("get", |tx| users::get(tx, Uuid::new_v4()).map(drop)),
        ("update", |tx| {
            users::update(tx, Uuid::new_v4(), &StaffChange::default()).map(drop)
        }),
        ("seed_role_users", |tx| users::seed_role_users(tx)),
        ("storefront_actor", |tx| {
            users::ensure_storefront_actor(tx, None).map(drop)
        }),
    ];
    for (name, call) in calls {
        app.take_statements();
        refused(app.state().tx(None, call), "Tenant context required");
        let asked: Vec<String> = app
            .take_statements()
            .into_iter()
            .filter(|sql| sql.contains("\"users\""))
            .collect();
        assert!(asked.is_empty(), "{name} asked {asked:?}");
    }
}

/// Python refuses a foreign object at every generic CRUD method. Here no function takes
/// one: each looks the person up inside the active business first.
#[actix_web::test]
async fn test_directory_write_rejects_other_tenant_object() {
    let app = TestApp::new().await;
    let other = app.add_team("other");
    app.sql(
        "INSERT INTO users (id, team_id, email, password_hash, role, is_disabled, token_version, created_at, updated_at)
         VALUES (gen_random_uuid(), $1::uuid, 'other@example.com', 'x', 'owner', false, 0, now(), now())",
        &[&other.to_string()],
    );
    app.sql(
        "INSERT INTO memberships (id, user_id, team_id, role, permission_source, is_disabled, is_legacy_home, created_at, updated_at)
         SELECT gen_random_uuid(), id, team_id, role, 'legacy', false, true, now(), now() FROM users WHERE email = 'other@example.com'",
        &[],
    );
    let stranger = app.person("other@example.com");
    let owner = app.owner().await;
    let path = format!("/api/v1/users/{stranger}");
    let before = app.rows("SELECT * FROM users WHERE email = 'other@example.com'", &[]);
    for change in [
        serde_json::json!({"display_name": "Taken"}),
        serde_json::json!({"is_disabled": true}),
    ] {
        assert_eq!(owner.patch(&path, change).await.status(), 404);
    }
    let listed = owner.get("/api/v1/users").await.expect(200);
    assert!(
        listed
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["id"] != stranger.to_string())
    );
    assert_eq!(
        app.rows("SELECT * FROM users WHERE email = 'other@example.com'", &[]),
        before
    );
    // A transaction that belongs to one business cannot be moved to another.
    let moved = app
        .state()
        .tx(Some(app.team_id()), |tx| tx.enter_tenant(other));
    refused(moved, "Cannot switch tenant");
}

#[actix_web::test]
async fn test_storefront_actor_requires_matching_tenant_context() {
    let app = TestApp::new().await;
    refused(
        app.state().tx(None, |tx| {
            users::ensure_storefront_actor(tx, None).map(drop)
        }),
        "Tenant context required",
    );
    let mismatch = app.state().tx(Some(Uuid::new_v4()), |tx| {
        users::ensure_storefront_actor(tx, Some(Uuid::new_v4()))
    });
    let error: Error = mismatch.unwrap_err();
    assert_eq!(error.kind(), Some(Kind::Validation));
    assert!(error.to_string().contains("does not match"));
    // With the right business it finds the actor the seed made.
    let actor = app.tx(|tx| users::ensure_storefront_actor(tx, Some(tx.team_id()?)));
    let known = app.tx(|tx| {
        Ok(directory::user_by_email(
            tx,
            "storefront-integration@system.example.com",
        )?)
    });
    assert_eq!(known.map(|user| user.id), Some(actor));
    assert_ne!(app.person(OWNER_EMAIL), actor);
}
