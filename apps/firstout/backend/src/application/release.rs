//! The release step: migrations, the receipt and the grants, once, before an image serves.
//! And the readiness answer that reads the receipt.
//!
//! Python's `app/commands/release_migrate.py` and `app/services/release_readiness.py`. No
//! credential or SQL error is ever part of a refusal.

use std::{
    thread,
    time::{Duration, Instant},
};

use diesel::{Connection, PgConnection};
use serde::Serialize;

use crate::{
    config::Config,
    domain::{
        error::{Error, Result},
        release::{
            ALEMBIC_HEAD, Mode, Plan, Policy, Readiness, Receipt, is_source_commit, plan,
            readiness, refuse,
        },
    },
    infrastructure::db::migrations,
    state::AppState,
};

/// How long a second release waits for the first.
pub const LOCK_WAIT: Duration = Duration::from_secs(30);

/// How long the readiness probe may take. The deployment asks often, also of a stuck server.
const PROBE_LIMIT: Duration = Duration::from_secs(5);

pub struct Release<'a> {
    /// The role that owns the tables.
    pub migration_url: &'a str,
    /// What the server itself will use.
    pub runtime_url: &'a str,
    pub source_commit: &'a str,
    pub bootstrap_test_database: bool,
    pub lock_wait: Duration,
}

/// What the release prints. Fields in alphabetical order, as Python printed them.
#[derive(Debug, Serialize)]
pub struct Released {
    /// The Alembic revision this release took over, only the first time.
    pub adopted_revision: Option<&'static str>,
    pub applied_revisions: Vec<String>,
    pub migration_receipt: bool,
    pub policy_sha256: String,
    /// Whether this commit had been released to this database before.
    pub replayed: bool,
    pub schema_revision: String,
    pub source_commit: String,
    pub status: &'static str,
}

/// Brings a deployed database to this image's schema, or changes nothing.
pub fn migrate(release: &Release<'_>) -> Result<Released> {
    if !is_source_commit(release.source_commit) {
        return Err(refuse("SOURCE_COMMIT must be the image's full source SHA"));
    }
    let policy = migrations::policy()?;
    let database = database_name(release.migration_url)?;
    if database != database_name(release.runtime_url)? {
        return Err(refuse("Migration and runtime database names differ"));
    }
    let mode = if release.bootstrap_test_database {
        Mode::BootstrapTestDatabase
    } else {
        Mode::Release
    };
    let mut owner = connect(release.migration_url)?;
    with_release_lock(&mut owner, release.lock_wait, |owner| {
        let role = runtime_role(owner, release.runtime_url)?;
        let plan = plan(&policy, &migrations::recorded(owner)?, &database, mode)?;
        owner.transaction(|owner| {
            apply(owner, &policy, &plan)?;
            let replayed = write_receipt(owner, &policy, release.source_commit, &plan)?;
            migrations::restrict_metadata(owner, &role)?;
            migrations::grant_release_tables(owner, &role)?;
            Ok(Released {
                adopted_revision: plan.adopt.then_some(ALEMBIC_HEAD),
                applied_revisions: plan.pending,
                migration_receipt: true,
                policy_sha256: policy.sha256.clone(),
                replayed,
                schema_revision: policy.target_revision.clone(),
                source_commit: release.source_commit.to_owned(),
                status: "ok",
            })
        })
    })
}

/// `alembic upgrade head`: the schema alone, as one owner, without a receipt or grants. For a
/// local database and the image check. The server never calls itself ready after it.
pub fn migrate_schema_only(migration_url: &str) -> Result<Vec<String>> {
    let policy = migrations::policy()?;
    let database = database_name(migration_url)?;
    let mut owner = connect(migration_url)?;
    with_release_lock(&mut owner, LOCK_WAIT, |owner| {
        let found = migrations::recorded(owner)?;
        let plan = plan(&policy, &found, &database, Mode::SchemaOnly)?;
        owner.transaction(|owner| apply(owner, &policy, &plan))?;
        Ok(plan.pending)
    })
}

