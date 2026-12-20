//! The one error type every layer returns. `api::reply` turns it into the HTTP answer.

use serde::Serialize;
use serde_json::{Value, json, value::RawValue};

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(thiserror::Error)]
pub enum Error {
    /// A refusal the caller may read: `{"detail": ...}` with the status of its kind.
    #[error("{0}")]
    Refused(Box<Refusal>),
    /// Input that does not fit the request schema: FastAPI's 422 list.
    #[error("{} invalid input value(s)", .0.len())]
    Invalid(Vec<Issue>),
    /// Anything else. Keep the typed cause for internal handling.
    #[error(transparent)]
    Internal(Box<dyn std::error::Error + Send + Sync>),
}

// Actix's error logger uses Debug. Leave untrusted input and driver details out
// of that representation, while retaining the cause for typed recovery.
impl std::fmt::Debug for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused(refusal) => f.debug_tuple("Refused").field(&refusal.kind).finish(),
            Self::Invalid(issues) => f
                .debug_struct("Invalid")
                .field("count", &issues.len())
                .finish(),
            Self::Internal(_) => f.write_str("Internal(..)"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// 400, Python's `f0rge_core.ValidationError`.
    Validation,
    Unauthorized,
    Forbidden,
    NotFound,
    Conflict,
    Gone,
    /// 428
    PreconditionRequired,
    /// 429
    RateLimited,
    /// 502, Python's `ExternalServiceError`.
    ExternalService,
    /// 503
    Unavailable,
}

#[derive(Debug, Clone)]
pub struct Refusal {
    pub kind: Kind,
    /// A sentence, or `{"code", "message", ...}` for a coded refusal.
    pub detail: Value,
    pub headers: Vec<(&'static str, String)>,
    /// The keys of which the caller needed one. Set by the permission check only.
    pub required_permissions: &'static [&'static str],
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.detail {
            Value::String(text) => f.write_str(text),
            other => write!(f, "{other}"),
        }
    }
}

impl Error {
    pub fn refused(kind: Kind, detail: impl Into<Value>) -> Self {
        Self::Refused(Box::new(Refusal {
            kind,
            detail: detail.into(),
            headers: Vec::new(),
            required_permissions: &[],
        }))
    }

    pub fn validation(detail: impl Into<Value>) -> Self {
        Self::refused(Kind::Validation, detail)
    }

    pub fn unauthorized(detail: impl Into<Value>) -> Self {
        Self::refused(Kind::Unauthorized, detail)
    }

    pub fn forbidden(detail: impl Into<Value>) -> Self {
        Self::refused(Kind::Forbidden, detail)
    }

    pub fn not_found(detail: impl Into<Value>) -> Self {
        Self::refused(Kind::NotFound, detail)
    }

    pub fn conflict(detail: impl Into<Value>) -> Self {
        Self::refused(Kind::Conflict, detail)
    }

    /// A 409 whose detail is `{"code", "message"}`, for example `till_price_conflict`.
    pub fn coded_conflict(code: &str, message: impl Into<String>) -> Self {
        Self::conflict(json!({"code": code, "message": message.into()}))
    }

    pub fn external(detail: impl Into<Value>) -> Self {
        Self::refused(Kind::ExternalService, detail)
    }

    pub fn unavailable(detail: impl Into<Value>) -> Self {
        Self::refused(Kind::Unavailable, detail)
    }

    pub fn rate_limited() -> Self {
        Self::refused(Kind::RateLimited, "Too many attempts. Try again later.")
    }

    pub fn internal(cause: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> Self {
        Self::Internal(cause.into())
    }

    /// `None` for validation lists and internal errors.
    pub fn kind(&self) -> Option<Kind> {
        match self {
            Self::Refused(refusal) => Some(refusal.kind),
            _ => None,
        }
    }

    pub fn is(&self, kind: Kind) -> bool {
        self.kind() == Some(kind)
    }

    /// A 422 for named body fields, raised by a business rule: Python's `field_errors`.
    /// `rows.0.supplier_id` points at the first row's field.
    pub fn fields<'a>(errors: impl IntoIterator<Item = (&'a str, String)>) -> Self {
        Self::Invalid(
            errors
                .into_iter()
                .map(|(field, message)| Issue {
                    kind: "value_error".into(),
                    loc: std::iter::once(Value::from("body"))
                        .chain(field.split('.').map(|part| match part.parse::<u64>() {
                            Ok(index) => index.into(),
                            Err(_) => part.into(),
                        }))
                        .collect(),
                    msg: message,
                    input: Value::Null.into(),
                    ctx: None,
                })
                .collect(),
        )
    }

    pub fn with_header(mut self, name: &'static str, value: impl Into<String>) -> Self {
        if let Self::Refused(refusal) = &mut self {
            refusal.headers.push((name, value.into()));
        }
        self
    }
}

/// `Option::ok_or_else` for "X not found", Python's `found(record, message)`.
pub trait Found<T> {
    fn found(self, message: &str) -> Result<T>;
}

impl<T> Found<T> for Option<T> {
    fn found(self, message: &str) -> Result<T> {
        self.ok_or_else(|| Error::not_found(message))
    }
}

/// One entry of the 422 list, in Pydantic's shape.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Issue {
    #[serde(rename = "type")]
    pub kind: String,
    pub loc: Vec<Value>,
    pub msg: String,
    pub input: IssueInput,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ctx: Option<Value>,
}

/// JSON errors normally echo a decoded value. An integer outside serde_json's
/// native integer width carries an exact JSON token, including inside a container.
#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum IssueInput {
    Decoded(Value),
    Exact(Box<RawValue>),
}

impl From<Value> for IssueInput {
    fn from(value: Value) -> Self {
        Self::Decoded(value)
    }
}

impl PartialEq for IssueInput {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Decoded(a), Self::Decoded(b)) => a == b,
            (Self::Exact(a), Self::Exact(b)) => a.get() == b.get(),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn field_errors_point_into_rows() {
        let Error::Invalid(issues) = Error::fields([("rows.0.supplier_id", "Unknown".to_owned())])
        else {
            panic!("expected a 422");
        };
        assert_eq!(
            serde_json::to_value(&issues[0]).unwrap(),
            json!({"type": "value_error", "loc": ["body", "rows", 0, "supplier_id"], "msg": "Unknown", "input": null})
        );
    }
}
