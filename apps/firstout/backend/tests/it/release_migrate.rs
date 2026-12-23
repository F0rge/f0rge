//! Actual PostgreSQL release sequencing, denial and durable acknowledgement.
//!
//! Python starts from a database at Alembic 089 and runs the later revisions. Here the last
//! Python release left 153. Diesel adopts that baseline and applies the later migrations.
//! Nothing here may be skipped without reading `db/README.md`.

use std::{
    fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    process::Command,
    sync::mpsc,
    thread,
    time::Duration,
};

use diesel::{
    Connection, PgConnection, RunQueryDsl,
    connection::SimpleConnection,
    sql_query,
    sql_types::{BigInt, Nullable, Text},
};
use firstout_backend::{
    app::InProcess,
    application::release::{LOCK_WAIT, Release, Released, migrate, migrate_schema_only},
    config::Config,
    domain::{
        error::{Error, Result},
        release::{ALEMBIC_HEAD, BASELINE, Policy, Refused},
    },
    infrastructure::db::migrations,
};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{APP_ROLE, Client, Response, TestDatabase, state_on};

const COMMIT: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const RELEASE_LOCK: i64 = 488_949_456_493_427;

#[derive(diesel::QueryableByName)]
struct Found {
    #[diesel(sql_type = Nullable<Text>)]
    value: Option<String>,
}

/// The first row of `SELECT <expression>` as text.
fn ask(conn: &mut PgConnection, expression: &str) -> Option<String> {
    let query = format!("SELECT ({expression})::text AS value");
    sql_query(query).get_result::<Found>(conn).unwrap().value
}

#[track_caller]
fn assert_value(conn: &mut PgConnection, expression: &str, wanted: &str) {
    assert_eq!(
        ask(conn, expression).as_deref(),
        Some(wanted),
        "{expression}"
    );
}

fn release<'a>(database: &'a str, runtime: &'a str) -> Release<'a> {
    Release {
        migration_url: database,
        runtime_url: runtime,
        source_commit: COMMIT,
        bootstrap_test_database: false,
        lock_wait: LOCK_WAIT,
    }
}

/// A release of `COMMIT` with the owner's and the app role's addresses.
fn run(database: &TestDatabase) -> Result<Released> {
    migrate(&release(&database.admin_url(), &database.app_url()))
}

#[track_caller]
fn refused<T>(answer: Result<T>, reason: &str) {
    match answer.err() {
        Some(Error::Internal(cause)) if cause.is::<Refused>() => {
            assert!(cause.to_string().contains(reason), "{cause}");
        }
        Some(other) => panic!("not a refusal: {other}"),
        None => panic!("not refused, wanted: {reason}"),
    }
}

/// Nothing was handed over, and Alembic's record is as it was.
#[track_caller]
fn assert_untouched(database: &TestDatabase) {
    let mut conn = database.admin();
    assert_value(
        &mut conn,
        "SELECT version_num FROM alembic_version",
        ALEMBIC_HEAD,
    );
    assert_eq!(
        ask(&mut conn, "to_regclass('__diesel_schema_migrations')"),
        None
    );
    assert_value(
        &mut conn,
        "SELECT count(*) FROM release_migration_receipts",
        "0",
    );
}

/// `GET /ready` of an image built from `commit`, on the database at `url`.
async fn ready(url: &str, commit: &str) -> Response {
    let config = Config {
        source_commit: commit.into(),
        ..Config::default()
    };
    let client = Client::new(InProcess::new(state_on(config, url)).await);
    let answer = client.get("/api/v1/ready").await;
    assert_eq!(answer.header("cache-control"), Some("no-store"));
    answer
}

/// A login role of one test. Declare it before its database: what it owns goes with that.
struct Role {
    name: String,
    admin_url: String,
}

const ROLE_PASSWORD: &str = "synthetic-release-role";

impl Role {
    /// `options` is for example `LOGIN NOSUPERUSER NOBYPASSRLS`.
    fn new(options: &str) -> Self {
        let name = format!("irel_{}", Uuid::new_v4().simple());
        // Any database of the server will do, and the template one always exists.
        let server = TestDatabase::empty("");
        let admin_url = server.admin_url().replace(server.name(), "postgres");
        let role = Self { name, admin_url };
        role.admin(&format!(
            "CREATE ROLE \"{}\" {options} PASSWORD '{ROLE_PASSWORD}'",
            role.name
        ));
        role
    }

    fn admin(&self, sql: &str) {
        let mut admin = PgConnection::establish(&self.admin_url).unwrap();
        admin.batch_execute(sql).unwrap();
    }

