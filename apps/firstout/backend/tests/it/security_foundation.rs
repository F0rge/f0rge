//! Attacks on the foundation, from the security review of it. Each one that found a fault
//! failed before its fix. The Clerk ones are in `clerk_api.rs`.

use std::panic::{AssertUnwindSafe, catch_unwind};

use actix_web::http::Method;
use diesel::{
    QueryableByName, RunQueryDsl,
    connection::SimpleConnection,
    sql_query,
    sql_types::{Nullable, Text, Uuid as SqlUuid},
};
use firstout_backend::{
    application::locations,
    domain::{
        error::{Error, Result},
        locations::LocationType,
    },
    infrastructure::db::{Isolation, Tx, isolation::verify_stage, locations as location_rows},
};
use serde_json::json;
use uuid::Uuid;

use crate::support::{TestApp, clerk::Token, factories::locations::location};

#[actix_web::test]
async fn database_http_failures_keep_classification_and_hide_driver_diagnostics() {
    use firstout_backend::{
        domain::locations::LocationType, infrastructure::db::locations as location_rows,
    };
    use std::{
        io,
        sync::{Arc, Mutex},
    };

    #[derive(Clone)]
    struct Writer(Arc<Mutex<Vec<u8>>>);
    impl io::Write for Writer {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(data);
            Ok(data.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let app = TestApp::new().await;
    let owner = app.owner().await;
    app.sql(
        "CREATE FUNCTION fx5_refuse_location() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN RAISE EXCEPTION USING ERRCODE = '40001', MESSAGE = 'fx5-fixture-message ' || NEW.name,
        DETAIL = 'fx5-fixture-detail', HINT = 'fx5-fixture-hint'; END; $$",
        &[],
    );
    app.sql("CREATE TRIGGER fx5_refuse_location BEFORE INSERT ON locations FOR EACH ROW EXECUTE FUNCTION fx5_refuse_location()", &[]);

    let typed = app
        .state()
        .tx(Some(app.team_id()), |tx| {
            let now = tx.now();
            Ok(location_rows::insert(
                tx,
                "fx5-fixture-payload",
                LocationType::Warehouse,
                now,
            )?)
        })
        .unwrap_err();
    let Error::Internal(cause) = &typed else {
        panic!("expected a typed database failure");
    };
    let Some(diesel::result::Error::DatabaseError(kind, info)) =
        cause.downcast_ref::<diesel::result::Error>()
    else {
        panic!("the original driver error must remain available");
    };
    assert_eq!(
        *kind,
        diesel::result::DatabaseErrorKind::SerializationFailure
    );
    assert!(info.message().contains("fx5-fixture-payload"));
    assert_eq!(info.details(), Some("fx5-fixture-detail"));
    assert_eq!(info.hint(), Some("fx5-fixture-hint"));

    let log = Arc::new(Mutex::new(Vec::new()));
    let writer = Writer(log.clone());
    let subscriber = tracing_subscriber::fmt()
        .without_time()
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);
    let answer = owner
        .post(
            "/api/v1/locations",
            json!({"name":"fx5-fixture-payload", "type":"warehouse"}),
        )
        .await;
    assert_eq!(answer.status(), 500);
    assert_eq!(answer.text(), "Internal Server Error");
    let recorded = String::from_utf8(log.lock().unwrap().clone()).unwrap();
    assert!(
        recorded.contains("database_serialization_failure"),
        "{recorded}"
    );
    assert!(!recorded.contains("fx5-fixture-"), "{recorded}");
    assert!(!format!("{typed:?}").contains("fx5-fixture-"));
}

#[actix_web::test]
async fn a_demotion_survives_a_profile_edit_made_meanwhile() {
    let app = TestApp::new().await;
    let colleague = app.staff("second@example.com", "owner").await;
    let edit = async {
        let answer = colleague
            .patch("/api/v1/profile", json!({"display_name": "Renamed"}))
            .await;
        // As in Python, the answer shows the row after the save.
        assert_eq!(answer.expect(200)["role"], "till");
        answer
    };
    app.overtake(
        "UPDATE users SET role = 'till' WHERE email = 'second@example.com'",
        edit,
    )
    .await;
    assert_eq!(
        app.rows(
            "SELECT role, display_name FROM users WHERE email = 'second@example.com'",
            &[]
        ),
        [json!({"role": "till", "display_name": "Renamed"})]
    );
}

#[actix_web::test]
async fn a_profile_edit_survives_a_demotion_made_meanwhile() {
    let app = TestApp::new().await;
    let id = app.create_staff("second@example.com", "owner");
    let owner = app.owner().await;
    app.overtake(
        "UPDATE users SET display_name = 'Renamed' WHERE email = 'second@example.com'",
        owner.patch(&format!("/api/v1/users/{id}"), json!({"role": "till"})),
    )
    .await;
    assert_eq!(
        app.rows(
            "SELECT role, display_name FROM users WHERE id = $1::uuid",
            &[&id.to_string()]
        ),
        [json!({"role": "till", "display_name": "Renamed"})]
    );
}

/// In a business that is not their home, the role and the block are on the membership.
#[actix_web::test]
async fn a_disabled_guest_stays_disabled_after_their_own_profile_edit() {
    let app = TestApp::new().await;
    let guest = app.create_staff("guest@example.com", "till");
    let (other, shop) = (app.add_team("rival"), Uuid::new_v4());
    let (guest_id, other_id, shop_id) = (guest.to_string(), other.to_string(), shop.to_string());
    app.sql(
        "INSERT INTO locations (id, team_id, name, type, is_archived, created_at, updated_at)
         VALUES ($1::uuid, $2::uuid, 'Rival shop', 'warehouse', false, now(), now())",
        &[&shop_id, &other_id],
    );
    app.sql(
        "INSERT INTO memberships (id, user_id, team_id, role, permission_source, is_disabled, is_legacy_home, created_at, updated_at)
         VALUES (gen_random_uuid(), $1::uuid, $2::uuid, 'owner', 'legacy', false, false, now(), now())",
        &[&guest_id, &other_id],
    );
    let token = app
        .token_for("guest@example.com")
        .organisation("org_rival", "rival");
    let client = app.anonymous().with_bearer(&token.sign());
    let disabled = format!(
        "UPDATE memberships SET is_disabled = true, role = 'till' WHERE user_id = '{guest}' AND team_id = '{other}'"
    );
    app.overtake(
        &disabled,
        client.patch("/api/v1/profile", json!({"default_location_id": shop})),
    )
    .await;
    assert_eq!(
        app.rows(
            "SELECT role, is_disabled, default_location_id FROM memberships WHERE team_id = $1::uuid",
            &[&other_id]
        ),
        [json!({"role": "till", "is_disabled": true, "default_location_id": shop})]
    );
}

#[actix_web::test]
async fn an_archived_location_stays_archived_after_a_rename_made_meanwhile() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let made = location("Shed").create(&owner).await;
    let id = made["id"].as_str().unwrap();
    app.overtake(
        &format!("UPDATE locations SET is_archived = true, archived_at = now() WHERE id = '{id}'"),
        owner.patch(&format!("/api/v1/locations/{id}"), json!({"name": "Barn"})),
    )
    .await;
    assert_eq!(
        app.rows(
            "SELECT name, is_archived, archived_at IS NOT NULL AS dated FROM locations WHERE id = $1::uuid",
            &[id]
        ),
        [json!({"name": "Barn", "is_archived": true, "dated": true})]
    );
}

