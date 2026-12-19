//! Who is calling: Clerk session claims, tenant hosts, staff identity and the active tab.

use std::collections::BTreeSet;

use serde_json::Value;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use uuid::Uuid;

use super::error::{Error, Kind, Result};

/// A colleague's membership of one business, read from the database on every request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaffIdentity {
    pub user_id: Uuid,
    pub team_id: Uuid,
    pub team_name: String,
    pub team_slug: String,
    pub role: String,
    pub default_location_id: Option<Uuid>,
    /// Every key the role grants.
    pub permissions: BTreeSet<String>,
}

impl StaffIdentity {
    pub fn may(&self, key: &str) -> bool {
        self.permissions.contains(key)
    }
}

/// A trade customer's approved access to one business.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PortalPrincipal {
    pub portal_user_id: Uuid,
    pub access_id: Uuid,
    pub organisation_id: Uuid,
}

/// A staff member the MCP server has already authenticated, acting in-process.
///
/// It travels as a request extension, which only code in this process can set: no header,
/// cookie or body becomes one. The user, membership and team are read again on every call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpActor {
    user_id: Uuid,
    clerk_org_id: String,
    /// The token's business. The membership resolved from the organisation must match it.
    team_id: Uuid,
}

impl McpActor {
    /// `None` without an organisation: an empty one would fall back to the legacy home
    /// grant instead of the organisation the MCP token was verified against.
    pub fn new(user_id: Uuid, clerk_org_id: &str, team_id: Uuid) -> Option<Self> {
        (!clerk_org_id.is_empty()).then(|| Self {
            user_id,
            clerk_org_id: clerk_org_id.to_owned(),
            team_id,
        })
    }

    pub fn user_id(&self) -> Uuid {
        self.user_id
    }

    pub fn clerk_org_id(&self) -> &str {
        &self.clerk_org_id
    }

    pub fn team_id(&self) -> Uuid {
        self.team_id
    }
}

/// A verified Clerk session. The organisation fields are empty when none is active.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClerkSession {
    pub user_id: String,
    pub org_id: String,
    pub org_slug: String,
    pub org_role: String,
    pub session_id: String,
}

/// What a route needs from the Clerk session besides a valid signature.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionNeeds {
    /// Trade customers and onboarding: an active session, no organisation.
    ActiveSession,
    /// Staff: an active organisation and a session ID.
    Organisation,
}

const RESERVED_SLUGS: [&str; 13] = [
    "www", "api", "app", "admin", "mail", "status", "support", "billing", "signup", "login",
    "static", "cdn", "trade",
];
const APEX_HOSTS: [&str; 4] = [
    "firstout.co.za",
    "www.firstout.co.za",
    "app.firstout.co.za",
    "api.firstout.co.za",
];
const LOCAL_HOSTS: [&str; 6] = [
    "localhost:3003",
    "localhost:8003",
    "127.0.0.1:3003",
    "127.0.0.1:8003",
    "testserver",
    "test",
];
const TENANT_SUFFIX: &str = ".app.firstout.co.za";
/// Seconds of clock drift allowed on `exp`, `nbf` and `iat`.
const LEEWAY: f64 = 5.0;

/// Lowercase letters, digits and inner hyphens, at most 63 characters, and not reserved.
pub fn is_valid_slug(slug: &str) -> bool {
    let allowed = |ch: char| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-';
    (1..=63).contains(&slug.len())
        && slug.chars().all(allowed)
        && !slug.starts_with('-')
        && !slug.ends_with('-')
        && !RESERVED_SLUGS.contains(&slug)
}

pub fn validate_slug(slug: &str) -> Result<&str> {
    if is_valid_slug(slug) {
        Ok(slug)
    } else {
        Err(Error::validation("Invalid tenant slug"))
    }
}

/// The tenant a host names, or `None` for the shared hosts. Never an authentication step.
pub fn tenant_slug_from_host(host: &str, allow_local: bool) -> Result<Option<String>> {
    if (allow_local && LOCAL_HOSTS.contains(&host)) || APEX_HOSTS.contains(&host) {
        return Ok(None);
    }
    let Some(slug) = host.strip_suffix(TENANT_SUFFIX) else {
        return Err(Error::validation("Invalid host"));
    };
    validate_slug(slug).map(|slug| Some(slug.to_owned()))
}

