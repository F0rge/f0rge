//! Who may call a route. Every handler starts with one of these extractors and does its
//! work through `run`, on a blocking thread and in one transaction.
//!
//! Order, as in FastAPI: credentials, membership, permission, then input validation, then
//! the use case. Extraction never fails, so a malformed JSON body is refused first.

use std::future::{Ready, ready};

use actix_web::{
    FromRequest, HttpMessage, HttpRequest,
    dev::Payload,
    http::header::{AUTHORIZATION, HOST},
    web,
};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use uuid::Uuid;

use super::extract::{Input, validate};
use crate::{
    application::{Isolation, Tx, portal_identity, staff_access},
    config::Config,
    domain::{
        error::{Error, Result},
        identity::{
            ClerkSession, McpActor, PortalPrincipal, STAFF_TAB_HEADER, SessionNeeds, StaffIdentity,
            constant_time_eq, hex, tenant_slug_from_host,
        },
        permissions::Require,
        text::is_space,
    },
    state::AppState,
};

/// A signed-in colleague, or the MCP server acting for one.
pub struct Staff {
    state: AppState,
    caller: Result<Caller>,
    isolation: Isolation,
}

enum Caller {
    Clerk {
        token: String,
        host_slug: Option<String>,
        /// The raw `X-Firstout-Tab` header.
        tab: Option<String>,
    },
    Mcp(McpActor),
}

impl Staff {
    /// Reads from one consistent view of the database, Python's `request_read_snapshot`.
    #[must_use]
    pub fn snapshot(mut self) -> Self {
        self.isolation = Isolation::RepeatableRead;
        self
    }