#[actix_web::test]
async fn renaming_a_role_writes_only_its_name() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let body = json!({"name": "Helper", "permissions": ["stock.receive"]});
    let made = owner.post("/api/v1/roles", body).await.expect(201);
    let id = made["id"].as_str().unwrap();
    app.overtake(
        &format!("UPDATE roles SET is_owner_preset = true WHERE id = '{id}'"),
        owner.patch(&format!("/api/v1/roles/{id}"), json!({"name": "Assistant"})),
    )
    .await;
    assert_eq!(
        app.rows(
            "SELECT name, is_owner_preset FROM roles WHERE id = $1::uuid",
            &[id]
        ),
        [json!({"name": "Assistant", "is_owner_preset": true})]
    );
}

/// PostgreSQL answers COMMIT of a failed transaction with a rollback, not an error.
#[actix_web::test]
async fn a_swallowed_database_error_is_never_reported_as_saved() {
    let app = TestApp::new().await;
    let answer = app.state().tx(Some(app.team_id()), |tx| {
        tx.batch_execute("UPDATE locations SET name = name || ' x'")?;
        let _ = tx.batch_execute("SELECT 1/0");
        Ok(())
    });
    assert!(matches!(answer, Err(Error::Internal(_))), "{answer:?}");
    assert!(
        app.rows("SELECT name FROM locations WHERE name LIKE '% x'", &[])
            .is_empty()
    );
    // Handled in a savepoint, the rest is saved.
    app.tx(|tx| {
        tx.batch_execute("UPDATE locations SET name = name || ' x'")?;
        let failed = tx.savepoint(|tx| Ok(tx.batch_execute("SELECT 1/0")?));
        assert!(failed.is_err());
        Ok(())
    });
    let saved = app.rows("SELECT name FROM locations WHERE name LIKE '% x'", &[]);
    assert_eq!(saved.len(), 2);
}

