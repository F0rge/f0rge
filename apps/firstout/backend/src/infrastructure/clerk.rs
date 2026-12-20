//! Clerk: session token verification and the server API.
//!
//! Upstream bodies, tokens and credentials never reach an error message or a log.

use std::{
    collections::HashMap,
    future::Future,
    pin::Pin,
    sync::Mutex,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use jsonwebtoken::{
    Algorithm, DecodingKey, Validation, decode, decode_header,
    jwk::{JwkSet, PublicKeyUse},
};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use uuid::Uuid;

use super::http::{HTTP, PUBLIC_HTTP, percent_encode};
use crate::{
    application::ports::{IdentityProvider, NewOrganisation, SessionVerifier, StaffImport},
    config::Config,
    domain::{
        error::{Error, Result},
        identity::{ClerkSession, SessionNeeds, clerk_session},
    },
};

/// Where the issuer's public keys come from.
pub enum KeySource {
    /// The address of the key set, kept for five minutes.
    Jwks(String),
    /// One known key, for tests.
    Fixed(Box<DecodingKey>),
}

const KEY_LIFETIME: Duration = Duration::from_secs(300);

/// Python's `verify_clerk_session`. `libs/rust/identity` does not fit: it verifies Cloudflare
/// Access assertions against one audience and an approved email list.
pub struct ClerkSessions {
    available: bool,
    issuer: String,
    authorized_parties: Vec<String>,
    source: KeySource,
    keys: Mutex<Option<(Instant, HashMap<String, DecodingKey>)>>,
}

impl KeySource {
    /// Where a Clerk issuer publishes its keys.
    pub fn of_issuer(config: &Config) -> Self {
        Self::Jwks(format!(
            "{}/.well-known/jwks.json",
            config.clerk_issuer.trim_end_matches('/')
        ))
    }
}

impl ClerkSessions {
    pub fn new(config: &Config, source: KeySource) -> Self {
        Self {
            available: config.is_enforced()
                && config.clerk_enabled
                && config.clerk_issuer.starts_with("https://"),
            issuer: config.clerk_issuer.clone(),
            authorized_parties: config.clerk_authorized_parties.clone(),
            source,
            keys: Mutex::new(None),
        }
    }

    fn key(&self, token: &str) -> Option<DecodingKey> {
        let address = match &self.source {
            KeySource::Fixed(key) => return Some((**key).clone()),
            KeySource::Jwks(address) => address,
        };
        let key_id = decode_header(token).ok()?.kid?;
        if let Some(key) = self.known_key(&key_id) {
            return Some(key);
        }
        // Not locked while downloading: a token with an unknown key must not make everyone
        // else wait for Clerk.
        let Some(known) = download_keys(address) else {
            return self.keep_known_key(&key_id);
        };
        let key = known.get(&key_id).cloned();
        *self.keys.lock().ok()? = Some((Instant::now(), known));
        key
    }

    fn known_key(&self, key_id: &str) -> Option<DecodingKey> {
        let keys = self.keys.lock().ok()?;
        let (loaded, known) = keys.as_ref()?;
        (loaded.elapsed() < KEY_LIFETIME).then(|| known.get(key_id).cloned())?
    }

    /// While Clerk is unreachable an expired key stays good, as PyJWT's does, and is not asked
    /// for again before another `KEY_LIFETIME`: each attempt can take five seconds.
    fn keep_known_key(&self, key_id: &str) -> Option<DecodingKey> {
        let mut keys = self.keys.lock().ok()?;
        let (loaded, known) = keys.as_mut()?;
        let key = known.get(key_id)?.clone();
        *loaded = Instant::now();
        Some(key)
    }

    /// The claims of a token with a valid RS256 signature. Their content is checked apart.
    fn signed_claims(&self, token: &str) -> Option<Value> {
        let mut signature_only = Validation::new(Algorithm::RS256);
        signature_only.required_spec_claims.clear();
        signature_only.validate_exp = false;
        signature_only.validate_aud = false;
        decode::<Value>(token, &self.key(token)?, &signature_only)
            .ok()
            .map(|token| token.claims)
    }
}

/// `None` when the set cannot be read or holds no signing key.
fn download_keys(address: &str) -> Option<HashMap<String, DecodingKey>> {
    let response = PUBLIC_HTTP
        .get(address)
        .timeout(Duration::from_secs(5))
        .send()
        .ok()?;
    let set: JwkSet = response.error_for_status().ok()?.json().ok()?;
    let signing = set.keys.iter().filter(|key| {
        matches!(
            key.common.public_key_use,
            None | Some(PublicKeyUse::Signature)
        )
    });
    let known: HashMap<_, _> = signing
        .filter_map(|key| Some((key.common.key_id.clone()?, DecodingKey::from_jwk(key).ok()?)))
        .collect();
    (!known.is_empty()).then_some(known)
}

impl SessionVerifier for ClerkSessions {
    fn verify(&self, token: &str, needs: SessionNeeds) -> Result<ClerkSession> {
        if !self.available {
            return Err(Error::unauthorized("Clerk authentication unavailable"));
        }
        let claims = self
            .signed_claims(token)
            .ok_or_else(|| Error::unauthorized("Invalid Clerk session"))?;
        // The real clock, not the `Clock` port: a token's lifetime is not business time.
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(Error::internal)?;
        clerk_session(
            &claims,
            needs,
            &self.issuer,
            &self.authorized_parties,
            now.as_secs_f64(),
        )
    }
}

/// Python's `ClerkAPI`.
pub struct ClerkApi {
    base: String,
    secret: String,
    sign_up_url: String,
    mcp_http: Option<reqwest::Client>,
    mcp_slots: tokio::sync::Semaphore,
}

impl ClerkApi {
    pub fn new(config: &Config) -> Self {
        Self::with_base(config, "https://api.clerk.com/v1")
    }

    /// `base` is a local server in tests.
    pub fn with_base(config: &Config, base: &str) -> Self {
        Self {
            base: base.to_owned(),
            secret: config.clerk_secret_key.clone(),
            sign_up_url: format!("{}/sign-up", config.app_url()),
            mcp_http: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .ok(),
            mcp_slots: tokio::sync::Semaphore::new(8),
        }
    }

    /// One cancellable GET. The caller budgets both requests and response bodies together.
    async fn mcp_get(&self, path: &str, query: &[(&str, &str)]) -> Result<Option<Value>> {
        const MAX_PROVIDER_BODY: usize = 1024 * 1024;
        let client = self
            .mcp_http
            .as_ref()
            .filter(|_| !self.secret.is_empty())
            .ok_or_else(request_failed)?;
        let mut response = client
            .get(format!("{}{path}", self.base))
            .bearer_auth(&self.secret)
            .query(query)
            .send()
            .await
            .map_err(|_| request_failed())?;
        if response.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !response.status().is_success()
            || response
                .content_length()
                .is_some_and(|size| size > MAX_PROVIDER_BODY as u64)
        {
            return Err(request_failed());
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| request_failed())? {
            if chunk.len() > MAX_PROVIDER_BODY - body.len() {
                return Err(request_failed());
            }
            body.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&body)
            .map(Some)
            .map_err(|_| request_failed())
    }

    /// `None` when Clerk answers 404.
    fn request(
        &self,
        method: &Method,
        path: &str,
        body: Option<&Value>,
        query: &[(&str, String)],
    ) -> Result<Option<Value>> {
        if self.secret.is_empty() {
            return Err(Error::external(
                "Clerk server credentials are not configured",
            ));
        }
        for attempt in 0..3 {
            let mut request = HTTP
                .request(method.clone(), format!("{}{path}", self.base))
                .bearer_auth(&self.secret)
                .query(query)
                .timeout(Duration::from_secs(15));
            if let Some(body) = body {
                request = request.json(body);
            }
            let response = request
                .send()
                .map_err(|_| Error::external("Clerk is unavailable; retry safely"))?;
            match response.status() {
                StatusCode::TOO_MANY_REQUESTS if attempt < 2 => {
                    thread::sleep(Duration::from_secs(1 << attempt));
                }
                StatusCode::NOT_FOUND => return Ok(None),
                StatusCode::CONFLICT | StatusCode::UNPROCESSABLE_ENTITY => {
                    return Err(Error::conflict(
                        "Clerk could not create this identity or organisation; review existing records",
                    ));
                }
                status if status.is_success() => {
                    let text = response.text().unwrap_or_default();
                    if text.is_empty() {
                        return Ok(Some(json!({})));
                    }
                    return serde_json::from_str(&text)
                        .map(Some)
                        .map_err(|_| Error::external("Clerk returned an invalid response"));
                }
                _ => return Err(request_failed()),
            }
        }
        Err(Error::external("Clerk rate limit reached; retry later"))
    }

    fn required(&self, method: &Method, path: &str, body: Option<&Value>) -> Result<Value> {
        self.request(method, path, body, &[])?
            .ok_or_else(request_failed)
    }

    fn list(&self, path: &str, filter: Option<(&str, &str)>) -> Result<Vec<Value>> {
        const PAGE: usize = 100;
        let mut items = Vec::new();
        for offset in (0..10_000).step_by(PAGE) {
            let mut query = vec![("limit", PAGE.to_string()), ("offset", offset.to_string())];
            query.extend(filter.map(|(name, value)| (name, value.to_owned())));
            let page = match self.request(&Method::GET, path, None, &query)? {
                Some(Value::Array(page)) => page,
                Some(Value::Object(mut body)) => match body.remove("data") {
                    Some(Value::Array(page)) => page,
                    None => Vec::new(),
                    Some(_) => return Err(Error::external("Clerk returned an invalid list")),
                },
                Some(_) => return Err(Error::external("Clerk returned an invalid list")),
                None => return Err(request_failed()),
            };
            let count = page.len();
            items.extend(page);
            if count < PAGE {
                return Ok(items);
            }
        }
        Err(Error::external(
            "Clerk result exceeds the supported directory size",
        ))
    }
}

// Importing existing staff: `StaffImport`, never part of a request.
impl ClerkApi {
    /// The person an earlier import created for this local ID. Never matched by email.
    pub fn find_external_user(&self, external_id: &str) -> Result<Option<Value>> {
        let users = self.list("/users", Some(("external_id", external_id)))?;
        let mut exact = users
            .into_iter()
            .filter(|user| user["external_id"] == external_id);
        let found = exact.next();
        if exact.next().is_some() {
            return Err(Error::conflict("Clerk external identity is ambiguous"));
        }
        Ok(found)
    }

    /// `payload` must hold `external_id`. Returns the Clerk user ID.
    pub fn create_user(&self, payload: &Value) -> Result<String> {
        let external_id = payload["external_id"].as_str().unwrap_or_default();
        if let Some(existing) = self.find_external_user(external_id)? {
            return record_id(&existing);
        }
        record_id(&self.required(&Method::POST, "/users", Some(payload))?)
    }

    pub fn ban_user(&self, user_id: &str) -> Result<()> {
        let path = format!("/users/{}/ban", segment(user_id));
        self.required(&Method::POST, &path, None).map(|_| ())
    }

    pub fn create_membership(&self, org_id: &str, user_id: &str, role: &str) -> Result<()> {
        if self.membership(org_id, user_id)?.is_none() {
            let body = json!({"user_id": user_id, "role": role});
            let path = format!("/organizations/{}/memberships", segment(org_id));
            self.required(&Method::POST, &path, Some(&body))?;
        }
        Ok(())
    }
}

impl StaffImport for ClerkApi {
    fn create_user(&self, payload: &Value) -> Result<String> {
        self.create_user(payload)
    }

    fn user(&self, subject: &str) -> Result<Value> {
        IdentityProvider::user(self, subject)
    }

    fn ensure_organisation(&self, request: &NewOrganisation) -> Result<String> {
        IdentityProvider::ensure_organisation(self, request)
    }

    fn ban_user(&self, subject: &str) -> Result<()> {
        self.ban_user(subject)
    }

    fn create_membership(&self, org_id: &str, subject: &str, role: &str) -> Result<()> {
        self.create_membership(org_id, subject, role)
    }
}

fn request_failed() -> Error {
    Error::external("Clerk request failed; retry safely")
}

/// A Clerk ID as one path segment.
fn segment(id: &str) -> String {
    percent_encode(id, "")
}

fn member_subject(member: &Value) -> Option<&str> {
    member.get("public_user_data")?.get("user_id")?.as_str()
}

fn record_id(record: &Value) -> Result<String> {
    record
        .get("id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| Error::external("Clerk returned an invalid response"))
}

fn profile_active(profile: Option<Value>, subject: &str) -> Result<bool> {
    let Some(profile) = profile else {
        return Ok(false);
    };
    if profile["id"] != subject {
        return Err(Error::external("Clerk returned an invalid user"));
    }
    let invalid_status = || Error::external("Clerk returned an invalid user status");
    for (name, default) in [
        ("banned", None),
        ("locked", None),
        ("deprovisioned", Some(false)),
    ] {
        let blocked = match profile.get(name) {
            None => default,
            Some(value) => value.as_bool(),
        };
        if blocked.ok_or_else(invalid_status)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn membership_active(members: Option<Value>, subject: &str) -> Result<bool> {
    let members = match members {
        None => return Ok(false),
        Some(Value::Object(mut body)) => body.remove("data"),
        body => body,
    };
    let Some(Value::Array(members)) = members else {
        return Err(Error::external("Clerk returned an invalid membership list"));
    };
    Ok(members
        .iter()
        .any(|member| member_subject(member) == Some(subject)))
}

impl IdentityProvider for ClerkApi {
    fn session_active(&self, session_id: &str) -> Result<bool> {
        let path = format!("/sessions/{}", segment(session_id));
        let session = self
            .request(&Method::GET, &path, None, &[])?
            .unwrap_or_default();
        Ok(session["id"] == session_id && session["status"] == "active")
    }

    fn revoke_session(&self, session_id: &str) -> Result<()> {
        let path = format!("/sessions/{}/revoke", segment(session_id));
        self.request(&Method::POST, &path, None, &[]).map(|_| ())
    }

    fn user(&self, subject: &str) -> Result<Value> {
        self.required(&Method::GET, &format!("/users/{}", segment(subject)), None)
    }

    fn staff_access_active(&self, subject: &str, organisation: &str) -> Result<bool> {
        let path = format!("/users/{}", segment(subject));
        if !profile_active(self.request(&Method::GET, &path, None, &[])?, subject)? {
            return Ok(false);
        }
        let path = format!("/organizations/{}/memberships", segment(organisation));
        let query = [("user_id", subject.to_owned()), ("limit", "1".to_owned())];
        membership_active(self.request(&Method::GET, &path, None, &query)?, subject)
    }

    fn mcp_staff_access_active<'a>(
        &'a self,
        subject: &'a str,
        organisation: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<bool>> + Send + 'a>> {
        Box::pin(async move {
            let _slot = self.mcp_slots.try_acquire().map_err(|_| {
                tracing::warn!(stage = "mcp_authentication", category = "provider_busy");
                request_failed()
            })?;
            let path = format!("/users/{}", segment(subject));
            if !profile_active(self.mcp_get(&path, &[]).await?, subject)? {
                return Ok(false);
            }
            let path = format!("/organizations/{}/memberships", segment(organisation));
            let query = [("user_id", subject), ("limit", "1")];
            membership_active(self.mcp_get(&path, &query).await?, subject)
        })
    }

    fn organisation(&self, org_id: &str) -> Result<Option<Value>> {
        self.request(
            &Method::GET,
            &format!("/organizations/{}", segment(org_id)),
            None,
            &[],
        )
    }

    fn ensure_organisation(&self, request: &NewOrganisation) -> Result<String> {
        let marker = json!({
            "firstout_provisioning_id": request.operation_id,
            "firstout_owner_subject": request.created_by,
        });
        let Some(existing) = self.organisation(&request.slug)? else {
            let body = json!({
                "name": request.name,
                "slug": request.slug,
                "created_by": request.created_by,
                "max_allowed_memberships": request.max_members,
                "private_metadata": marker,
            });
            return record_id(&self.required(&Method::POST, "/organizations", Some(&body))?);
        };
        if existing["private_metadata"] != marker {
            return Err(Error::conflict("Business URL is already in use"));
        }
        let id = record_id(&existing)?;
        if existing["max_allowed_memberships"] != request.max_members {
            let body = json!({"max_allowed_memberships": request.max_members});
            self.required(
                &Method::PATCH,
                &format!("/organizations/{}", segment(&id)),
                Some(&body),
            )?;
        }
        Ok(id)
    }

    fn memberships_for_user(&self, subject: &str) -> Result<Vec<Value>> {
        self.list(
            &format!("/users/{}/organization_memberships", segment(subject)),
            None,
        )
    }

    fn membership(&self, org_id: &str, subject: &str) -> Result<Option<Value>> {
        let members = self.members(org_id)?;
        Ok(members
            .into_iter()
            .find(|member| member_subject(member) == Some(subject)))
    }

    fn members(&self, org_id: &str) -> Result<Vec<Value>> {
        self.list(
            &format!("/organizations/{}/memberships", segment(org_id)),
            None,
        )
    }

    fn invitations(&self, org_id: &str) -> Result<Vec<Value>> {
        let path = format!("/organizations/{}/invitations", segment(org_id));
        self.list(&path, Some(("status", "pending")))
    }

    fn invite(&self, org_id: &str, email: &str, invitation_id: Uuid) -> Result<Value> {
        // An earlier attempt may have been accepted although its answer was lost.
        let marker = json!(invitation_id);
        let sent = self.invitations(org_id)?;
        let earlier = sent
            .into_iter()
            .find(|invite| invite["public_metadata"]["firstout_invitation_id"] == marker);
        if let Some(invite) = earlier {
            return Ok(invite);
        }
        let body = json!({
            "email_address": email,
            "role": "org:member",
            "redirect_url": self.sign_up_url,
            "public_metadata": {"firstout_invitation_id": marker},
        });
        let path = format!("/organizations/{}/invitations", segment(org_id));
        self.required(&Method::POST, &path, Some(&body))
    }

    fn revoke_invitation(&self, org_id: &str, invitation_id: &str) -> Result<()> {
        let path = format!(
            "/organizations/{}/invitations/{}/revoke",
            segment(org_id),
            segment(invitation_id)
        );
        self.required(&Method::POST, &path, Some(&json!({})))
            .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io::{Read, Write},
        net::TcpListener,
    };

    use jsonwebtoken::{EncodingKey, Header, encode};

    use super::*;

    fn token_with_key(key_id: &str) -> String {
        let mut header = Header::new(Algorithm::HS256);
        header.kid = Some(key_id.to_owned());
        encode(&header, &json!({}), &EncodingKey::from_secret(b"x")).unwrap()
    }

    /// Answers one request with this key set and is gone afterwards.
    fn serve_once(body: &'static str) -> String {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/jwks.json", server.local_addr().unwrap());
        thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            let _ = stream.read(&mut [0; 2048]);
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        });
        address
    }

    /// PyJWT keeps a key it has used for as long as the process lives.
    #[test]
    fn a_known_key_outlives_a_clerk_outage() {
        let address = serve_once(
            r#"{"keys": [{"kty": "RSA", "kid": "known", "use": "sig", "n": "AQAB", "e": "AQAB"}]}"#,
        );
        let sessions = ClerkSessions::new(&Config::default(), KeySource::Jwks(address));
        assert!(sessions.key(&token_with_key("known")).is_some());

        let expired = Instant::now().checked_sub(KEY_LIFETIME * 2).unwrap();
        sessions.keys.lock().unwrap().as_mut().unwrap().0 = expired;
        assert!(sessions.key(&token_with_key("unknown")).is_none());
        assert!(sessions.key(&token_with_key("known")).is_some());
        // Not asked again at once: each attempt can take five seconds.
        assert!(sessions.known_key("known").is_some());
        assert!(sessions.key(&token_with_key("unknown")).is_none());
    }

    #[test]
    fn an_empty_key_set_does_not_replace_known_keys() {
        let sessions = ClerkSessions::new(
            &Config::default(),
            KeySource::Jwks(serve_once(r#"{"keys": []}"#)),
        );
        let key = DecodingKey::from_secret(b"x");
        let known = HashMap::from([("known".to_owned(), key)]);
        *sessions.keys.lock().unwrap() = Some((Instant::now(), known));
        assert!(sessions.key(&token_with_key("unknown")).is_none());
        assert!(sessions.key(&token_with_key("known")).is_some());
    }
}