    fn url(&self, database: &TestDatabase) -> String {
        database.app_url().replace(
            &format!("{APP_ROLE}:fo-test-app@"),
            &format!("{}:{ROLE_PASSWORD}@", self.name),
        )
    }
}

impl Drop for Role {
    fn drop(&mut self) {
        if let Ok(mut admin) = PgConnection::establish(&self.admin_url) {
            let _ = admin.batch_execute(&format!("DROP ROLE IF EXISTS \"{}\"", self.name));
        }
    }
}

const RUNTIME: &str = "LOGIN NOSUPERUSER NOBYPASSRLS";

// The policy file.

fn policy_text() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("db/release_policy.json");
    fs::read_to_string(path).unwrap()
}

/// Every migration of the source tree as (version, SQL), in order.
fn sources() -> Vec<(String, String)> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("db/migrations");
    let mut sources: Vec<(String, String)> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap().to_owned();
            let version = name.split('_').next().unwrap().replace('-', "");
            (version, fs::read_to_string(path.join("up.sql")).unwrap())
        })
        .collect();
    sources.sort();
    sources
}

/// Which plans are refused is tested beside `domain::release::plan`, with more migrations
/// than this image has.
#[test]
fn test_policy_has_one_head_and_no_unreviewed_automatic_history() {
    let policy = migrations::policy().unwrap();
    let versions: Vec<String> = sources().into_iter().map(|(version, _)| version).collect();
    assert_eq!(migrations::versions().unwrap(), versions);
    assert_eq!(versions.last(), Some(&policy.target_revision));
    assert_eq!(policy.sha256.len(), 64);
    for (version, sql) in sources() {
        policy.check_source(&version, &sql).unwrap();
    }
    // The baseline would recreate every table: only an empty test database runs it.
    let entries: Value = serde_json::from_str(&policy_text()).unwrap();
    assert_eq!(entries["revisions"][BASELINE]["automatic"], false);

    let image = |extra: &str| [versions.clone(), vec![extra.to_owned()]].concat();
    refused(
        Policy::read(&policy_text(), &image("29990101000000")),
        "Unreviewed",
    );
    let other_head = policy_text().replacen(&policy.target_revision, "00000000000001", 1);
    refused(
        Policy::read(&other_head, &versions),
        "single image schema head",
    );
}

#[test]
fn test_changed_migration_checksum_is_rejected() {
    let (version, sql) = sources().remove(0);
    let mut entries: Value = serde_json::from_str(&policy_text()).unwrap();
    entries["revisions"][&version]["sha256"] = json!("0".repeat(64));
    let tampered = Policy::read(&entries.to_string(), &migrations::versions().unwrap()).unwrap();
    refused(tampered.check_source(&version, &sql), "modified migration");
    let edited = format!("{sql}\n-- edited");
    let policy = migrations::policy().unwrap();
    refused(policy.check_source(&version, &edited), "modified migration");
}

/// `release` takes over only a database at `ALEMBIC_HEAD`, so the baseline must stand for it.
#[test]
fn the_baseline_stands_for_the_last_alembic_revision() {
    let (_, baseline) = sources().remove(0);
    let title = baseline.lines().next().unwrap();
    assert!(
        title.ends_with(&format!(" Alembic head {ALEMBIC_HEAD}.")),
        "up.sql was made for another revision than ALEMBIC_HEAD: {title}"
    );
}

// Releases.

#[test]
fn test_empty_production_database_is_not_bootstrapped() {
    let database = TestDatabase::empty("");
    refused(run(&database), "Uninitialized");
    let mut conn = database.admin();
    for table in ["alembic_version", "__diesel_schema_migrations", "teams"] {
        assert_eq!(ask(&mut conn, &format!("to_regclass('{table}')")), None);
    }
}