#[actix_web::test]
async fn checkpoint_refuses_a_swallowed_database_error() {
    let app = TestApp::new().await;
    let state = app.state_with_pool(1);
    let result = state.tx(Some(app.team_id()), |tx| {
        tx.batch_execute("UPDATE locations SET name = name || ' lost'")?;
        assert!(tx.batch_execute("SELECT 1/0").is_err());
        tx.checkpoint()
    });
    assert!(matches!(result, Err(Error::Internal(_))), "{result:?}");
    assert!(
        app.rows("SELECT name FROM locations WHERE name LIKE '% lost'", &[])
            .is_empty()
    );
    state
        .tx(None, |tx| {
            assert_eq!(tenant_setting(tx)?, None);
            assert!(locations::list(tx)?.is_empty());
            Ok(())
        })
        .unwrap();
}

#[actix_web::test]
async fn checkpoint_preserves_the_database_error_when_commit_ends_the_transaction() {
    use diesel::result::{DatabaseErrorKind, Error as DieselError};

    let app = TestApp::new().await;
    let state = app.state_with_pool(1);
    // Both transactions read both rows and update different rows. Only the second
    // commit can reveal the serialization failure to the application.
    state
        .db()
        .connection(|conn| {
            Ok(conn.batch_execute("SET default_transaction_isolation = 'serializable'")?)
        })
        .unwrap();
    let mut other = app.admin();
    let result = state.tx(Some(app.team_id()), |tx| {
        tx.batch_execute("SELECT name FROM locations").unwrap();
        other
            .batch_execute(
                "BEGIN ISOLATION LEVEL SERIALIZABLE;
                 SELECT name FROM locations;
                 UPDATE locations SET name = 'Committed' WHERE name = 'Bedfordview'",
            )
            .unwrap();
        tx.batch_execute("UPDATE locations SET name = 'Lost' WHERE name = 'Kramerville'")
            .unwrap();
        other.batch_execute("COMMIT").unwrap();
        tx.checkpoint()
    });
    let Err(Error::Internal(cause)) = result else {
        panic!("expected a database error, got {result:?}");
    };
    assert!(
        matches!(
            cause.downcast_ref::<DieselError>(),
            Some(DieselError::DatabaseError(
                DatabaseErrorKind::SerializationFailure,
                _
            ))
        ),
        "{cause:?}"
    );
    assert_eq!(
        app.rows("SELECT name FROM locations ORDER BY name", &[]),
        [json!({"name":"Committed"}), json!({"name":"Kramerville"})]
    );
    // The next borrower gets a working connection without a tenant.
    assert_eq!(state.tx(None, tenant_setting).unwrap(), None);
}