    /// Authorises the caller, validates `input` and runs the use case, all in one
    /// transaction that commits when `work` returns `Ok`.
    pub async fn run<I: Input, T: Send + 'static>(
        self,
        require: Require,
        input: I,
        work: impl FnOnce(&mut Tx<'_>, I::Out) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        blocking(move || {
            let credential = self.caller?.verify(&self.state)?;
            self.state.tx_with(self.isolation, None, |tx| {
                staff_access::enter(tx, &credential)?;
                staff_access::require(tx, require)?;
                let input = validate(input)?;
                work(tx, input)
            })
        })
        .await
    }

    /// The final photo write runs after decoding. The domain lock also orders this write
    /// with staff and role changes. Refresh authority after any wait for those locks.
    pub(super) async fn run_photo_write<L: Send + 'static, T: Send + 'static>(
        self,
        require: Require,
        lock: impl FnOnce(&mut Tx<'_>) -> Result<L> + Send + 'static,
        write: impl FnOnce(&mut Tx<'_>, L) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        blocking(move || self.write_photo(require, lock, write)).await
    }

    /// Blocking version for a staged logo, where the storage write, transactions and cleanup
    /// must finish together even if the request future is cancelled.
    pub(super) fn write_photo<L, T>(
        self,
        require: Require,
        lock: impl FnOnce(&mut Tx<'_>) -> Result<L>,
        write: impl FnOnce(&mut Tx<'_>, L) -> Result<T>,
    ) -> Result<T> {
        let credential = self.caller?.verify(&self.state)?;
        self.state.tx(None, |tx| {
            let staff = staff_access::enter(tx, &credential)?;
            staff_access::require(tx, require)?;
            let target = lock(tx)?;
            staff_access::lock_photo_writer(tx, &staff)?;
            staff_access::enter(tx, &credential)?;
            staff_access::require(tx, require)?;
            write(tx, target)
        })
    }

    /// Like `run`, for the few use cases that commit more than once or call another service
    /// between transactions. Authorisation commits first; `work` opens its own transactions.
    pub async fn run_steps<I: Input, T: Send + 'static>(
        self,
        require: Require,
        input: I,
        work: impl FnOnce(&StaffSteps, I::Out) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        blocking(move || {
            let credential = self.caller?.verify(&self.state)?;
            let (staff, input) = self.state.tx_with(self.isolation, None, |tx| {
                let staff = staff_access::enter(tx, &credential)?;
                staff_access::require(tx, require)?;
                Ok((staff, validate(input)?))
            })?;
            let steps = StaffSteps {
                state: self.state,
                staff,
            };
            work(&steps, input)
        })
        .await
    }

    /// Only for the tab routes themselves: a verified session whose tab is not yet checked.
    pub(super) async fn with_unclaimed_tab<I: Input, T: Send + 'static>(
        self,
        input: I,
        work: impl FnOnce(&AppState, &staff_access::VerifiedStaffSession, I::Out) -> Result<T>
        + Send
        + 'static,
    ) -> Result<T> {
        blocking(move || {
            let credential = self.caller?.verify(&self.state)?;
            let session = self
                .state
                .tx(None, |tx| staff_access::verify_session(tx, &credential))?;
            let input = session.require_credential().and_then(|_| validate(input))?;
            work(&self.state, &session, input)
        })
        .await
    }
}

impl Caller {
    /// Checks the token. Fetching Clerk's keys can block, so this runs off the event loop.
    fn verify(self, state: &AppState) -> Result<staff_access::Credential> {
        match self {
            Self::Mcp(actor) => Ok(staff_access::Credential::Mcp(actor)),
            Self::Clerk {
                token,
                host_slug,
                tab,
            } => Ok(staff_access::Credential::Clerk {
                session: state
                    .ports()
                    .sessions
                    .verify(&token, SessionNeeds::Organisation)?,
                host_slug,
                tab,
            }),
        }
    }
}

/// Several transactions as one authorised colleague.
pub struct StaffSteps {
    state: AppState,
    staff: StaffIdentity,
}

impl StaffSteps {
    /// One transaction, committed on `Ok`, with the tenant and colleague set.
    pub fn tx<T>(&self, work: impl FnOnce(&mut Tx<'_>) -> Result<T>) -> Result<T> {
        self.state.tx(None, |tx| {
            tx.enter_staff(self.staff.clone())?;
            work(tx)
        })
    }

    pub fn state(&self) -> &AppState {
        &self.state
    }
}

impl FromRequest for Staff {
    type Error = Error;
    type Future = Ready<Result<Self>>;

    fn from_request(req: &HttpRequest, _: &mut Payload) -> Self::Future {
        ready(app_state(req).map(|state| Self {
            caller: staff_caller(req, state.config()),
            state,
            isolation: Isolation::ReadCommitted,
        }))
    }
}

fn staff_caller(req: &HttpRequest, config: &Config) -> Result<Caller> {
    if let Some(actor) = req.extensions().get::<McpActor>() {
        // Two identities on one request is a caller bug; refuse instead of choosing.
        // There is no external host to compare, so the host check does not apply.
        if req.headers().contains_key(AUTHORIZATION) {
            return Err(Error::unauthorized("Invalid session"));
        }
        return Ok(Caller::Mcp(actor.clone()));
    }
    let token =
        bearer_token(req).ok_or_else(|| Error::unauthorized("A Clerk sign-in is required"))?;
    Ok(Caller::Clerk {
        token,
        host_slug: request_tenant_slug(req, config)?,
        tab: header(req, STAFF_TAB_HEADER),
    })
}

/// A trade customer with approved access to one business.
pub struct Portal {
    state: AppState,
    caller: Result<(String, Option<String>)>,
    access_id: Option<String>,
}

impl Portal {
    pub async fn run<I: Input, T: Send + 'static>(
        self,
        input: I,
        work: impl FnOnce(&mut Tx<'_>, I::Out) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        blocking(move || {
            let (token, host_slug) = self.caller?;
            let session = self
                .state
                .ports()
                .sessions
                .verify(&token, SessionNeeds::ActiveSession)?;
            let access_id = validate(AccessHeader(self.access_id))?
                .ok_or_else(|| Error::unauthorized("Select approved customer access"))?;
            self.state.tx(None, |tx| {
                let principal: PortalPrincipal =
                    portal_identity::authorize(tx, &session, access_id, host_slug.as_deref())?;
                tx.enter_portal(principal)?;
                let input = validate(input)?;
                work(tx, input)
            })
        })
        .await
    }
}

impl FromRequest for Portal {
    type Error = Error;
    type Future = Ready<Result<Self>>;