pub fn require_matching_host(host_slug: Option<&str>, team_slug: &str) -> Result<()> {
    match host_slug {
        Some(slug) if slug != team_slug => Err(Error::forbidden("Tenant host mismatch")),
        _ => Ok(()),
    }
}

/// The session in a token whose signature is already verified.
///
/// `now` is in Unix seconds. Any claim that does not fit gives the same 401, so a caller
/// cannot learn which one was wrong.
pub fn clerk_session(
    claims: &Value,
    needs: SessionNeeds,
    issuer: &str,
    authorized_parties: &[String],
    now: f64,
) -> Result<ClerkSession> {
    let session = read_claims(claims, needs, issuer, authorized_parties, now)
        .ok_or_else(|| Error::unauthorized("Invalid Clerk session"))?;
    if needs == SessionNeeds::Organisation && session.session_id.is_empty() {
        return Err(Error::unauthorized("Clerk session ID required"));
    }
    Ok(session)
}

fn read_claims(
    claims: &Value,
    needs: SessionNeeds,
    issuer: &str,
    authorized_parties: &[String],
    now: f64,
) -> Option<ClerkSession> {
    let in_window = claims.get("exp")?.as_f64()? > now - LEEWAY
        && claims.get("nbf")?.as_f64()? <= now + LEEWAY
        && claims.get("iat")?.as_f64()? <= now + LEEWAY;
    if !in_window || claims.get("iss")?.as_str()? != issuer {
        return None;
    }
    if claims.get("sts").and_then(Value::as_str) == Some("pending") {
        return None;
    }
    let organisation = match claims.get("o") {
        None | Some(Value::Null) => None,
        Some(Value::Object(map)) => Some(map),
        Some(_) => return None,
    };
    // Clerk's compact claim first, then the two long spellings.
    let organisation_claim = |short: &str, long: &[&str]| -> Option<String> {
        let compact = organisation.and_then(|map| map.get(short));
        let found = std::iter::once(compact)
            .chain(long.iter().map(|name| claims.get(*name)))
            .flatten()
            .find(|value| !value.is_null() && value.as_str() != Some(""));
        match found {
            None => Some(String::new()),
            Some(value) => value.as_str().map(str::to_owned),
        }
    };
    let org_id = organisation_claim("id", &["org_id", "orgId"])?;
    let org_slug = organisation_claim("slg", &["org_slug", "orgSlug"])?;
    let org_role = organisation_claim("rol", &["org_role"])?;
    let user_id = claims.get("sub")?.as_str().filter(|sub| !sub.is_empty())?;
    if needs == SessionNeeds::Organisation && (org_id.is_empty() || org_slug.is_empty()) {
        return None;
    }
    if !org_slug.is_empty() && !is_valid_slug(&org_slug) {
        return None;
    }
    let party = claims.get("azp").and_then(Value::as_str)?;
    let tenant_origin = format!("https://{org_slug}{TENANT_SUFFIX}");
    let allowed = !authorized_parties.is_empty()
        && (authorized_parties.iter().any(|origin| origin == party)
            || (!org_slug.is_empty() && party == tenant_origin));
    if !allowed {
        return None;
    }
    let session_id = match claims.get("sid") {
        None | Some(Value::Null) => "",
        Some(value) => value.as_str()?,
    };
    if session_id.chars().count() > 255 {
        return None;
    }
    Some(ClerkSession {
        user_id: user_id.to_owned(),
        org_id,
        org_slug,
        org_role,
        session_id: session_id.to_owned(),
    })
}

pub const STAFF_TAB_HEADER: &str = "X-Firstout-Tab";
pub const STAFF_TAB_STATUS_HEADER: &str = "X-Firstout-Tab-Status";

/// One browser tab of one Clerk session. A colleague's account belongs to one at a time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaffTabCredential {
    pub user_id: Uuid,
    pub session_id: String,
    pub digest: String,
}