#[actix_web::test]
async fn checkpoint_keeps_only_the_committed_segment_and_restores_request_settings() {
    let app = TestApp::new().await;
    let state = app.state_with_pool(1);
    let team = app.team_id();
    let other = app.add_team("checkpoint-other");
    let foreign_location = state
        .tx(Some(other), |tx| {
            let now = tx.now();
            Ok(location_rows::insert(tx, "Other business", LocationType::Warehouse, now)?.id)
        })
        .unwrap();

    let result = state.tx_with(Isolation::RepeatableRead, Some(team), |tx| {
        tx.batch_execute("UPDATE locations SET name = name || ' saved'")?;
        tx.savepoint(|tx| {
            tx.batch_execute("UPDATE locations SET name = name || ' undone'")?;
            tx.checkpoint()?;
            Err::<(), _>(Error::conflict("undo the savepoint"))
        }).unwrap_err();
        tx.batch_execute("SET LOCAL firstout.invitation_approval_writer = '1'")?;
        tx.checkpoint()?;
        assert_eq!(tenant_setting(tx)?, Some(team.to_string()));
        assert_eq!(local_setting(tx, "transaction_isolation")?.as_deref(), Some("repeatable read"));
        assert_eq!(local_setting(tx, "firstout.kit_snapshot_writer")?.as_deref(), Some("1"));
        assert_eq!(local_setting(tx, "firstout.invitation_approval_writer")?, None);
        let visible = locations::list(tx)?;
        assert_eq!(visible.len(), 2);
        assert!(visible.iter().all(|location| location.name.ends_with(" saved")));

        tx.batch_execute("UPDATE locations SET name = name || ' lost'")?;
        // The new transaction defers this foreign key again. The checkpoint must fail
        // before any further work is allowed and leave the first segment durable.
        sql_query("INSERT INTO location_bins (id, location_id, code, is_default, is_archived, created_at, updated_at)
                   VALUES (gen_random_uuid(), $1, 'Z', false, false, now(), now())")
            .bind::<SqlUuid, _>(foreign_location)
            .execute(&mut **tx)?;
        let refused = tx.checkpoint().unwrap_err();
        assert!(refused.to_string().contains("violates foreign key constraint"), "{refused}");
        assert!(tx.batch_execute("SELECT 1").is_err());
        Err::<(), _>(refused)
    });
    assert!(matches!(result, Err(Error::Internal(_))), "{result:?}");
    state
        .tx(None, |tx| {
            assert_eq!(tenant_setting(tx)?, None);
            assert!(locations::list(tx)?.is_empty());
            Ok(())
        })
        .unwrap();
    let names = app.rows("SELECT name FROM locations ORDER BY name", &[]);
    assert_eq!(
        names,
        [
            json!({"name": "Bedfordview saved"}),
            json!({"name": "Kramerville saved"}),
            json!({"name": "Other business"})
        ]
    );
}

#[actix_web::test]
async fn no_header_but_host_chooses_the_redirect_target() {
    let app = TestApp::new().await;
    for (name, value) in [
        ("x-forwarded-host", "evil.example"),
        ("x-forwarded-proto", "https"),
        ("forwarded", "host=evil.example;proto=https"),
    ] {
        let client = app.anonymous().with_header(name, value);
        let answer = client.get("/api/v1/locations/?q=a").await;
        assert_eq!(
            (answer.status(), answer.header("location")),
            (307, Some("http://test/api/v1/locations?q=a")),
            "{name}"
        );
    }
}

// What the review found sound, kept so.

/// The business the database sees on this connection.
fn tenant_setting(tx: &mut Tx<'_>) -> Result<Option<String>> {
    local_setting(tx, "app.tenant_id")
}

fn local_setting(tx: &mut Tx<'_>, name: &str) -> Result<Option<String>> {
    #[derive(QueryableByName)]
    struct Setting {
        #[diesel(sql_type = Nullable<Text>)]
        value: Option<String>,
    }
    let setting: Setting = sql_query("SELECT current_setting($1, true) AS value")
        .bind::<Text, _>(name)
        .get_result(&mut **tx)?;
    Ok(setting.value.filter(|value| !value.is_empty()))
}

/// With a pool of one, every transaction reuses the connection the last one left.
#[actix_web::test]
async fn the_business_never_outlives_its_transaction() {
    let app = TestApp::new().await;
    let (state, team) = (app.state_with_pool(1), app.team_id());
    let clean = |after: &str| {
        let seen = state.tx(None, |tx| {
            Ok((tenant_setting(tx)?, locations::list(tx)?.len()))
        });
        assert_eq!(seen.unwrap(), (None, 0), "{after}");
    };
    let run = |work: fn(&mut Tx<'_>) -> Result<()>| state.tx(Some(team), work);
    let panics = |work: fn(&mut Tx<'_>) -> Result<()>| {
        assert!(catch_unwind(AssertUnwindSafe(|| run(work))).is_err());
    };

    let inside = state.tx(Some(team), tenant_setting).unwrap();
    assert_eq!(inside, Some(team.to_string()));
    clean("a commit");
    assert!(run(|_| Err(Error::conflict("x"))).is_err());
    clean("a refusal");
    assert!(run(|tx| Ok(tx.batch_execute("SELECT 1/0")?)).is_err());
    clean("a failed statement");
    let swallowed = run(|tx| {
        let _ = tx.batch_execute("SELECT 1/0");
        Ok(())
    });
    assert!(swallowed.is_err());
    clean("a swallowed failure");
    panics(|_| panic!("expected by this test"));
    clean("a panic");
    panics(|tx| tx.savepoint(|_| panic!("expected by this test")));
    clean("a panic in a savepoint");
    // This key is checked at the end of the transaction.
    let broken = run(|tx| {
        Ok(tx.batch_execute(
            "INSERT INTO location_bins (id, location_id, code, is_default, is_archived, created_at, updated_at)
             VALUES (gen_random_uuid(), gen_random_uuid(), 'Z', false, false, now(), now())",
        )?)
    });
    assert!(broken.is_err());
    clean("a broken deferred key");

    let after_undone_step = state.tx(None, |tx| {
        let undone = tx.savepoint(|tx| {
            tx.enter_tenant(team)?;
            Err::<(), _>(Error::conflict("x"))
        });
        assert!(undone.is_err());
        Ok((tenant_setting(tx)?, tx.team_id().is_err()))
    });
    assert_eq!(after_undone_step.unwrap(), (None, true));
    let after_kept_step = state.tx(None, |tx| {
        tx.savepoint(|tx| tx.enter_tenant(team))?;
        let second_refused = tx.enter_tenant(Uuid::new_v4()).is_err();
        Ok((second_refused, tenant_setting(tx)?))
    });
    assert_eq!(after_kept_step.unwrap(), (true, Some(team.to_string())));
}

#[actix_web::test]
async fn nothing_a_caller_sends_selects_a_business_they_are_not_in() {
    let app = TestApp::new().await;
    app.add_team("rival");
    let path = "/api/v1/locations";
    let token = app.token_for("owner@example.com");
    let home = app.clerk_org_id();
    let null = serde_json::Value::Null;
    let without_o = || token.clone().claim("o", null.clone());
    let mut cases: Vec<(&str, Token, u16)> = vec![
        ("own token", token.clone(), 200),
        (
            "rival",
            token.clone().organisation("org_rival", "rival"),
            401,
        ),
        (
            "rival ID, home slug",
            token.clone().organisation("org_rival", "firstout"),
            401,
        ),
        (
            "home ID, rival slug",
            token.clone().organisation(&home, "rival"),
            403,
        ),
        (
            "the compact claim wins",
            token
                .clone()
                .claim("org_id", "org_rival")
                .claim("org_slug", "rival"),
            200,
        ),
        (
            "rival in the old claims",
            without_o()
                .claim("org_id", "org_rival")
                .claim("org_slug", "rival"),
            401,
        ),
        ("no organisation", without_o(), 401),
        (
            "organisation as text",
            token.clone().claim("o", "org_rival"),
            401,
        ),
        ("no session", token.clone().claim("sid", null.clone()), 401),
        (
            "pending session",
            token.clone().claim("sts", "pending"),
            401,
        ),
        (
            "other party",
            token.clone().claim("azp", "https://evil.example"),
            401,
        ),
        ("no party", token.clone().claim("azp", null.clone()), 401),
        (
            "another tenant's origin",
            token
                .clone()
                .claim("azp", "https://rival.app.firstout.co.za"),
            401,
        ),
        (
            "other issuer",
            token.clone().claim("iss", "https://evil.example"),
            401,
        ),
        ("expired", token.clone().claim("exp", 1), 401),
    ];
    for claim in ["exp", "nbf", "iat", "iss", "sub"] {
        cases.push((claim, token.clone().claim(claim, null.clone()), 401));
    }
    for (what, token, status) in cases {
        let client = app.anonymous().with_bearer(&token.sign());
        assert_eq!(client.get(path).await.status(), status, "{what}");
    }
    let shared_secret = app.anonymous().with_bearer(&token.sign_with_secret());
    assert_eq!(shared_secret.get(path).await.status(), 401);

    let owner = app.owner().await;
    for (name, value, status) in [
        ("host", "rival.app.firstout.co.za", 403),
        ("host", "evil.example", 400),
        ("host", "", 400),
        ("x-firstout-frontend-host", "rival.app.firstout.co.za", 400),
        ("x-firstout-frontend-host", "", 400),
        ("x-forwarded-host", "rival.app.firstout.co.za", 400),
        ("x-team-id", "rival", 200),
        ("x-firstout-portal-access", "x", 200),
    ] {
        let request = owner.request(Method::GET, path).header(name, value);
        assert_eq!(request.send().await.status(), status, "{name}: {value}");
    }
}

#[actix_web::test]
async fn the_startup_check_refuses_every_weakening_of_isolation() {
    let app = TestApp::new().await;
    let verify = || {
        let state = app.state();
        state
            .db()
            .connection(|conn| verify_stage(conn, state.config()))
    };
    verify().unwrap();
    let rule = "team_id = (NULLIF(current_setting('app.tenant_id', true), ''))::uuid";
    let policy = "POLICY organisation_isolation ON skus";
    for (weaken, restore) in [
        (
            "ALTER TABLE accounts NO FORCE ROW LEVEL SECURITY".to_owned(),
            "ALTER TABLE accounts FORCE ROW LEVEL SECURITY".to_owned(),
        ),
        (
            "ALTER TABLE skus DISABLE ROW LEVEL SECURITY".into(),
            "ALTER TABLE skus ENABLE ROW LEVEL SECURITY".into(),
        ),
        (
            "CREATE POLICY extra ON skus USING (true)".into(),
            "DROP POLICY extra ON skus".into(),
        ),
        (
            format!("DROP {policy}"),
            format!("CREATE {policy} USING ({rule}) WITH CHECK ({rule})"),
        ),
        (
            format!("ALTER {policy} WITH CHECK (true)"),
            format!("ALTER {policy} WITH CHECK ({rule})"),
        ),
        (
            format!("ALTER {policy} USING ({rule} OR true)"),
            format!("ALTER {policy} USING ({rule})"),
        ),
        (
            format!("ALTER {policy} TO postgres"),
            format!("ALTER {policy} TO public"),
        ),
        (
            "CREATE TABLE leaky (team_id uuid)".into(),
            "DROP TABLE leaky".into(),
        ),
        (
            "ALTER TABLE teams OWNER TO fo_test_app".into(),
            "ALTER TABLE teams OWNER TO postgres".into(),
        ),
        (
            "REVOKE DELETE ON portal_access FROM fo_test_app".into(),
            "GRANT DELETE ON portal_access TO fo_test_app".into(),
        ),
    ] {
        app.sql(&weaken, &[]);
        assert!(verify().is_err(), "{weaken}");
        app.sql(&restore, &[]);
        verify().unwrap_or_else(|cause| panic!("{restore}: {cause}"));
    }
}