    fn from_request(req: &HttpRequest, _: &mut Payload) -> Self::Future {
        ready(app_state(req).map(|state| {
            let caller = bearer_token(req)
                .ok_or_else(|| Error::unauthorized("A Clerk customer sign-in is required"))
                .and_then(|token| Ok((token, request_tenant_slug(req, state.config())?)));
            Self {
                caller,
                access_id: header(req, "X-Firstout-Portal-Access"),
                state,
            }
        }))
    }
}

/// `X-Firstout-Portal-Access` as an optional UUID.
struct AccessHeader(Option<String>);

impl Input for AccessHeader {
    type Out = Option<Uuid>;

    fn read(self, reader: &mut super::input::Reader) -> Option<Option<Uuid>> {
        use super::input::FromInput;
        let value = self.0.map_or(serde_json::Value::Null, Into::into);
        reader.within("header", |reader| {
            reader.within("X-Firstout-Portal-Access", |reader| {
                Option::<Uuid>::read(&value, reader, &Ok)
            })
        })
    }
}

/// A verified Clerk account, before any business is chosen: onboarding and the trade
/// portal's list of businesses.
pub struct Account {
    state: AppState,
    caller: Result<String>,
    host_slug: Result<Option<String>>,
}

impl Account {
    /// Refuses a tenant's own host: onboarding belongs to the main application.
    #[must_use]
    pub fn on_main_host(mut self) -> Self {
        let main_only = self.host_slug.as_ref().is_ok_and(Option::is_none);
        if !main_only {
            let refusal = match std::mem::replace(&mut self.host_slug, Ok(None)) {
                Err(refusal) => refusal,
                Ok(_) => Error::unauthorized(
                    "Open the main application to create or join an organisation",
                ),
            };
            self.caller = Err(refusal);
        }
        self
    }

    /// `work` opens its own transactions with `state.tx(...)`; no business is set.
    pub async fn run<I: Input, T: Send + 'static>(
        self,
        input: I,
        work: impl FnOnce(&AppState, &ClerkSession, I::Out) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        blocking(move || {
            let session = self
                .state
                .ports()
                .sessions
                .verify(&self.caller?, SessionNeeds::ActiveSession)?;
            work(&self.state, &session, validate(input)?)
        })
        .await
    }
}

impl FromRequest for Account {
    type Error = Error;
    type Future = Ready<Result<Self>>;

    fn from_request(req: &HttpRequest, _: &mut Payload) -> Self::Future {
        ready(app_state(req).map(|state| Self {
            caller:
                bearer_token(req).ok_or_else(|| Error::unauthorized("A Clerk sign-in is required")),
            host_slug: request_tenant_slug(req, state.config()),
            state,
        }))
    }
}

/// No Clerk session: public routes, webhooks and machine clients, which check their own
/// token inside `work`.
pub struct Public {
    state: AppState,
}

impl Public {
    pub async fn run<I: Input, T: Send + 'static>(
        self,
        input: I,
        work: impl FnOnce(&AppState, I::Out) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        blocking(move || work(&self.state, validate(input)?)).await
    }
}

impl FromRequest for Public {
    type Error = Error;
    type Future = Ready<Result<Self>>;

    fn from_request(req: &HttpRequest, _: &mut Payload) -> Self::Future {
        ready(app_state(req).map(|state| Self { state }))
    }
}

pub(super) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    web::block(work).await.map_err(Error::internal)?
}

pub(super) fn app_state(req: &HttpRequest) -> Result<AppState> {
    req.app_data::<web::Data<AppState>>()
        .map(|state| state.get_ref().clone())
        .ok_or_else(|| Error::internal("the application has no state"))
}

pub fn header(req: &HttpRequest, name: &str) -> Option<String> {
    let value = req.headers().get(name)?;
    Some(String::from_utf8_lossy(value.as_bytes()).into_owned())
}

/// `Bearer <token>` with exactly one space and no blank in the token.
pub fn bearer_token(req: &HttpRequest) -> Option<String> {
    let value = header(req, AUTHORIZATION.as_str())?;
    let (scheme, token) = value.split_once(' ')?;
    let valid =
        scheme.eq_ignore_ascii_case("bearer") && !token.is_empty() && !token.contains(is_space);
    valid.then(|| token.to_owned())
}