#[actix_web::test]
async fn test_release_upgrade_preserves_old_reads_and_receipt_is_repeat_safe() {
    let database = TestDatabase::at_alembic_head();
    let policy = migrations::policy().unwrap();
    let mut conn = database.admin();
    let customer = Uuid::new_v4();
    conn.batch_execute(&format!(
        "INSERT INTO customers (id, team_id, name, created_at, updated_at)
         SELECT '{customer}', id, 'Preserved customer', now(), now() FROM teams;
         INSERT INTO release_migration_receipts (source_commit, schema_revision, policy_sha256)
         VALUES ('{}', '{ALEMBIC_HEAD}', '{}')",
        "c".repeat(40),
        "d".repeat(64),
    ))
    .unwrap();
    let first = run(&database).unwrap();
    assert_eq!(first.adopted_revision, Some(ALEMBIC_HEAD));
    assert_eq!(
        first.applied_revisions,
        migrations::versions().unwrap()[1..]
    );
    assert_eq!(first.schema_revision, policy.target_revision);
    assert_eq!(first.policy_sha256, policy.sha256);
    assert!(!first.replayed && first.migration_receipt);
    let second = run(&database).unwrap();
    assert!(second.replayed);
    assert_eq!(second.adopted_revision, None);
    assert_eq!(second.applied_revisions, [""; 0]);

    let of_customer = |column| format!("SELECT {column} FROM customers WHERE id = '{customer}'");
    assert_value(&mut conn, &of_customer("name"), "Preserved customer");
    assert_value(&mut conn, &of_customer("is_archived"), "false");
    let receipt = format!(
        "SELECT from_revision FROM release_migration_receipts WHERE source_commit = '{COMMIT}'"
    );
    assert_value(&mut conn, &receipt, ALEMBIC_HEAD);
    // What the last Python image needs to serve again after a failed release.
    assert_value(
        &mut conn,
        "SELECT count(*) FROM release_migration_receipts",
        "2",
    );
    assert_value(
        &mut conn,
        "SELECT version_num FROM alembic_version",
        ALEMBIC_HEAD,
    );

    let payload = ready(&database.app_url(), COMMIT).await.expect(200);
    assert_eq!(
        payload,
        json!({
            "status": "ok",
            "source_commit": COMMIT,
            "schema_revision": policy.target_revision,
            "image_schema_revision": policy.target_revision,
            "receipt_schema_revision": policy.target_revision,
            "policy_sha256": policy.sha256,
            "migration_receipt": true,
        })
    );
    // Old retained image readiness may observe a newer, additive schema.
    let future = "29990101000000";
    conn.batch_execute(&format!(
        "INSERT INTO __diesel_schema_migrations (version) VALUES ('{future}')"
    ))
    .unwrap();
    let payload = ready(&database.app_url(), COMMIT).await.expect(200);
    assert_eq!(payload["schema_revision"], future);
    ready(&database.app_url(), &"b".repeat(40))
        .await
        .expect(503);
    // But that image must not release again.
    refused(run(&database), "not an ancestor");
}

/// The image check's mode makes no grants, so a handoff by it would leave Diesel's version
/// table writable by the app role, as the operator's default privileges made it.
#[test]
fn the_schema_alone_never_takes_over_from_alembic() {
    let database = TestDatabase::at_alembic_head();
    database
        .admin()
        .batch_execute(&format!(
            "ALTER DEFAULT PRIVILEGES IN SCHEMA public
             GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO {APP_ROLE}"
        ))
        .unwrap();
    refused(
        migrate_schema_only(&database.admin_url()),
        "Only a full release does the handoff",
    );
    assert_untouched(&database);
    // The release it asks for is still possible, and protects the table.
    assert_eq!(run(&database).unwrap().adopted_revision, Some(ALEMBIC_HEAD));
    let forged = PgConnection::establish(&database.app_url())
        .unwrap()
        .batch_execute("INSERT INTO __diesel_schema_migrations (version) VALUES ('forged')");
    assert!(
        forged
            .unwrap_err()
            .to_string()
            .contains("permission denied")
    );
}

/// One row per refusal of the handoff table, on a real database.
#[test]
fn only_a_database_at_exactly_the_last_alembic_revision_is_handed_over() {
    for (change, reason) in [
        (
            "UPDATE alembic_version SET version_num = '152_repeating_invoice_end'",
            "behind the last Alembic revision",
        ),
        (
            "UPDATE alembic_version SET version_num = '154_unknown'",
            "not an ancestor",
        ),
        (
            "INSERT INTO alembic_version VALUES ('152_repeating_invoice_end')",
            "Multiple database schema heads",
        ),
        (
            "DELETE FROM alembic_version",
            "no recorded Alembic revision",
        ),
        ("DROP TABLE alembic_version", "no recorded schema version"),
    ] {
        let database = TestDatabase::at_alembic_head();
        let mut conn = database.admin();
        conn.batch_execute(change).unwrap();
        refused(run(&database), reason);
        refused(migrate_schema_only(&database.admin_url()), reason);
        assert_eq!(
            ask(&mut conn, "to_regclass('__diesel_schema_migrations')"),
            None
        );
        assert_value(
            &mut conn,
            "SELECT count(*) FROM release_migration_receipts",
            "0",
        );
    }
    // Alembic must not move the schema after the handoff.
    let database = TestDatabase::at_alembic_head();
    run(&database).unwrap();
    let mut conn = database.admin();
    conn.batch_execute("UPDATE alembic_version SET version_num = '154_unknown'")
        .unwrap();
    refused(run(&database), "after the handoff");
    // It may be retired.
    conn.batch_execute("DROP TABLE alembic_version").unwrap();
    assert!(run(&database).unwrap().replayed);
}

