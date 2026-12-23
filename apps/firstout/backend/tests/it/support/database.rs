//! One PostgreSQL database per test, cloned from a template made once per run.

use std::{
    process::Command,
    sync::{
        OnceLock,
        atomic::{AtomicU32, Ordering},
    },
    thread,
    time::Duration,
};

use diesel::{
    Connection, PgConnection, RunQueryDsl, connection::SimpleConnection, sql_query, sql_types::Text,
};
use firstout_backend::{domain::release::ALEMBIC_HEAD, infrastructure::db::migrations};

/// The role the app under test connects as: it owns nothing and cannot bypass RLS.
pub const APP_ROLE: &str = "fo_test_app";
const APP_PASSWORD: &str = "fo-test-app";

/// The server named by `FIRSTOUT_TEST_DATABASE_URL`, or a local container.
fn server() -> &'static str {
    static SERVER: OnceLock<String> = OnceLock::new();
    SERVER.get_or_init(|| {
        std::env::var("FIRSTOUT_TEST_DATABASE_URL").unwrap_or_else(|_| start_container())
    })
}

/// PostgreSQL 18 in a container that is kept between runs.
fn start_container() -> String {
    const NAME: &str = "firstout-rs-test-pg";
    const PORT: &str = "55433";
    let docker = |arguments: &[&str]| {
        Command::new("docker")
            .args(arguments)
            .output()
            .expect("docker is required")
    };
    if !docker(&["start", NAME]).status.success() {
        let port = format!("127.0.0.1:{PORT}:5432");
        let run = docker(&[
            "run",
            "-d",
            "--name",
            NAME,
            "-p",
            &port,
            "-e",
            "POSTGRES_PASSWORD=postgres",
            "postgres:18",
            "-c",
            "max_connections=500",
            "-c",
            "fsync=off",
        ]);
        assert!(
            run.status.success(),
            "{}",
            String::from_utf8_lossy(&run.stderr)
        );
    }
    let url = format!("postgres://postgres:postgres@127.0.0.1:{PORT}/postgres");
    for _ in 0..60 {
        if PgConnection::establish(&url).is_ok() {
            return url;
        }
        thread::sleep(Duration::from_millis(500));
    }
    panic!("PostgreSQL did not start");
}

fn url_for(database: &str) -> String {
    let (base, _) = server().rsplit_once('/').unwrap();
    format!("{base}/{database}")
}

fn app_url_for(database: &str) -> String {
    let address = server()
        .rsplit_once('@')
        .unwrap()
        .1
        .rsplit_once('/')
        .unwrap()
        .0;
    format!("postgres://{APP_ROLE}:{APP_PASSWORD}@{address}/{database}")
}

fn connect(url: &str) -> PgConnection {
    PgConnection::establish(url).unwrap_or_else(|cause| panic!("cannot connect: {cause}"))
}

/// Databases of this run start with this, so other lanes and runs never collide.
fn prefix() -> String {
    format!("{}{}_", lane_prefix(), std::process::id())
}

fn lane_prefix() -> String {
    let lane = std::env::var("FIRSTOUT_TEST_LANE").unwrap_or_else(|_| "local".into());
    let lane: String = lane.chars().filter(char::is_ascii_alphanumeric).collect();
    format!("fo_{}_", lane.to_lowercase())
}

#[derive(diesel::QueryableByName)]
struct Name {
    #[diesel(sql_type = Text)]
    datname: String,
}

/// Removes what a killed run of the same lane left behind.
fn drop_leftovers(admin: &mut PgConnection) {
    let names: Vec<Name> =
        sql_query("SELECT datname::text FROM pg_database WHERE starts_with(datname, $1)")
            .bind::<Text, _>(lane_prefix())
            .load(admin)
            .unwrap();
    for Name { datname } in names {
        let owner = datname
            .trim_start_matches(&lane_prefix())
            .split('_')
            .next()
            .unwrap_or_default()
            .to_owned();
        let alive = Command::new("kill")
            .args(["-0", &owner])
            .output()
            .is_ok_and(|kill| kill.status.success());
        if !alive {
            let _ = admin.batch_execute(&format!(
                "DROP DATABASE IF EXISTS \"{datname}\" WITH (FORCE)"
            ));
        }
    }
}

/// Once per run: the role, and no databases of earlier runs.
fn ensure_app_role() {
    static READY: OnceLock<()> = OnceLock::new();
    READY.get_or_init(|| {
        let mut admin = connect(server());
        drop_leftovers(&mut admin);
        // Lanes share the server, and a role belongs to the whole server.
        admin
            .batch_execute(&format!(
                "SELECT pg_advisory_lock(7203194);
                 DO $$ BEGIN
                     IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = '{APP_ROLE}') THEN
                         CREATE ROLE {APP_ROLE} LOGIN NOSUPERUSER NOBYPASSRLS PASSWORD '{APP_PASSWORD}';
                     END IF;
                 END $$;
                 SELECT pg_advisory_unlock(7203194);"
            ))
            .unwrap();
    });
}

