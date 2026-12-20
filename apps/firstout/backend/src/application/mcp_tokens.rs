//! Issue, rotate and verify personal tokens under a business's membership.

use chrono::{DateTime, TimeDelta, Utc};
use uuid::Uuid;

use crate::{
    config::Config,
    domain::{
        error::{Error, Found, Result},
        mcp_tokens::{self, Activity, Credential, Token, TokenStatus},
    },
    infrastructure::db::{Tx, mcp_tokens as tokens},
};

pub struct Access {
    pub endpoint: String,
    pub tokens: Vec<Token>,
    pub activity: Vec<Activity>,
    pub now: DateTime<Utc>,
}

pub struct Issued {
    pub token: Token,
    pub secret: String,
    pub now: DateTime<Utc>,
}

pub fn list(tx: &mut Tx<'_>) -> Result<Access> {
    let (team, user) = (tx.team_id()?, tx.user_id()?);
    Ok(Access {
        endpoint: tx.config().mcp_public_url.clone(),
        tokens: tokens::owned(tx, team, user)?,
        activity: tokens::activity(tx, team, user)?,
        now: tx.now().and_utc(),
    })
}

pub fn create(tx: &mut Tx<'_>, name: String, expires_in_days: i64) -> Result<Issued> {
    let (team, user) = (tx.team_id()?, tx.user_id()?);
    if tokens::active_clerk_identity(tx, team, user, true)?.is_none() {
        return Err(Error::unauthorized("Active staff membership is required"));
    }
    let now = tx.now().and_utc();
    if tokens::active_name_exists(tx, team, user, &name, now)? {
        return Err(Error::conflict("An active token already uses this name"));
    }
    let (secret, digest, suffix) = issue_secret(tx.config(), team)?;
    let token = Token {
        id: Uuid::new_v4(),
        user_id: user,
        team_id: team,
        name,
        suffix,
        version: 1,
        expires_at: now + TimeDelta::days(expires_in_days),
        last_used_at: None,
        revoked_at: None,
    };
    tokens::insert(tx, &token, &digest, now)?;
    record(tx, &token, "generated", "firstout", "success", None, None)?;
    Ok(Issued { token, secret, now })
}

pub fn rotate(tx: &mut Tx<'_>, id: Uuid, version: i64) -> Result<Issued> {
    let mut token = lock_owned(tx, id)?;
    let now = tx.now().and_utc();
    if token.status(now) != TokenStatus::Active || i64::from(token.version) != version {
        return Err(Error::conflict(
            "This token changed. Refresh before replacing it.",
        ));
    }
    let (secret, digest, suffix) = issue_secret(tx.config(), token.team_id)?;
    token.version = token
        .version
        .checked_add(1)
        .ok_or_else(|| Error::internal("MCP token version overflow"))?;
    token.last_used_at = None;
    token.suffix = suffix;
    tokens::rotate(tx, &token, &digest)?;
    record(tx, &token, "rotated", "firstout", "success", None, None)?;
    Ok(Issued { token, secret, now })
}

pub fn revoke(tx: &mut Tx<'_>, id: Uuid) -> Result<()> {
    let token = lock_owned(tx, id)?;
    if token.revoked_at.is_none() {
        let now = tx.now().and_utc();
        tokens::revoke(tx, &token, now)?;
        record(tx, &token, "revoked", "firstout", "success", None, None)?;
    }
    Ok(())
}

pub fn parse_credential(config: &Config, secret: &str) -> Result<Option<Credential>> {
    if !config.clerk_enabled || !config.is_enforced() {
        return Ok(None);
    }
    match signing_key(config) {
        Some(key) => mcp_tokens::credential(secret, key),
        None => Ok(None),
    }
}

/// Read the current directory identity before making the external Clerk request.
pub fn clerk_identity(
    tx: &mut Tx<'_>,
    credential: &Credential,
) -> Result<Option<(String, String)>> {
    let team = tx.team_id()?;
    if team != credential.team_id {
        return Ok(None);
    }
    let now = tx.now().and_utc();
    let token = tokens::for_authentication(tx, team, &credential.digest, false)?;
    match token.filter(|token| token.status(now) == TokenStatus::Active) {
        Some(token) => Ok(tokens::active_clerk_identity(
            tx,
            team,
            token.user_id,
            false,
        )?),
        None => Ok(None),
    }
}

/// Keep the token locked through the authenticated transaction, including during audit writes.
pub fn authenticate(
    tx: &mut Tx<'_>,
    credential: &Credential,
    identity: &(String, String),
) -> Result<Option<Token>> {
    let team = tx.team_id()?;
    if team != credential.team_id {
        return Ok(None);
    }
    let Some(mut token) = tokens::for_authentication(tx, team, &credential.digest, true)? else {
        return Ok(None);
    };
    let now = tx.now().and_utc();
    if token.status(now) != TokenStatus::Active
        || tokens::active_clerk_identity(tx, team, token.user_id, false)?.as_ref() != Some(identity)
    {
        return Ok(None);
    }
    tokens::touch(tx, &token, now)?;
    token.last_used_at = Some(now);
    Ok(Some(token))
}

pub fn record(
    tx: &mut Tx<'_>,
    token: &Token,
    action: &str,
    source: &str,
    result: &str,
    action_name: Option<&str>,
    operation_id: Option<Uuid>,
) -> Result<()> {
    let event = Activity {
        id: Uuid::new_v4(),
        action: action.to_owned(),
        source: source.to_owned(),
        result: result.to_owned(),
        token_name: token.name.clone(),
        occurred_at: tx.now().and_utc(),
        action_name: action_name.map(str::to_owned),
        operation_id,
    };
    Ok(tokens::record(tx, token, &event)?)
}

fn lock_owned(tx: &mut Tx<'_>, id: Uuid) -> Result<Token> {
    let (team, user) = (tx.team_id()?, tx.user_id()?);
    let token = tokens::lock_owned(tx, team, user, id)?.found("MCP token not found")?;
    if tokens::active_clerk_identity(tx, team, user, false)?.is_none() {
        return Err(Error::forbidden("Active staff membership is required"));
    }
    Ok(token)
}

fn signing_key(config: &Config) -> Option<&str> {
    if config.mcp_token_signing_key.is_empty() {
        config.signing_key()
    } else {
        Some(&config.mcp_token_signing_key)
    }
}

fn issue_secret(config: &Config, team: Uuid) -> Result<(String, String, String)> {
    let key = signing_key(config)
        .filter(|_| !config.clerk_secret_key.is_empty())
        .ok_or_else(|| Error::unavailable("Personal MCP tokens are temporarily unavailable"))?;
    let mut entropy = [0; 32];
    getrandom::fill(&mut entropy).map_err(|_| Error::internal("MCP token entropy unavailable"))?;
    let secret = mcp_tokens::issue_secret(team, entropy);
    let digest = mcp_tokens::digest(&secret, key)?;
    let suffix = secret[secret.len() - 4..].to_owned();
    Ok((secret, digest, suffix))
}