#[test]
fn a_commit_keeps_the_receipt_it_has() {
    let database = TestDatabase::at_alembic_head();
    let mut conn = database.admin();
    conn.batch_execute(&format!(
        "INSERT INTO release_migration_receipts (source_commit, schema_revision, policy_sha256)
         VALUES ('{COMMIT}', '{ALEMBIC_HEAD}', 'other')"
    ))
    .unwrap();
    refused(run(&database), "different migration receipt");
    assert_eq!(
        ask(&mut conn, "to_regclass('__diesel_schema_migrations')"),
        None
    );
}

const GRANTED: [&str; 20] = [
    "record_workspace_batches",
    "mcp_tokens",
    "mcp_token_activity",
    "held_sales",
    "held_sale_operations",
    "till_baskets",
    "stock_reservations",
    "stock_reservation_changes",
    "sales_staff",
    "bill_attachments",
    "sku_categories",
    "materials",
    "sku_materials",
    "mcp_operations",
    "mcp_action_activity",
    "books_period_events",
    "payment_allocations",
    "home_layouts",
    "storefront_stock_request_reports",
    "storefront_catalogue_events",
];

#[test]
fn upgraded_tenant_catalogue_changes_commit_together_and_ignore_stale_delivery() {
    let database = TestDatabase::at_alembic_head();
    let mut owner = database.admin();
    migrations::adopt_baseline(&mut owner).unwrap();
    migrations::activate_isolation(&mut owner).unwrap();
    run(&database).unwrap();
    let mut runtime = PgConnection::establish(&database.app_url()).unwrap();
    let home = ask(&mut owner, "SELECT id FROM teams WHERE slug = 'firstout'").unwrap();
    let query = "SELECT event_id FROM storefront_catalogue_events";
    let change = "UPDATE sku_categories SET name = name || ' updated'";
    runtime
        .batch_execute(&format!("SET app.tenant_id = '{home}'"))
        .unwrap();
    runtime
        .batch_execute(&format!("BEGIN; {change}; SET CONSTRAINTS ALL IMMEDIATE"))
        .unwrap();
    assert_value(
        &mut runtime,
        "SELECT count(*) FROM storefront_catalogue_events",
        "1",
    );
    let provisional = ask(&mut runtime, query).unwrap();
    runtime.batch_execute(change).unwrap();
    assert_value(&mut runtime, query, &provisional);
    runtime.batch_execute("ROLLBACK").unwrap();
    assert_eq!(ask(&mut runtime, query), None);
    runtime.batch_execute(change).unwrap();
    let first = ask(&mut runtime, query).unwrap();
    runtime.batch_execute(change).unwrap();
    let second = ask(&mut runtime, query).unwrap();
    assert_ne!(first, second);
    runtime
        .batch_execute(&format!(
            "DELETE FROM storefront_catalogue_events WHERE team_id = '{home}' AND event_id = '{first}'"
        ))
        .unwrap();
    assert_value(&mut runtime, query, &second);
    runtime
        .batch_execute(&format!("SET app.tenant_id = '{}'", Uuid::new_v4()))
        .unwrap();
    assert_eq!(ask(&mut runtime, query), None);
    runtime
        .batch_execute("DELETE FROM storefront_catalogue_events")
        .unwrap();
    runtime
        .batch_execute(&format!("SET app.tenant_id = '{home}'"))
        .unwrap();
    assert_value(&mut runtime, query, &second);
    runtime.batch_execute("RESET app.tenant_id").unwrap();
    assert_eq!(ask(&mut runtime, query), None);
    assert_value(
        &mut owner,
        "SELECT relrowsecurity AND relforcerowsecurity FROM pg_class WHERE oid = 'storefront_catalogue_events'::regclass",
        "true",
    );
}

