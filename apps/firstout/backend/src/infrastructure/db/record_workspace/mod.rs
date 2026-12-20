//! Tenant-scoped workspace index and durable batch checkpoints.

mod index;

use diesel::{
    OptionalExtension, PgConnection, QueryResult, QueryableByName, RunQueryDsl, sql_query,
    sql_types::{Jsonb, Text, Uuid as SqlUuid},
};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::domain::{record_workspace::WorkspaceResource, time::Timestamp};
pub use index::{IndexContext, indexed, pick_lines, simple_responses};

#[derive(Default, Deserialize)]
pub struct Outcomes {
    pub succeeded: Vec<Uuid>,
    pub failed: Vec<Failure>,
}

#[derive(Deserialize, serde::Serialize)]
pub struct Failure {
    pub id: Uuid,
    pub label: String,
    pub reason: String,
}

#[derive(QueryableByName)]
pub struct Batch {
    #[diesel(sql_type = Text)]
    pub resource: String,
    #[diesel(sql_type = Text)]
    pub payload_hash: String,
    #[diesel(sql_type = Jsonb)]
    pub result: Value,
}

#[derive(QueryableByName)]
struct Id {
    #[diesel(sql_type = SqlUuid)]
    id: Uuid,
}

/// Workspace execution must use the same lock as its Python predecessor, before a batch
/// or record lock, including when a second caller continues the same batch.
pub fn lock_team(conn: &mut PgConnection, team: Uuid) -> QueryResult<()> {
    sql_query("SELECT id FROM teams WHERE id = $1 FOR UPDATE")
        .bind::<SqlUuid, _>(team)
        .get_result::<Id>(conn)
        .map(|_| ())
}

pub fn lock_record(
    conn: &mut PgConnection,
    team: Uuid,
    resource: WorkspaceResource,
    id: Uuid,
) -> QueryResult<Option<Uuid>> {
    let sql = if resource == WorkspaceResource::Users {
        "SELECT u.id FROM users u WHERE u.id = $2 AND EXISTS (
            SELECT 1 FROM memberships m WHERE m.user_id = u.id AND m.team_id = $1
         ) FOR UPDATE"
            .to_owned()
    } else {
        format!(
            "SELECT id FROM {} WHERE team_id = $1 AND id = $2 FOR UPDATE",
            index::table(resource)
        )
    };
    sql_query(sql)
        .bind::<SqlUuid, _>(team)
        .bind::<SqlUuid, _>(id)
        .get_result::<Id>(conn)
        .optional()
        .map(|record| record.map(|r| r.id))
}

pub fn batch(
    conn: &mut PgConnection,
    team: Uuid,
    actor: Uuid,
    request: Uuid,
) -> QueryResult<Option<Batch>> {
    sql_query(
        "SELECT resource, payload_hash, result FROM record_workspace_batches
        WHERE team_id = $1 AND actor_user_id = $2 AND request_id = $3 FOR UPDATE",
    )
    .bind::<SqlUuid, _>(team)
    .bind::<SqlUuid, _>(actor)
    .bind::<SqlUuid, _>(request)
    .get_result(conn)
    .optional()
}

pub struct NewBatch<'a> {
    pub team: Uuid,
    pub actor: Uuid,
    pub request: Uuid,
    pub resource: &'a str,
    pub action: &'a str,
    pub digest: &'a str,
    pub selection: Value,
}

pub fn insert_batch(
    conn: &mut PgConnection,
    batch: NewBatch<'_>,
    now: Timestamp,
) -> QueryResult<()> {
    sql_query("INSERT INTO record_workspace_batches
        (id, team_id, actor_user_id, request_id, resource, action, payload_hash, selection, result, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, '{\"succeeded\":[],\"failed\":[]}'::jsonb, $9, $9)")
        .bind::<SqlUuid, _>(Uuid::new_v4()).bind::<SqlUuid, _>(batch.team)
        .bind::<SqlUuid, _>(batch.actor).bind::<SqlUuid, _>(batch.request)
        .bind::<Text, _>(batch.resource).bind::<Text, _>(batch.action)
        .bind::<Text, _>(batch.digest).bind::<Jsonb, _>(batch.selection)
        .bind::<diesel::sql_types::Timestamp, _>(now).execute(conn).map(|_| ())
}

pub fn save_batch(
    conn: &mut PgConnection,
    team: Uuid,
    actor: Uuid,
    request: Uuid,
    result: &Outcomes,
    now: Timestamp,
) -> QueryResult<()> {
    sql_query(
        "UPDATE record_workspace_batches SET result = $4, updated_at = $5
        WHERE team_id = $1 AND actor_user_id = $2 AND request_id = $3",
    )
    .bind::<SqlUuid, _>(team)
    .bind::<SqlUuid, _>(actor)
    .bind::<SqlUuid, _>(request)
    .bind::<Jsonb, _>(json!({"succeeded": result.succeeded, "failed": result.failed}))
    .bind::<diesel::sql_types::Timestamp, _>(now)
    .execute(conn)
    .map(|_| ())
}

pub fn assigned_price_list(conn: &mut PgConnection, team: Uuid, id: Uuid) -> QueryResult<bool> {
    let row =
        sql_query("SELECT id FROM customers WHERE team_id = $1 AND price_list_id = $2 LIMIT 1")
            .bind::<SqlUuid, _>(team)
            .bind::<SqlUuid, _>(id)
            .get_result::<Id>(conn)
            .optional()?;
    Ok(row.is_some())
}

pub fn location_block_reason(
    conn: &mut PgConnection,
    team: Uuid,
    id: Uuid,
) -> QueryResult<Option<&'static str>> {
    let stock = sql_query(
        "SELECT id FROM location_stock
        WHERE team_id = $1 AND location_id = $2 AND on_hand <> 0 LIMIT 1",
    )
    .bind::<SqlUuid, _>(team)
    .bind::<SqlUuid, _>(id)
    .get_result::<Id>(conn)
    .optional()?;
    if stock.is_some() {
        return Ok(Some(
            "Move the remaining stock before archiving this location",
        ));
    }
    let counting = sql_query(
        "SELECT id FROM stocktakes
        WHERE team_id = $1 AND location_id = $2 AND status = 'in_progress' LIMIT 1",
    )
    .bind::<SqlUuid, _>(team)
    .bind::<SqlUuid, _>(id)
    .get_result::<Id>(conn)
    .optional()?;
    Ok(counting
        .is_some()
        .then_some("Complete or cancel the active stocktake first"))
}
