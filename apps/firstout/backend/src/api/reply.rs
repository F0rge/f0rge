//! Responses: JSON bodies, and errors in the Python API's wire format.

use actix_web::{HttpResponse, ResponseError, http::StatusCode};
use serde::Serialize;
use serde_json::json;

use crate::{
    diagnostics::internal_failure_class,
    domain::error::{Error, Issue, Kind},
};

/// What a handler returns.
pub type Reply = Result<HttpResponse, Error>;

pub fn ok(body: impl Serialize) -> Reply {
    Ok(HttpResponse::Ok().json(body))
}

pub fn created(body: impl Serialize) -> Reply {
    Ok(HttpResponse::Created().json(body))
}

pub fn no_content() -> Reply {
    Ok(HttpResponse::NoContent().finish())
}

pub fn pdf(file: Vec<u8>) -> Reply {
    Ok(HttpResponse::Ok()
        .content_type("application/pdf")
        .body(file))
}

/// The keys a refused caller lacked. An extension, so tests can read it and it never
/// leaves the process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequiredPermissions(pub &'static [&'static str]);

fn status(kind: Kind) -> StatusCode {
    match kind {
        Kind::Validation => StatusCode::BAD_REQUEST,
        Kind::Unauthorized => StatusCode::UNAUTHORIZED,
        Kind::Forbidden => StatusCode::FORBIDDEN,
        Kind::NotFound => StatusCode::NOT_FOUND,
        Kind::Conflict => StatusCode::CONFLICT,
        Kind::Gone => StatusCode::GONE,
        Kind::PreconditionRequired => StatusCode::PRECONDITION_REQUIRED,
        Kind::RateLimited => StatusCode::TOO_MANY_REQUESTS,
        Kind::ExternalService => StatusCode::BAD_GATEWAY,
        Kind::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
    }
}

impl ResponseError for Error {
    fn status_code(&self) -> StatusCode {
        match self {
            Self::Refused(refusal) => status(refusal.kind),
            Self::Invalid(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Self::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    fn error_response(&self) -> HttpResponse {
        let mut answer = HttpResponse::build(self.status_code());
        match self {
            Self::Refused(refusal) => {
                for (name, value) in &refusal.headers {
                    answer.insert_header((*name, value.as_str()));
                }
                let mut answer = answer.json(json!({"detail": refusal.detail}));
                if !refusal.required_permissions.is_empty() {
                    answer
                        .extensions_mut()
                        .insert(RequiredPermissions(refusal.required_permissions));
                }
                answer
            }
            Self::Invalid(issues) => {
                #[derive(Serialize)]
                struct InvalidDetail<'a> {
                    detail: &'a [Issue],
                }
                // Serializing directly preserves exact JSON numbers in input echoes.
                answer.json(InvalidDetail { detail: issues })
            }
            Self::Internal(cause) => {
                tracing::error!(
                    error_class = &*internal_failure_class(cause.as_ref()),
                    "unhandled error"
                );
                answer
                    .content_type("text/plain; charset=utf-8")
                    .body("Internal Server Error")
            }
        }
    }
}