#[actix_web::test]
async fn test_distinct_runtime_role_can_read_but_cannot_mutate_receipts() {
    let role = Role::new(RUNTIME);
    let name = &role.name;
    let database = TestDatabase::at_alembic_head();
    let (url, runtime_url) = (database.admin_url(), role.url(&database));
    let mut admin = database.admin();
    // Production grants defaults for future business tables. A new metadata table inherits
    // these unless the runner removes them.
    admin
        .batch_execute(&format!(
            "ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO \"{name}\";
             GRANT INSERT, UPDATE, DELETE ON TABLE alembic_version TO \"{name}\";
             GRANT UPDATE (version_num) ON TABLE alembic_version TO \"{name}\";"
        ))
        .unwrap();
    let released = migrate(&release(&url, &runtime_url)).unwrap();
    assert!(released.migration_receipt);
    // The release runner must grant access even when the managed host's default
    // business-table ACLs are missing for these particular tables.
    admin
        .batch_execute(&format!(
            "REVOKE ALL ON TABLE {} FROM \"{name}\"",
            GRANTED.join(", ")
        ))
        .unwrap();
    assert!(migrate(&release(&url, &runtime_url)).unwrap().replayed);
    let payload = ready(&runtime_url, COMMIT).await.expect(200);
    assert_eq!(payload["migration_receipt"], true);

    let mut runtime = PgConnection::establish(&runtime_url).unwrap();
    // A release never switches row-level security on by itself.
    assert_value(
        &mut runtime,
        "SELECT count(*) FROM pg_class WHERE relnamespace = 'public'::regnamespace
         AND (relrowsecurity OR relforcerowsecurity)",
        "0",
    );
    assert_value(
        &mut runtime,
        "SELECT count(*) FROM release_migration_receipts",
        "1",
    );
    let metadata = [
        "release_migration_receipts",
        "alembic_version",
        "__diesel_schema_migrations",
    ];
    for table in metadata {
        for (privilege, wanted) in [
            ("SELECT", "true"),
            ("INSERT", "false"),
            ("UPDATE", "false"),
            ("DELETE", "false"),
            ("TRUNCATE", "false"),
        ] {
            let held = format!("has_table_privilege(current_user, '{table}', '{privilege}')");
            assert_value(&mut runtime, &held, wanted);
        }
    }
    for table in GRANTED {
        for privilege in ["SELECT", "INSERT", "UPDATE", "DELETE"] {
            let held = format!("has_table_privilege(current_user, '{table}', '{privilege}')");
            assert_value(&mut runtime, &held, "true");
        }
    }
    for statement in [
        "DELETE FROM release_migration_receipts",
        "UPDATE alembic_version SET version_num = version_num",
        "UPDATE __diesel_schema_migrations SET version = version",
        "INSERT INTO __diesel_schema_migrations (version) VALUES ('forged')",
    ] {
        let denied = runtime.batch_execute(statement).unwrap_err().to_string();
        assert!(denied.contains("permission denied"), "{denied}");
    }
    // The defaults themselves are the operator's, and stay.
    admin
        .batch_execute("CREATE TABLE metadata_acl_business_fixture (id integer)")
        .unwrap();
    let held = format!("has_table_privilege('{name}', 'metadata_acl_business_fixture', 'INSERT')");
    assert_value(&mut admin, &held, "true");
}

/// Security review finding 4: the role of the server could rewrite Alembic's history.
#[test]
fn runtime_role_cannot_write_alembic_history() {
    let database = TestDatabase::at_alembic_head();
    let forge = |statement: &str| {
        let mut runtime = PgConnection::establish(&database.app_url()).unwrap();
        runtime.batch_execute(statement)
    };
    let attempts = [
        "INSERT INTO alembic_version VALUES ('001_stub')",
        "UPDATE alembic_version SET version_num = '001_stub'",
        "DELETE FROM alembic_version",
        "TRUNCATE alembic_version",
    ];
    // After the operator's grants, after a release, and after more was granted since.
    let widen = format!("GRANT ALL ON ALL TABLES IN SCHEMA public TO {APP_ROLE}");
    let steps: [&dyn Fn(); 3] = [
        &|| migrations::grant_runtime(&mut database.admin(), APP_ROLE).unwrap(),
        &|| assert!(run(&database).is_ok()),
        &|| {
            database.admin().batch_execute(&widen).unwrap();
            forge("UPDATE alembic_version SET version_num = version_num").unwrap();
            assert!(run(&database).unwrap().replayed);
        },
    ];
    for step in steps {
        step();
        for attempt in attempts {
            let denied = forge(attempt).unwrap_err().to_string();
            assert!(denied.contains("permission denied"), "{attempt}: {denied}");
        }
    }
    assert_value(
        &mut database.admin(),
        "SELECT string_agg(version_num, ',') FROM alembic_version",
        ALEMBIC_HEAD,
    );
}