fn apply(owner: &mut PgConnection, policy: &Policy, plan: &Plan) -> Result<()> {
    migrations::bound_waiting(owner)?;
    if plan.adopt {
        migrations::adopt_baseline(owner)?;
    }
    let ran = migrations::run_pending(owner)?;
    let reached = migrations::applied(owner)?;
    if ran != plan.pending.len() || reached.last() != Some(&policy.target_revision) {
        return Err(refuse("Migration did not reach the image schema head"));
    }
    Ok(())
}

/// Whether the commit already had its receipt.
fn write_receipt(
    owner: &mut PgConnection,
    policy: &Policy,
    source_commit: &str,
    plan: &Plan,
) -> Result<bool> {
    let receipt = Receipt::of(policy);
    match migrations::receipt(owner, source_commit)? {
        Some(existing) if existing != receipt => Err(refuse(
            "Source commit already has a different migration receipt",
        )),
        Some(_) => Ok(true),
        None => {
            let from = plan.from.as_deref();
            migrations::insert_receipt(owner, source_commit, &receipt, from)?;
            Ok(false)
        }
    }
}

/// The lock is given back whatever `work` answers.
fn with_release_lock<T>(
    owner: &mut PgConnection,
    wait: Duration,
    work: impl FnOnce(&mut PgConnection) -> Result<T>,
) -> Result<T> {
    let started = Instant::now();
    while !migrations::try_release_lock(owner)? {
        if started.elapsed() >= wait {
            return Err(refuse("Another migration is running; lock wait expired"));
        }
        thread::sleep(Duration::from_millis(100).min(wait));
    }
    let answer = work(owner);
    let unlocked = migrations::end_release_lock(owner);
    // The first failure is the one to report.
    answer.and_then(|value| unlocked.map(|()| value))
}

/// The role the server signs in as, once it is proven to reach the owner's database. Equal
/// names on two servers are not enough, and two addresses of one server are fine.
fn runtime_role(owner: &mut PgConnection, runtime_url: &str) -> Result<String> {
    let mut runtime = connect(&with_connect_timeout(runtime_url))?;
    if !migrations::share_database(owner, &mut runtime)? {
        return Err(refuse(
            "Migration and runtime credentials reach different databases",
        ));
    }
    migrations::session_role(&mut runtime)
}

/// `DATABASE_URL` forms of any of our tools, as libpq wants them.
pub fn owner_url(url: &str) -> String {
    let config = Config {
        database_url: url.to_owned(),
        ..Config::default()
    };
    config.libpq_url()
}

/// libpq repeats part of a malformed address in its error, which can be the password.
pub fn connect(url: &str) -> Result<PgConnection> {
    PgConnection::establish(url).map_err(|_| Error::internal("Cannot connect to the database"))
}

fn with_connect_timeout(url: &str) -> String {
    let separator = if url.contains('?') { '&' } else { '?' };
    format!("{url}{separator}connect_timeout=10")
}

fn database_name(url: &str) -> Result<String> {
    let url = reqwest::Url::parse(url)
        .map_err(|_| Error::internal("The database address is malformed"))?;
    Ok(url.path().trim_start_matches('/').to_owned())
}

/// `None` when this image must not serve from this database.
pub fn check_readiness(state: &AppState) -> Result<Option<Readiness>> {
    let source_commit = &state.config().source_commit;
    if !is_source_commit(source_commit) {
        return Ok(None);
    }
    let policy = migrations::policy()?;
    let (applied, receipt) = state.db().probe(PROBE_LIMIT, |conn| {
        Ok((
            migrations::applied(conn)?,
            migrations::receipt(conn, source_commit)?,
        ))
    })?;
    Ok(readiness(&policy, source_commit, &applied, receipt))
}
