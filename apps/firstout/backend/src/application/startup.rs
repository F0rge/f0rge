//! What runs once before the server accepts requests.
//!
//! This is the one ordered list of startup steps. Later lanes add theirs here, at the
//! place Python's `lifespan` in `app/main.py` has it.

use crate::{
    application::{accounts, locations, playground, roles, sku_classification, users},
    domain::{
        accounts::{CODE_DEPOSITS, CODE_OPENING, CODE_STOREFRONT_CLEARING},
        error::Result,
        users::HOME_TEAM_SLUG,
    },
    infrastructure::db::{Tx, directory, isolation},
    state::AppState,
};

type Step = fn(&mut Tx<'_>) -> Result<()>;

/// For the home business only: its defaults never become another customer's shops.
const HOME_STEPS: &[Step] = &[locations::seed_if_empty, boot_fixtures];

/// For every active business, each step in its own transaction.
const TEAM_STEPS: &[Step] = &[
    accounts::seed_chart_if_empty,
    |tx| accounts::ensure_system_account(tx, CODE_OPENING),
    |tx| accounts::ensure_system_account(tx, CODE_DEPOSITS),
    |tx| accounts::ensure_system_account(tx, CODE_STOREFRONT_CLEARING),
    accounts::ensure_category_chart,
    // The old backend's writes (release window, rollback) leave the link stale.
    |tx| sku_classification::relink_sku_categories(tx).map(|_| ()),
    accounts::ensure_bank_accounts,
];

/// For the home business only, last.
const HOME_STEPS_LAST: &[Step] = &[playground::seed_if_enabled];

pub fn run(state: &AppState) -> Result<()> {
    playground::check_config(state.config())?;
    warn_about_missing_settings(state);
    state
        .db()
        .connection(|conn| isolation::verify_stage(conn, state.config()))?;
    let teams = state.tx(None, |tx| {
        users::bootstrap_owner(tx)?;
        Ok(directory::active_teams(tx)?)
    })?;
    for team in teams {
        let is_home = team.slug == HOME_TEAM_SLUG;
        let steps = [roles::seed as Step]
            .into_iter()
            .chain(HOME_STEPS.iter().copied().filter(|_| is_home))
            .chain(TEAM_STEPS.iter().copied())
            .chain(HOME_STEPS_LAST.iter().copied().filter(|_| is_home));
        for step in steps {
            state.tx(Some(team.id), step)?;
        }
    }
    Ok(())
}

/// The role users, the storefront system user and the Walk-in customer, when
/// `SEED_BOOT_FIXTURES` is on.
pub fn boot_fixtures(tx: &mut Tx<'_>) -> Result<()> {
    if tx.config().seed_boot_fixtures {
        users::seed_role_users(tx)?;
        users::ensure_storefront_actor(tx, None)?;
        users::seed_walk_in_customer(tx)?;
    }
    Ok(())
}

fn warn_about_missing_settings(state: &AppState) {
    let config = state.config();
    if config.signing_key().is_none() {
        tracing::warn!(
            "Record workspace bulk actions disabled: configure RECORD_WORKSPACE_SIGNING_KEY"
        );
    }
    let mcp_key = !config.mcp_token_signing_key.is_empty() || config.signing_key().is_some();
    if !mcp_key || config.clerk_secret_key.is_empty() {
        tracing::warn!("Personal MCP access requires a signing key and CLERK_SECRET_KEY");
    }
}