/// The tenant the request's host names. A consistency check, never authentication.
pub fn request_tenant_slug(req: &HttpRequest, config: &Config) -> Result<Option<String>> {
    let allow_local = !config.cookie_secure;
    let host = header(req, HOST.as_str())
        .unwrap_or_else(|| req.uri().host().unwrap_or_default().to_owned());
    let mut slug = tenant_slug_from_host(&host, allow_local)?;
    let forwarded = header(req, "x-firstout-frontend-host");
    match &forwarded {
        Some(forwarded) if !config.frontend_proxy_secret.is_empty() => {
            let supplied = header(req, "x-firstout-proxy-signature").unwrap_or_default();
            let mut mac = Hmac::<Sha256>::new_from_slice(config.frontend_proxy_secret.as_bytes())
                .map_err(Error::internal)?;
            mac.update(forwarded.as_bytes());
            if !constant_time_eq(&supplied, &hex(&mac.finalize().into_bytes())) {
                return Err(Error::validation("Untrusted frontend host"));
            }
            slug = tenant_slug_from_host(forwarded, allow_local)?;
        }
        Some(_) if config.is_enforced() => {
            return Err(Error::validation("Untrusted frontend host"));
        }
        None if header(req, "x-forwarded-host").is_some_and(|value| !value.is_empty()) => {
            return Err(Error::validation("Untrusted forwarded host"));
        }
        // Without a secret the legacy Next header is ignored, never used to select a tenant.
        _ => {}
    }
    if !config.is_enforced() && slug.is_some() {
        return Err(Error::forbidden("Tenant hosts require enforced tenancy"));
    }
    Ok(slug)
}

#[cfg(test)]
mod tests {
    use actix_web::test::TestRequest;

    use super::*;
    use crate::config::TenantIsolation;

    fn request(host: &str, headers: &[(&str, &str)]) -> HttpRequest {
        let mut request = TestRequest::default().insert_header(("host", host));
        for (name, value) in headers {
            request = request.insert_header((*name, *value));
        }
        request.to_http_request()
    }

    fn single_home(secret: &str) -> Config {
        Config {
            frontend_proxy_secret: secret.into(),
            cookie_secure: true,
            ..Config::default()
        }
    }

    const API: &str = "api.firstout.co.za";

    #[test]
    fn compatibility_ignores_unsigned_frontend_host() {
        let config = single_home("");
        for forwarded in ["firstout.co.za", "attacker.app.firstout.co.za"] {
            let request = request(API, &[("x-firstout-frontend-host", forwarded)]);
            assert_eq!(request_tenant_slug(&request, &config).unwrap(), None);
        }
        assert!(
            request_tenant_slug(&request("attacker.app.firstout.co.za", &[]), &config).is_err()
        );
    }

    #[test]
    fn proxy_secret_set_never_accepts_unsigned_header() {
        let request = request(API, &[("x-firstout-frontend-host", "firstout.co.za")]);
        assert!(request_tenant_slug(&request, &single_home("synthetic")).is_err());
    }

    #[test]
    fn proxy_host_secret() {
        let config = Config {
            tenant_isolation_mode: TenantIsolation::Enforced,
            frontend_proxy_secret: "synthetic-proxy".into(),
            ..Config::default()
        };
        let host = "firstout.app.firstout.co.za";
        let unsigned = request(API, &[("x-firstout-frontend-host", host)]);
        assert!(request_tenant_slug(&unsigned, &config).is_err());
        let mut mac = Hmac::<Sha256>::new_from_slice(b"synthetic-proxy").unwrap();
        mac.update(host.as_bytes());
        let signature = hex(&mac.finalize().into_bytes());
        let signed = request(
            API,
            &[
                ("x-firstout-frontend-host", host),
                ("x-firstout-proxy-signature", &signature),
            ],
        );
        assert_eq!(
            request_tenant_slug(&signed, &config).unwrap().as_deref(),
            Some("firstout")
        );
    }
}