#[test]
fn test_metadata_write_inheritance_refuses_without_altering_shared_grants() {
    const UPDATE: &str = "GRANT UPDATE ON TABLE alembic_version TO";
    let is_held =
        |role: &str| format!("has_table_privilege('{role}', 'alembic_version', 'UPDATE')");
    let owner =
        "SELECT pg_get_userbyid(relowner) FROM pg_class WHERE oid = 'alembic_version'::regclass";
    for inherited_via in [
        "public",
        "group",
        "set-role",
        "column",
        "owner",
        "group-owner",
    ] {
        let inherit = if inherited_via == "set-role" {
            "NOINHERIT"
        } else {
            "INHERIT"
        };
        let (role, group) = (
            Role::new(&format!("{RUNTIME} {inherit}")),
            Role::new("NOLOGIN"),
        );
        let database = TestDatabase::at_alembic_head();
        let mut admin = database.admin();
        let own = |name: &str| {
            format!(
                "ALTER TABLE alembic_version OWNER TO \"{name}\";
                 REVOKE ALL PRIVILEGES ON TABLE alembic_version FROM \"{name}\""
            )
        };
        let (name, team) = (&role.name, &group.name);
        let change = match inherited_via {
            "public" => format!("{UPDATE} PUBLIC"),
            "group" | "set-role" => format!("{UPDATE} \"{team}\""),
            "column" => {
                format!("GRANT UPDATE (version_num) ON TABLE alembic_version TO \"{team}\"")
            }
            "owner" => own(name),
            _ => own(team),
        };
        admin.batch_execute(&change).unwrap();
        if !["public", "owner"].contains(&inherited_via) {
            admin
                .batch_execute(&format!("GRANT \"{team}\" TO \"{name}\""))
                .unwrap();
        }
        refused(
            migrate(&release(&database.admin_url(), &role.url(&database))),
            "write access to release metadata",
        );
        assert_untouched(&database);
        // What others were granted is still there, for an operator to review.
        match inherited_via {
            "group" | "set-role" => assert_value(&mut admin, &is_held(team), "true"),
            "column" => assert_value(
                &mut admin,
                &format!("has_column_privilege('{team}', 'alembic_version', 'version_num', 'UPDATE')"),
                "true",
            ),
            "owner" => assert_value(&mut admin, owner, name),
            "group-owner" => assert_value(&mut admin, owner, team),
            _ => assert_value(
                &mut admin,
                "EXISTS (SELECT 1 FROM pg_class c, LATERAL aclexplode(c.relacl) a
                 WHERE c.oid = 'alembic_version'::regclass AND a.grantee = 0 AND a.privilege_type = 'UPDATE')",
                "true",
            ),
        }
    }
}

#[test]
fn test_production_runner_rejects_owner_runtime_even_on_named_test_database() {
    let database = TestDatabase::at_alembic_head();
    let url = database.admin_url();
    refused(migrate(&release(&url, &url)), "owner write access");
    assert_untouched(&database);
}

#[test]
fn test_separate_session_lock_timeout_does_not_mutate() {
    let database = TestDatabase::at_alembic_head();
    let mut holding = database.admin();
    let lock = |conn: &mut PgConnection, function: &str| {
        sql_query(format!("SELECT {function}($1)"))
            .bind::<BigInt, _>(RELEASE_LOCK)
            .execute(conn)
            .unwrap();
    };
    lock(&mut holding, "pg_advisory_lock");
    let (url, runtime_url) = (database.admin_url(), database.app_url());
    let impatient = Release {
        lock_wait: Duration::from_millis(50),
        ..release(&url, &runtime_url)
    };
    refused(migrate(&impatient), "lock wait expired");
    assert_untouched(&database);
    lock(&mut holding, "pg_advisory_unlock");
    assert_eq!(migrate(&impatient).unwrap().status, "ok");
    // Given back, also after a refusal.
    let url = database.admin_url();
    refused(migrate(&release(&url, &url)), "owner write access");
    let free = format!("pg_try_advisory_lock({RELEASE_LOCK})");
    assert_value(&mut holding, &free, "true");
}

#[test]
fn test_migration_receipt_error_rolls_back_all_pending_schema() {
    let database = TestDatabase::at_alembic_head();
    let mut conn = database.admin();
    // The handover is written before the receipt, and the receipt fails: neither may stay.
    conn.batch_execute(
        "ALTER TABLE release_migration_receipts ADD CONSTRAINT fixture_only CHECK (from_revision IS NULL)",
    )
    .unwrap();
    let failed = run(&database).unwrap_err();
    assert!(failed.to_string().contains("fixture_only"), "{failed}");
    assert_untouched(&database);
    conn.batch_execute("ALTER TABLE release_migration_receipts DROP CONSTRAINT fixture_only")
        .unwrap();
    assert_eq!(run(&database).unwrap().status, "ok");
}

fn bootstrap(database: &TestDatabase) -> Result<Released> {
    migrate(&Release {
        bootstrap_test_database: true,
        ..release(&database.admin_url(), &database.app_url())
    })
}

