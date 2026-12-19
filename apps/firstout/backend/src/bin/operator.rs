//! Commands an operator runs by hand, with their own approval each. Never started by the
//! host, the server or a release. Addresses and keys come from the environment only.

use std::{env, fs, path::Path, process::ExitCode, thread};

use firstout_backend::{
    application::operator_commands::{check_cutover, import_staff, set_isolation, staff_inventory},
    config::Config,
    domain::{
        error::{Error, Result},
        operator_commands::{StaffAccess, compare_access},
    },
    infrastructure::clerk::ClerkApi,
    state::AppState,
};
use serde::Serialize;
use serde_json::json;
use uuid::Uuid;

const USAGE: &str = "usage: operator <command>

  tenant-cutover activate|deactivate     turn row-level security on, or off again while the
                                         original business is the only one. Needs
                                         MIGRATION_DATABASE_URL. Stop traffic first.
  clerk-preflight                        read-only: can everybody sign in through Clerk?
                                         Counts only. Exit code 2 means no.
  import-staff --team-id <id> [--commit] move staff to Clerk; without --commit only count
  staff-inventory snapshot <file>        write everybody's access to a file
  staff-inventory compare <old> <new>    exit code 1 when somebody lost access";

fn main() -> ExitCode {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let done = match arguments[..] {
        ["tenant-cutover", "activate"] => cutover(true),
        ["tenant-cutover", "deactivate"] => cutover(false),
        ["clerk-preflight"] => return preflight(),
        ["import-staff", "--team-id", team] => import(team, false),
        ["import-staff", "--team-id", team, "--commit"]
        | ["import-staff", "--commit", "--team-id", team] => import(team, true),
        ["staff-inventory", "snapshot", path] => snapshot(Path::new(path)),
        ["staff-inventory", "compare", old, new] => compare(Path::new(old), Path::new(new)),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    done.unwrap_or_else(|error| {
        eprintln!("{error}");
        ExitCode::FAILURE
    })
}

fn config() -> Result<Config> {
    Config::from_env().map_err(Error::internal)
}

fn cutover(active: bool) -> Result<ExitCode> {
    let owner = env::var("MIGRATION_DATABASE_URL").unwrap_or_default();
    if owner.is_empty() {
        return Err(Error::validation(
            "Explicit MIGRATION_DATABASE_URL required; no runtime fallback",
        ));
    }
    set_isolation(active, &owner, &config()?)?;
    Ok(ExitCode::SUCCESS)
}

/// Every failure reads as "stop", and never says more.
fn preflight() -> ExitCode {
    let found = config().and_then(|config| check_cutover(&AppState::production(config)));
    match found {
        Ok(counts) => {
            println!("{}", json!(counts));
            ExitCode::from(if counts.ready { 0 } else { 2 })
        }
        Err(_) => {
            let error = "Read-only preflight unavailable; cutover must stop";
            println!("{}", json!({"error": error, "ready": false}));
            ExitCode::from(2)
        }
    }
}

fn import(team: &str, commit: bool) -> Result<ExitCode> {
    let team_id: Uuid = team
        .parse()
        .map_err(|_| Error::validation("--team-id must be a UUID"))?;
    let config = config()?;
    let clerk = ClerkApi::new(&config);
    let state = AppState::production(config);
    let report = import_staff(&state, &clerk, team_id, commit, &thread::sleep)?;
    println!("{}", json!(report));
    Ok(ExitCode::SUCCESS)
}

fn pretty(value: &impl Serialize) -> Result<String> {
    serde_json::to_string_pretty(value).map_err(Error::internal)
}

fn snapshot(path: &Path) -> Result<ExitCode> {
    let people = staff_inventory(&AppState::production(config()?))?;
    fs::write(path, pretty(&people)? + "\n").map_err(Error::internal)?;
    Ok(ExitCode::SUCCESS)
}

fn compare(old: &Path, new: &Path) -> Result<ExitCode> {
    let read = |path: &Path| -> Result<Vec<StaffAccess>> {
        let text = fs::read(path).map_err(Error::internal)?;
        serde_json::from_slice(&text).map_err(Error::internal)
    };
    let failures = compare_access(&read(old)?, &read(new)?);
    let passed = failures.is_empty();
    println!(
        "{}",
        pretty(&json!({"passed": passed, "failures": failures}))?
    );
    Ok(ExitCode::from(u8::from(!passed)))
}
