//! Personal MCP token state and the credential format shared with legacy Firstout.

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use uuid::Uuid;

use super::{
    error::{Error, Result},
    identity::hex,
};

const CREDENTIAL_PREFIX: &str = "fo_mcp_";
const KEY_CONTEXT: &[u8] = b"firstout:mcp-personal-tokens:v1";

pub struct Token {
    pub id: Uuid,
    pub user_id: Uuid,
    pub team_id: Uuid,
    pub name: String,
    pub suffix: String,
    pub version: i32,
    pub expires_at: DateTime<Utc>,
    pub last_used_at: Option<DateTime<Utc>>,
    pub revoked_at: Option<DateTime<Utc>>,
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum TokenStatus {
    Active,
    Revoked,
    Expired,
}

impl Token {
    pub fn status(&self, now: DateTime<Utc>) -> TokenStatus {
        if self.revoked_at.is_some() {
            TokenStatus::Revoked
        } else if self.expires_at <= now {
            TokenStatus::Expired
        } else {
            TokenStatus::Active
        }
    }
}

pub struct Activity {
    pub id: Uuid,
    pub action: String,
    pub action_name: Option<String>,
    pub operation_id: Option<Uuid>,
    pub source: String,
    pub token_name: String,
    pub result: String,
    pub occurred_at: DateTime<Utc>,
}

pub struct Credential {
    pub team_id: Uuid,
    pub digest: String,
}

pub fn credential(secret: &str, signing_key: &str) -> Result<Option<Credential>> {
    let Some((locator, random)) = secret
        .strip_prefix(CREDENTIAL_PREFIX)
        .and_then(|value| value.split_once('_'))
    else {
        return Ok(None);
    };
    if locator.len() != 32
        || !locator
            .bytes()
            .all(|ch| ch.is_ascii_digit() || (b'a'..=b'f').contains(&ch))
        || random.len() != 43
        || !random
            .bytes()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'-' | b'_'))
    {
        return Ok(None);
    }
    let Ok(team_id) = Uuid::parse_str(locator) else {
        return Ok(None);
    };
    Ok(Some(Credential {
        team_id,
        digest: digest(secret, signing_key)?,
    }))
}

pub fn issue_secret(team_id: Uuid, entropy: [u8; 32]) -> String {
    format!(
        "{CREDENTIAL_PREFIX}{}_{}",
        team_id.simple(),
        URL_SAFE_NO_PAD.encode(entropy)
    )
}

pub fn digest(secret: &str, signing_key: &str) -> Result<String> {
    fn sign(key: &[u8], data: &[u8]) -> Result<[u8; 32]> {
        let mut mac = Hmac::<Sha256>::new_from_slice(key)
            .map_err(|_| Error::internal("Invalid MCP HMAC key"))?;
        mac.update(data);
        Ok(mac.finalize().into_bytes().into())
    }

    let scoped_key = sign(signing_key.as_bytes(), KEY_CONTEXT)?;
    Ok(hex(&sign(&scoped_key, secret.as_bytes())?))
}