#[test]
fn test_bootstrap_is_scoped_to_empty_named_test_database() {
    refused(
        bootstrap(&TestDatabase::empty("")),
        "empty firstout_cd_test_",
    );
}

#[actix_web::test]
async fn test_explicit_empty_ci_database_bootstrap_reaches_ready_schema() {
    let database = TestDatabase::empty("firstout_cd_test_");
    let released = bootstrap(&database).unwrap();
    assert_eq!(
        released.schema_revision,
        migrations::policy().unwrap().target_revision
    );
    assert_eq!(released.applied_revisions, migrations::versions().unwrap());
    refused(bootstrap(&database), "empty firstout_cd_test_");
    assert!(run(&database).unwrap().replayed);
    ready(&database.app_url(), COMMIT).await.expect(200);
}

/// The image check and a developer have one role, which owns everything.
#[actix_web::test]
async fn the_schema_alone_needs_no_second_role_and_gives_no_receipt() {
    let database = TestDatabase::empty("");
    let url = database.admin_url();
    let versions = migrations::versions().unwrap();
    assert_eq!(migrate_schema_only(&url).unwrap(), versions);
    assert_eq!(migrate_schema_only(&url).unwrap(), [""; 0]);
    ready(&url, COMMIT).await.expect(503);
}

#[test]
fn test_wrong_source_commit_and_database_target_are_denied() {
    let database = TestDatabase::empty("");
    let (url, runtime_url) = (database.admin_url(), database.app_url());
    let branch = Release {
        source_commit: "main",
        ..release(&url, &runtime_url)
    };
    refused(migrate(&branch), "full source SHA");
    let other = runtime_url.replace(database.name(), "unrelated");
    refused(migrate(&release(&url, &other)), "names differ");
}

/// The host waits for the pre-deploy command, so a silent server must end it.
#[test]
fn an_owner_address_that_never_answers_ends_the_release() {
    // Accepts the connection and never says a word.
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("postgres://owner:x@{}/d", silent.local_addr().unwrap());
    let (ended, wait) = mpsc::channel();
    thread::spawn(move || ended.send(migrate(&release(&url, &url)).unwrap_err().to_string()));
    let failed = wait.recv_timeout(Duration::from_secs(20));
    assert_eq!(failed.unwrap(), "Cannot connect to the database");
}

/// Another PostgreSQL server as far as the client can tell: every login to `named` ends up in
/// `actual`. Returns its address.
fn server_with_another_database(real: &str, named: &str, actual: &str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let (real, named, actual) = (real.to_owned(), named.to_owned(), actual.to_owned());
    thread::spawn(move || {
        for client in listener.incoming() {
            let mut client = client.unwrap();
            let mut server = TcpStream::connect(&real).unwrap();
            // The first message holds the database name; a length precedes it.
            let startup = loop {
                let mut length = [0; 4];
                client.read_exact(&mut length).unwrap();
                let mut body = vec![0; u32::from_be_bytes(length) as usize - 4];
                client.read_exact(&mut body).unwrap();
                if body.len() > 4 {
                    break body;
                }
                // Asks for encryption: no.
                client.write_all(b"N").unwrap();
            };
            let startup = replace(&startup, named.as_bytes(), actual.as_bytes());
            let length = u32::try_from(startup.len() + 4).unwrap().to_be_bytes();
            server.write_all(&length).unwrap();
            server.write_all(&startup).unwrap();
            let (mut from_client, mut to_server) =
                (client.try_clone().unwrap(), server.try_clone().unwrap());
            thread::spawn(move || {
                let _ = std::io::copy(&mut from_client, &mut to_server);
                let _ = to_server.shutdown(std::net::Shutdown::Both);
            });
            thread::spawn(move || {
                let _ = std::io::copy(&mut server, &mut client);
                let _ = client.shutdown(std::net::Shutdown::Both);
            });
        }
    });
    address
}

fn replace(text: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    let at = text
        .windows(from.len())
        .position(|part| part == from)
        .unwrap();
    [&text[..at], to, &text[at + from.len()..]].concat()
}