impl StaffTabCredential {
    /// `raw` must be a version 4 UUID in its canonical spelling.
    pub fn from_header(user_id: Uuid, session_id: &str, raw: Option<&str>) -> Option<Self> {
        let raw = raw?;
        let tab_id = Uuid::parse_str(raw).ok()?;
        if tab_id.get_version_num() != 4 || tab_id.to_string() != raw {
            return None;
        }
        let digest = Sha256::digest(tab_id.as_bytes());
        Some(Self {
            user_id,
            session_id: session_id.to_owned(),
            digest: hex(&digest),
        })
    }

    pub fn matches(&self, session_id: Option<&str>, digest: Option<&str>) -> bool {
        session_id == Some(self.session_id.as_str())
            && digest.is_some_and(|digest| constant_time_eq(&self.digest, digest))
    }
}

pub fn staff_tab_required() -> Error {
    Error::refused(
        Kind::PreconditionRequired,
        "Reload Firstout to claim your active tab",
    )
}

pub fn staff_tab_conflict() -> Error {
    Error::conflict("Firstout is open in another tab")
        .with_header(STAFF_TAB_STATUS_HEADER, "blocked")
}

/// For tokens, digests and signatures: the time taken does not depend on where they differ.
pub fn constant_time_eq(left: &str, right: &str) -> bool {
    left.as_bytes().ct_eq(right.as_bytes()).into()
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn bad_hosts() {
        for host in [
            "evilfirstout.co.za",
            "a.app.firstout.co.za.evil.com",
            "a.b.app.firstout.co.za",
            "-a.app.firstout.co.za",
            "admin.app.firstout.co.za",
            "API.app.firstout.co.za",
            "a.app.firstout.co.za:443",
            "a.app.firstout.co.za,evil.com",
        ] {
            assert!(tenant_slug_from_host(host, false).is_err(), "{host}");
        }
    }

    #[test]
    fn hosts_and_mismatch() {
        let slug = tenant_slug_from_host("firstout.app.firstout.co.za", false).unwrap();
        assert_eq!(slug.as_deref(), Some("firstout"));
        assert_eq!(
            tenant_slug_from_host("app.firstout.co.za", false).unwrap(),
            None
        );
        let refused = require_matching_host(Some("other"), "firstout").unwrap_err();
        assert_eq!(refused.kind(), Some(Kind::Forbidden));
    }

    #[test]
    fn actor_needs_a_user_id_an_organisation_and_a_team() {
        // The types already refuse a missing or textual user and team ID.
        assert!(McpActor::new(Uuid::new_v4(), "", Uuid::new_v4()).is_none());
        assert!(McpActor::new(Uuid::new_v4(), "org_1", Uuid::new_v4()).is_some());
    }

    #[test]
    fn a_tab_header_must_be_a_canonical_version_4_uuid() {
        let read = |raw: &str| StaffTabCredential::from_header(Uuid::nil(), "sess", Some(raw));
        let tab = Uuid::new_v4();
        assert!(read(&tab.to_string()).is_some());
        assert!(
            read(&tab.to_string().to_uppercase()).is_none()
                || tab.to_string().chars().all(|ch| !ch.is_alphabetic())
        );
        assert!(read(&tab.simple().to_string()).is_none());
        assert!(read("00000000-0000-1000-8000-000000000000").is_none());
        assert!(read("invalid").is_none());
    }

    #[test]
    fn organisation_claims_must_be_text() {
        let claims = json!({
            "iss": "https://issuer", "sub": "user", "sid": "sess", "azp": "http://test",
            "exp": 100, "nbf": 1, "iat": 1, "o": {"id": 5, "slg": "shop"},
        });
        let read = |claims: &Value| {
            clerk_session(
                claims,
                SessionNeeds::ActiveSession,
                "https://issuer",
                &["http://test".into()],
                50.0,
            )
        };
        assert!(read(&claims).is_err());
        let mut valid = claims.clone();
        valid["o"]["id"] = json!("org");
        assert_eq!(read(&valid).unwrap().org_slug, "shop");
    }
}