/// Migrated, isolated, granted to the app role, and then filled by `seed`.
fn template(seed: impl FnOnce(&TestDatabase)) -> &'static str {
    static TEMPLATE: OnceLock<String> = OnceLock::new();
    TEMPLATE.get_or_init(|| {
        ensure_app_role();
        let mut admin = connect(server());
        let name = format!("{}template", prefix());
        admin
            .batch_execute(&format!("CREATE DATABASE \"{name}\""))
            .unwrap();
        let mut owner = connect(&url_for(&name));
        migrations::run_pending(&mut owner).unwrap();
        migrations::grant_runtime(&mut owner, APP_ROLE).unwrap();
        migrations::activate_isolation(&mut owner).unwrap();
        // The migrations insert these; Python's test schema starts without them.
        owner
            .batch_execute("DELETE FROM materials; DELETE FROM sku_categories;")
            .unwrap();
        drop(owner);
        let database = TestDatabase { name, keep: true };
        seed(&database);
        database.name.clone()
    })
}

pub struct TestDatabase {
    name: String,
    keep: bool,
}

impl TestDatabase {
    /// A copy of the template. `seed` runs for the first test of the process only.
    pub fn new(seed: impl FnOnce(&TestDatabase)) -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let template = template(seed);
        let name = format!("{}{}", prefix(), COUNTER.fetch_add(1, Ordering::Relaxed));
        connect(server())
            .batch_execute(&format!(
                "CREATE DATABASE \"{name}\" TEMPLATE \"{template}\""
            ))
            .unwrap();
        Self { name, keep: false }
    }

    /// Migrated, granted and isolated, without test data.
    pub fn migrated_only() -> Self {
        ensure_app_role();
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let name = format!(
            "{}plain{}",
            prefix(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        connect(server())
            .batch_execute(&format!("CREATE DATABASE \"{name}\""))
            .unwrap();
        let mut owner = connect(&url_for(&name));
        migrations::run_pending(&mut owner).unwrap();
        migrations::grant_runtime(&mut owner, APP_ROLE).unwrap();
        migrations::activate_isolation(&mut owner).unwrap();
        Self { name, keep: false }
    }

    /// Without a single table. Its name starts with `kind`.
    pub fn empty(kind: &str) -> Self {
        ensure_app_role();
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let number = COUNTER.fetch_add(1, Ordering::Relaxed);
        let name = format!("{kind}{}empty{number}", prefix());
        connect(server())
            .batch_execute(&format!("CREATE DATABASE \"{name}\""))
            .unwrap();
        Self { name, keep: false }
    }

    /// As the last Python release leaves one: Alembic's version table and no Diesel table,
    /// the app role granted, isolation not yet active.
    pub fn at_alembic_head() -> Self {
        static TEMPLATE: OnceLock<String> = OnceLock::new();
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let template = TEMPLATE.get_or_init(|| {
            let mut template = Self::empty("");
            template.keep = true;
            let mut owner = template.admin();
            // Only the baseline existed at handoff. Later migrations must run in the release.
            owner
                .batch_execute(include_str!(
                    "../../../db/migrations/00000000000000_baseline/up.sql"
                ))
                .unwrap();
            owner
                .batch_execute(&format!(
                    "CREATE TABLE alembic_version (
                         version_num varchar(32) NOT NULL CONSTRAINT alembic_version_pkc PRIMARY KEY
                     );
                     INSERT INTO alembic_version VALUES ('{ALEMBIC_HEAD}');",
                ))
                .unwrap();
            migrations::grant_runtime(&mut owner, APP_ROLE).unwrap();
            template.name.clone()
        });
        let number = COUNTER.fetch_add(1, Ordering::Relaxed);
        let name = format!("{}alembic{number}", prefix());
        connect(server())
            .batch_execute(&format!(
                "CREATE DATABASE \"{name}\" TEMPLATE \"{template}\""
            ))
            .unwrap();
        Self { name, keep: false }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// As the superuser: sees and writes every business's rows.
    pub fn admin(&self) -> PgConnection {
        connect(&url_for(&self.name))
    }

    /// As the app role.
    pub fn app_url(&self) -> String {
        app_url_for(&self.name)
    }

    pub fn admin_url(&self) -> String {
        url_for(&self.name)
    }
}

impl Drop for TestDatabase {
    fn drop(&mut self) {
        if !self.keep {
            let _ = connect(server()).batch_execute(&format!(
                "DROP DATABASE IF EXISTS \"{}\" WITH (FORCE)",
                self.name
            ));
        }
    }
}