#[test]
fn test_equal_names_on_separate_postgres_servers_are_denied_before_ddl() {
    let (database, elsewhere) = (TestDatabase::at_alembic_head(), TestDatabase::empty(""));
    let url = database.app_url();
    let real = url.split('@').nth(1).unwrap().split('/').next().unwrap();
    let address = server_with_another_database(real, database.name(), elsewhere.name());
    let other_url = url.replace(real, &address);
    let mut reached = PgConnection::establish(&other_url).unwrap();
    assert_value(&mut reached, "current_database()", elsewhere.name());
    refused(
        migrate(&release(&database.admin_url(), &other_url)),
        "different databases",
    );
    // The deployed application honours DIRECT_DATABASE_URL. The command must prove the
    // migration target against that same effective address, even if DATABASE_URL itself
    // points to the migration database.
    let answer = command(
        &[],
        &[
            ("SOURCE_COMMIT", COMMIT),
            ("MIGRATION_DATABASE_URL", &database.admin_url()),
            ("DATABASE_URL", &database.admin_url()),
            ("DIRECT_DATABASE_URL", &other_url),
        ],
    );
    assert_eq!(
        answer,
        (
            1,
            json!({
                "status": "refused",
                "reason": "Migration and runtime credentials reach different databases",
            })
        )
    );
    assert_untouched(&database);
    let mut other = elsewhere.admin();
    for table in ["alembic_version", "release_migration_receipts"] {
        assert_eq!(ask(&mut other, &format!("to_regclass('{table}')")), None);
    }
}

/// Runs the real program with only these settings. Returns its exit code and its output.
fn command(arguments: &[&str], settings: &[(&str, &str)]) -> (i32, Value) {
    let output = Command::new(env!("CARGO_BIN_EXE_release"))
        .args(arguments)
        // No `.env` there.
        .current_dir(std::env::temp_dir())
        .env_clear()
        .envs(settings.iter().copied())
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    assert_eq!(text.lines().count(), 1, "{text}");
    (
        output.status.code().unwrap(),
        serde_json::from_str(&text).unwrap(),
    )
}

#[test]
fn the_release_program_prints_one_line_without_secrets() {
    let policy = migrations::policy().unwrap();
    let described =
        json!({"policy_sha256": policy.sha256, "schema_revision": policy.target_revision});
    assert_eq!(command(&["--describe"], &[]), (0, described));

    let database = TestDatabase::at_alembic_head();
    // SQLAlchemy's form of the address, which the host has today.
    let spelled = |url: String| url.replacen("postgres://", "postgresql+asyncpg://", 1);
    let (owner, runtime) = (spelled(database.admin_url()), spelled(database.app_url()));
    let settings = [
        ("SOURCE_COMMIT", COMMIT),
        ("MIGRATION_DATABASE_URL", owner.as_str()),
        ("DATABASE_URL", runtime.as_str()),
    ];
    let (code, answer) = command(&[], &settings);
    assert_eq!(code, 0);
    assert_eq!(
        answer,
        json!({
            "adopted_revision": ALEMBIC_HEAD,
            "applied_revisions": &migrations::versions().unwrap()[1..],
            "migration_receipt": true,
            "policy_sha256": policy.sha256,
            "replayed": false,
            "schema_revision": policy.target_revision,
            "source_commit": COMMIT,
            "status": "ok",
        })
    );

    // Without its own address the migration runs as the server's role, which owns nothing.
    let failed = json!({
        "status": "failed",
        "reason": "Migration failed; inspect privileged database diagnostics privately",
    });
    let wrong = owner.replace("postgres:postgres@", "postgres:s3cr3t%zz@");
    let settings = [
        ("SOURCE_COMMIT", COMMIT),
        ("MIGRATION_DATABASE_URL", wrong.as_str()),
        ("DATABASE_URL", runtime.as_str()),
    ];
    assert_eq!(command(&[], &settings), (1, failed));
}

#[test]
fn test_hostname_aliases_for_same_database_are_accepted() {
    let database = TestDatabase::at_alembic_head();
    let url = database.app_url();
    let alias = if url.contains("@127.0.0.1") {
        url.replace("@127.0.0.1", "@localhost")
    } else {
        url.replace("@localhost", "@127.0.0.1")
    };
    assert_ne!(alias, url, "this check needs a loopback server");
    let released = migrate(&release(&database.admin_url(), &alias)).unwrap();
    assert!(released.migration_receipt);
}

#[actix_web::test]
async fn test_readiness_failure_is_non_sensitive() {
    let database = TestDatabase::empty("");
    for commit in ["", COMMIT] {
        let answer = ready(&database.app_url(), commit).await;
        assert_eq!(answer.expect(503), json!({"status": "unavailable"}));
    }
}

#[actix_web::test]
async fn test_readiness_invalid_database_credentials_return_sanitized_503() {
    let database = TestDatabase::empty("");
    let broken = database.app_url().replace(
        &format!("{APP_ROLE}:fo-test-app@"),
        "missing_runtime_role:synthetic-invalid-secret@",
    );
    let answer = ready(&broken, COMMIT).await;
    assert_eq!(answer.expect(503), json!({"status": "unavailable"}));
    assert!(!answer.text().contains("secret"));
}
