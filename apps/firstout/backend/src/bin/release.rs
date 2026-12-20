//! Runs the reviewed migrations once, before the host promotes this image. Railway starts it
//! as the pre-deploy command, without a shell. It prints one line of JSON and never a
//! credential or an SQL error.

use std::{env, process::ExitCode};

use firstout_backend::{
    application::release::{self, LOCK_WAIT, Release},
    config::Config,
    domain::{
        error::{Error, Result},
        release::Refused,
    },
    infrastructure::db::migrations,
};
use serde_json::{Value, json};

const USAGE: &str = "usage: release [--describe | --bootstrap-test-database | --schema-only]

  (none)                     migrate the deployed database, write the receipt and the grants
  --describe                 print the image's schema, without a database
  --bootstrap-test-database  the same as a release, on an empty firstout_cd_test_ database
  --schema-only              migrate an empty or local database as its owner, nothing else;
                             refused on a database that Alembic built

MIGRATION_DATABASE_URL names the owner and defaults to the runtime's DATABASE_URL.
SOURCE_COMMIT is the commit the image was built from.";

fn main() -> ExitCode {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let action = match arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => || migrate(false),
        ["--bootstrap-test-database"] => || migrate(true),
        ["--describe"] => describe,
        ["--schema-only"] => schema_only,
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    let (answer, code) = match action() {
        Ok(answer) => (answer, ExitCode::SUCCESS),
        Err(error) => (failure(&error), ExitCode::FAILURE),
    };
    println!("{answer}");
    code
}

fn failure(error: &Error) -> Value {
    match error {
        Error::Internal(cause) if cause.is::<Refused>() => {
            json!({"status": "refused", "reason": cause.to_string()})
        }
        _ => json!({
            "status": "failed",
            "reason": "Migration failed; inspect privileged database diagnostics privately",
        }),
    }
}

fn describe() -> Result<Value> {
    let policy = migrations::policy()?;
    Ok(json!({"policy_sha256": policy.sha256, "schema_revision": policy.target_revision}))
}

/// The server's settings and the owner's address.
fn addresses() -> Result<(Config, String)> {
    let config = Config::from_env().map_err(Error::internal)?;
    let owner = env::var("MIGRATION_DATABASE_URL")
        .ok()
        .filter(|url| !url.is_empty())
        .map_or_else(|| config.libpq_url(), |url| release::owner_url(&url));
    Ok((config, owner))
}

fn migrate(bootstrap_test_database: bool) -> Result<Value> {
    let (config, migration_url) = addresses()?;
    let released = release::migrate(&Release {
        migration_url: &migration_url,
        runtime_url: &config.libpq_url(),
        source_commit: &env::var("SOURCE_COMMIT").unwrap_or_default(),
        bootstrap_test_database,
        lock_wait: LOCK_WAIT,
    })?;
    serde_json::to_value(released).map_err(Error::internal)
}

fn schema_only() -> Result<Value> {
    let (_, migration_url) = addresses()?;
    let applied = release::migrate_schema_only(&migration_url)?;
    Ok(json!({"applied_revisions": applied, "status": "ok"}))
}
