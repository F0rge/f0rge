//! Staff management of the personal credentials used by the MCP transport.

use actix_web::{HttpResponse, delete, get, http::header, post};
use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::{Value, json};
use utoipa::{
    ToSchema,
    openapi::{ObjectBuilder, Schema, Type},
};
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Json, Path},
    input::{Fault, FromInput, Reader, SchemaRef, StrictInt, ge, max_length, min_length, strip},
    reply::{Reply, no_content, ok},
    session::Staff,
};
use crate::{
    application::mcp_tokens::{self, Issued},
    domain::{
        mcp_tokens::{Activity, Token, TokenStatus},
        permissions::Require,
        time::UtcTimestamp,
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_tokens)
        .service(create_token)
        .service(rotate_token)
        .service(revoke_token);
}

#[derive(Debug)]
pub struct Expiry(i64);

impl FromInput for Expiry {
    type Inner = Self;

    fn schema_ref() -> SchemaRef {
        ObjectBuilder::new()
            .schema_type(Type::Integer)
            .enum_values(Some([7, 30, 90]))
            .into()
    }

    fn read(
        value: &Value,
        reader: &mut Reader,
        rule: &dyn Fn(Self) -> Result<Self, Fault>,
    ) -> Option<Self> {
        let expiry = [7, 30, 90]
            .into_iter()
            .find(|days| value.as_f64() == Some(f64::from(*days)))
            .map(|days| Self(i64::from(days)));
        let expiry = expiry.ok_or_else(|| {
            Fault::new("literal_error", "Input should be 7, 30 or 90")
                .with(json!({"expected": "7, 30 or 90"}))
        });
        match expiry.and_then(rule) {
            Ok(expiry) => Some(expiry),
            Err(fault) => {
                reader.refuse(value, fault);
                None
            }
        }
    }
}

input! {
    #[derive(Debug)]
    pub struct McpTokenCreate {
        pub name: String, [strip(), min_length(1), max_length(80)];
        pub expires_in_days: Expiry;
    }
    strict
}

input! {
    #[derive(Debug)]
    pub struct McpTokenRotate {
        pub version: StrictInt, [ge(1)];
    }
    strict
}

#[derive(Serialize, ToSchema)]
pub struct McpTokenResponse {
    id: Uuid,
    name: String,
    suffix: String,
    expires_at: UtcTimestamp,
    last_used_at: Option<UtcTimestamp>,
    #[schema(inline)]
    status: TokenStatus,
    version: i32,
}

impl McpTokenResponse {
    fn from_token(token: Token, now: DateTime<Utc>) -> Self {
        let status = token.status(now);
        Self {
            id: token.id,
            name: token.name,
            suffix: token.suffix,
            expires_at: UtcTimestamp(token.expires_at),
            last_used_at: token.last_used_at.map(UtcTimestamp),
            status,
            version: token.version,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct McpTokenIssued {
    token: McpTokenResponse,
    secret: String,
}

impl From<Issued> for McpTokenIssued {
    fn from(issued: Issued) -> Self {
        Self {
            token: McpTokenResponse::from_token(issued.token, issued.now),
            secret: issued.secret,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct McpTokenActivityResponse {
    id: Uuid,
    #[schema(schema_with = action_schema)]
    action: String,
    action_name: Option<String>,
    operation_id: Option<Uuid>,
    #[schema(schema_with = source_schema)]
    source: String,
    token_name: String,
    #[schema(schema_with = result_schema)]
    result: String,
    occurred_at: UtcTimestamp,
}

fn action_schema() -> Schema {
    enum_schema([
        "generated",
        "rotated",
        "revoked",
        "catalogue_searched",
        "actions_found",
        "action_read",
        "write_requested",
        "write_replayed",
        "write_confirmed",
    ])
}

fn source_schema() -> Schema {
    enum_schema(["firstout", "mcp"])
}

fn result_schema() -> Schema {
    enum_schema(["success", "denied", "failed", "started", "unknown"])
}

fn enum_schema<const N: usize>(values: [&str; N]) -> Schema {
    ObjectBuilder::new()
        .schema_type(Type::String)
        .enum_values(Some(values))
        .build()
        .into()
}

impl From<Activity> for McpTokenActivityResponse {
    fn from(row: Activity) -> Self {
        Self {
            id: row.id,
            action: row.action,
            action_name: row.action_name,
            operation_id: row.operation_id,
            source: row.source,
            token_name: row.token_name,
            result: row.result,
            occurred_at: UtcTimestamp(row.occurred_at),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct McpAccessResponse {
    endpoint: String,
    tokens: Vec<McpTokenResponse>,
    activity: Vec<McpTokenActivityResponse>,
}

#[utoipa::path(tag = "mcp-tokens", responses((status = 200, body = McpAccessResponse)))]
#[get("/api/v1/mcp-tokens")]
async fn list_tokens(staff: Staff) -> Reply {
    let access = staff
        .run(Require::STAFF, (), |tx, ()| mcp_tokens::list(tx))
        .await?;
    ok(McpAccessResponse {
        endpoint: access.endpoint,
        tokens: access
            .tokens
            .into_iter()
            .map(|token| McpTokenResponse::from_token(token, access.now))
            .collect(),
        activity: access
            .activity
            .into_iter()
            .map(McpTokenActivityResponse::from)
            .collect(),
    })
}

#[utoipa::path(tag = "mcp-tokens", responses((status = 201, body = McpTokenIssued)))]
#[post("/api/v1/mcp-tokens")]
async fn create_token(staff: Staff, body: Json<McpTokenCreate>) -> Reply {
    let issued = staff
        .run(Require::STAFF, body, |tx, body| {
            mcp_tokens::create(tx, body.name, body.expires_in_days.0)
        })
        .await?;
    Ok(HttpResponse::Created()
        .insert_header((header::CACHE_CONTROL, "no-store"))
        .json(McpTokenIssued::from(issued)))
}

#[utoipa::path(tag = "mcp-tokens", responses((status = 200, body = McpTokenIssued)))]
#[post("/api/v1/mcp-tokens/{token_id}/rotate")]
async fn rotate_token(staff: Staff, token_id: Path<Uuid>, body: Json<McpTokenRotate>) -> Reply {
    let issued = staff
        .run(Require::STAFF, (token_id, body), |tx, (id, body)| {
            mcp_tokens::rotate(tx, id, body.version.0)
        })
        .await?;
    Ok(HttpResponse::Ok()
        .insert_header((header::CACHE_CONTROL, "no-store"))
        .json(McpTokenIssued::from(issued)))
}

#[utoipa::path(tag = "mcp-tokens", responses((status = 204, description = "Successful Response")))]
#[delete("/api/v1/mcp-tokens/{token_id}")]
async fn revoke_token(staff: Staff, token_id: Path<Uuid>) -> Reply {
    staff
        .run(Require::STAFF, token_id, mcp_tokens::revoke)
        .await?;
    no_content()
}
