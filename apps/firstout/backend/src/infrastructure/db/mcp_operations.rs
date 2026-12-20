//! Read and write MCP receipts scoped to the token and its owning membership.

use chrono::{DateTime, Utc};
use diesel::{PgConnection, prelude::*};
use serde_json::Value;
use uuid::Uuid;

use super::schema::mcp_operations as table;
use crate::domain::{mcp_operations::Operation, mcp_tokens::Token};

#[derive(Queryable, Selectable)]
#[diesel(table_name = table)]
struct OperationRow {
    id: Uuid,
    token_version: i32,
    request_id: Uuid,
    action_name: String,
    arguments: Value,
    result: Option<Value>,
    completed_at: Option<DateTime<Utc>>,
}

impl From<OperationRow> for Operation {
    fn from(row: OperationRow) -> Self {
        Self {
            id: row.id,
            token_version: row.token_version,
            request_id: row.request_id,
            action_name: row.action_name,
            arguments: row.arguments,
            result: row.result,
            completed_at: row.completed_at,
        }
    }
}

pub fn by_request(
    conn: &mut PgConnection,
    token: &Token,
    request_id: Uuid,
) -> QueryResult<Option<Operation>> {
    table::table
        .filter(table::team_id.eq(token.team_id))
        .filter(table::user_id.eq(token.user_id))
        .filter(table::token_id.eq(token.id))
        .filter(table::request_id.eq(request_id))
        .select(OperationRow::as_select())
        .first(conn)
        .optional()
        .map(|row| row.map(Operation::from))
}

pub fn insert(
    conn: &mut PgConnection,
    token: &Token,
    op: &Operation,
    now: DateTime<Utc>,
) -> QueryResult<()> {
    diesel::insert_into(table::table)
        .values((
            table::id.eq(op.id),
            table::team_id.eq(token.team_id),
            table::user_id.eq(token.user_id),
            table::token_id.eq(token.id),
            table::token_version.eq(op.token_version),
            table::request_id.eq(op.request_id),
            table::action_name.eq(&op.action_name),
            table::arguments.eq(&op.arguments),
            table::result.eq(&op.result),
            table::completed_at.eq(op.completed_at),
            table::created_at.eq(now),
        ))
        .execute(conn)
        .map(|_| ())
}

pub fn save_outcome(conn: &mut PgConnection, token: &Token, op: &Operation) -> QueryResult<()> {
    diesel::update(
        table::table
            .find(op.id)
            .filter(table::team_id.eq(token.team_id))
            .filter(table::user_id.eq(token.user_id))
            .filter(table::token_id.eq(token.id)),
    )
    .set((
        table::result.eq(&op.result),
        table::completed_at.eq(op.completed_at),
    ))
    .execute(conn)
    .map(|_| ())
}
