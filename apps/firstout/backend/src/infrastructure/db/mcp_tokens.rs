//! Tenant-scoped personal tokens and the two generations of MCP audit events.

use chrono::{DateTime, Utc};
use diesel::{PgConnection, prelude::*, sql_types};
use uuid::Uuid;

use super::{
    audit::ACTIVITY_STREAM,
    schema::{mcp_action_activity, mcp_token_activity, mcp_tokens},
};
use crate::domain::{
    identity::constant_time_eq,
    mcp_tokens::{Activity, Token},
};

type TokenColumns = (
    mcp_tokens::id,
    mcp_tokens::user_id,
    mcp_tokens::team_id,
    mcp_tokens::name,
    mcp_tokens::suffix,
    mcp_tokens::version,
    mcp_tokens::expires_at,
    mcp_tokens::last_used_at,
    mcp_tokens::revoked_at,
);
const TOKEN: TokenColumns = (
    mcp_tokens::id,
    mcp_tokens::user_id,
    mcp_tokens::team_id,
    mcp_tokens::name,
    mcp_tokens::suffix,
    mcp_tokens::version,
    mcp_tokens::expires_at,
    mcp_tokens::last_used_at,
    mcp_tokens::revoked_at,
);

impl
    diesel::Queryable<
        (
            sql_types::Uuid,
            sql_types::Uuid,
            sql_types::Uuid,
            sql_types::Text,
            sql_types::Text,
            sql_types::Integer,
            sql_types::Timestamptz,
            sql_types::Nullable<sql_types::Timestamptz>,
            sql_types::Nullable<sql_types::Timestamptz>,
        ),
        diesel::pg::Pg,
    > for Token
{
    type Row = (
        Uuid,
        Uuid,
        Uuid,
        String,
        String,
        i32,
        DateTime<Utc>,
        Option<DateTime<Utc>>,
        Option<DateTime<Utc>>,
    );

    fn build(
        (id, user_id, team_id, name, suffix, version, expires_at, last_used_at, revoked_at): Self::Row,
    ) -> diesel::deserialize::Result<Self> {
        Ok(Self {
            id,
            user_id,
            team_id,
            name,
            suffix,
            version,
            expires_at,
            last_used_at,
            revoked_at,
        })
    }
}

pub fn owned(conn: &mut PgConnection, team: Uuid, user: Uuid) -> QueryResult<Vec<Token>> {
    mcp_tokens::table
        .filter(mcp_tokens::team_id.eq(team))
        .filter(mcp_tokens::user_id.eq(user))
        .order((mcp_tokens::created_at.desc(), mcp_tokens::id.desc()))
        .select(TOKEN)
        .load(conn)
}

pub fn lock_owned(
    conn: &mut PgConnection,
    team: Uuid,
    user: Uuid,
    id: Uuid,
) -> QueryResult<Option<Token>> {
    mcp_tokens::table
        .find(id)
        .filter(mcp_tokens::team_id.eq(team))
        .filter(mcp_tokens::user_id.eq(user))
        .select(TOKEN)
        .for_update()
        .first(conn)
        .optional()
}

pub fn for_authentication(
    conn: &mut PgConnection,
    team: Uuid,
    digest: &str,
    lock: bool,
) -> QueryResult<Option<Token>> {
    let selected = mcp_tokens::table
        .filter(mcp_tokens::team_id.eq(team))
        .filter(mcp_tokens::digest.eq(digest))
        .select((TOKEN, mcp_tokens::digest));
    let found: Option<(Token, Option<String>)> = if lock {
        selected.for_update().first(conn).optional()?
    } else {
        selected.first(conn).optional()?
    };
    Ok(found.and_then(|(token, stored)| {
        stored
            .is_some_and(|stored| constant_time_eq(&stored, digest))
            .then_some(token)
    }))
}

pub fn active_clerk_identity(
    conn: &mut PgConnection,
    team: Uuid,
    user: Uuid,
    lock: bool,
) -> QueryResult<Option<(String, String)>> {
    #[derive(diesel::QueryableByName)]
    struct IdentityRow {
        #[diesel(sql_type = sql_types::Text)]
        subject: String,
        #[diesel(sql_type = sql_types::Text)]
        organisation: String,
    }

    const ACTIVE: &str = "
        SELECT u.clerk_user_id AS subject, t.clerk_org_id AS organisation
        FROM memberships m
        JOIN users u ON u.id = m.user_id
        JOIN teams t ON t.id = m.team_id
        WHERE m.team_id = $1 AND m.user_id = $2 AND NOT m.is_disabled
          AND NOT u.is_disabled AND u.role <> 'system' AND t.status = 'active'
          AND u.clerk_user_id <> '' AND t.clerk_org_id <> ''
    ";
    let query = if lock {
        format!("{ACTIVE} FOR UPDATE OF m")
    } else {
        ACTIVE.to_owned()
    };
    Ok(diesel::sql_query(query)
        .bind::<sql_types::Uuid, _>(team)
        .bind::<sql_types::Uuid, _>(user)
        .get_result::<IdentityRow>(conn)
        .optional()?
        .map(|row| (row.subject, row.organisation)))
}

pub fn active_name_exists(
    conn: &mut PgConnection,
    team: Uuid,
    user: Uuid,
    name: &str,
    now: DateTime<Utc>,
) -> QueryResult<bool> {
    diesel::select(diesel::dsl::exists(
        mcp_tokens::table
            .filter(mcp_tokens::team_id.eq(team))
            .filter(mcp_tokens::user_id.eq(user))
            .filter(lower(mcp_tokens::name).eq(lower(name)))
            .filter(mcp_tokens::expires_at.gt(now))
            .filter(mcp_tokens::revoked_at.is_null()),
    ))
    .get_result(conn)
}

diesel::define_sql_function! {
    fn lower(value: sql_types::Text) -> sql_types::Text;
}

pub fn insert(
    conn: &mut PgConnection,
    token: &Token,
    digest: &str,
    now: DateTime<Utc>,
) -> QueryResult<()> {
    diesel::insert_into(mcp_tokens::table)
        .values((
            mcp_tokens::id.eq(token.id),
            mcp_tokens::team_id.eq(token.team_id),
            mcp_tokens::user_id.eq(token.user_id),
            mcp_tokens::name.eq(&token.name),
            mcp_tokens::suffix.eq(&token.suffix),
            mcp_tokens::digest.eq(digest),
            mcp_tokens::version.eq(token.version),
            mcp_tokens::expires_at.eq(token.expires_at),
            mcp_tokens::created_at.eq(now),
        ))
        .execute(conn)
        .map(|_| ())
}

pub fn rotate(conn: &mut PgConnection, token: &Token, digest: &str) -> QueryResult<()> {
    diesel::update(
        mcp_tokens::table
            .find(token.id)
            .filter(mcp_tokens::team_id.eq(token.team_id)),
    )
    .set((
        mcp_tokens::suffix.eq(&token.suffix),
        mcp_tokens::digest.eq(digest),
        mcp_tokens::version.eq(token.version),
        mcp_tokens::last_used_at.eq(None::<DateTime<Utc>>),
    ))
    .execute(conn)
    .map(|_| ())
}

pub fn revoke(conn: &mut PgConnection, token: &Token, now: DateTime<Utc>) -> QueryResult<()> {
    diesel::update(
        mcp_tokens::table
            .find(token.id)
            .filter(mcp_tokens::team_id.eq(token.team_id)),
    )
    .set((
        mcp_tokens::revoked_at.eq(now),
        mcp_tokens::digest.eq(None::<&str>),
    ))
    .execute(conn)
    .map(|_| ())
}

pub fn touch(conn: &mut PgConnection, token: &Token, now: DateTime<Utc>) -> QueryResult<()> {
    diesel::update(
        mcp_tokens::table
            .find(token.id)
            .filter(mcp_tokens::team_id.eq(token.team_id)),
    )
    .set(mcp_tokens::last_used_at.eq(now))
    .execute(conn)
    .map(|_| ())
}

#[derive(diesel::QueryableByName)]
struct ActivityRow {
    #[diesel(sql_type = sql_types::Uuid)]
    id: Uuid,
    #[diesel(sql_type = sql_types::Text)]
    action: String,
    #[diesel(sql_type = sql_types::Nullable<sql_types::Text>)]
    action_name: Option<String>,
    #[diesel(sql_type = sql_types::Nullable<sql_types::Uuid>)]
    operation_id: Option<Uuid>,
    #[diesel(sql_type = sql_types::Text)]
    source: String,
    #[diesel(sql_type = sql_types::Text)]
    token_name: String,
    #[diesel(sql_type = sql_types::Text)]
    result: String,
    #[diesel(sql_type = sql_types::Timestamptz)]
    occurred_at: DateTime<Utc>,
}

pub fn activity(conn: &mut PgConnection, team: Uuid, user: Uuid) -> QueryResult<Vec<Activity>> {
    diesel::sql_query(format!(
        "SELECT id, action, action_name, operation_id, source, token_name, result, occurred_at
         FROM ({ACTIVITY_STREAM}) AS stream ORDER BY occurred_at DESC, id DESC LIMIT 30"
    ))
    .bind::<sql_types::Uuid, _>(team)
    .bind::<sql_types::Nullable<sql_types::Uuid>, _>(Some(user))
    .load::<ActivityRow>(conn)
    .map(|rows| {
        rows.into_iter()
            .map(|row| Activity {
                id: row.id,
                action: row.action,
                action_name: row.action_name,
                operation_id: row.operation_id,
                source: row.source,
                token_name: row.token_name,
                result: row.result,
                occurred_at: row.occurred_at,
            })
            .collect()
    })
}

pub fn record(conn: &mut PgConnection, token: &Token, event: &Activity) -> QueryResult<()> {
    if matches!(
        event.action.as_str(),
        "generated" | "rotated" | "revoked" | "catalogue_searched"
    ) {
        diesel::insert_into(mcp_token_activity::table)
            .values((
                mcp_token_activity::id.eq(event.id),
                mcp_token_activity::team_id.eq(token.team_id),
                mcp_token_activity::user_id.eq(token.user_id),
                mcp_token_activity::token_id.eq(token.id),
                mcp_token_activity::token_name.eq(&event.token_name),
                mcp_token_activity::action.eq(&event.action),
                mcp_token_activity::source.eq(&event.source),
                mcp_token_activity::result.eq(&event.result),
                mcp_token_activity::occurred_at.eq(event.occurred_at),
            ))
            .execute(conn)?;
    } else {
        diesel::insert_into(mcp_action_activity::table)
            .values((
                mcp_action_activity::id.eq(event.id),
                mcp_action_activity::team_id.eq(token.team_id),
                mcp_action_activity::user_id.eq(token.user_id),
                mcp_action_activity::token_id.eq(token.id),
                mcp_action_activity::token_name.eq(&event.token_name),
                mcp_action_activity::action.eq(&event.action),
                mcp_action_activity::action_name.eq(&event.action_name),
                mcp_action_activity::operation_id.eq(event.operation_id),
                mcp_action_activity::source.eq(&event.source),
                mcp_action_activity::result.eq(&event.result),
                mcp_action_activity::occurred_at.eq(event.occurred_at),
            ))
            .execute(conn)?;
    }
    Ok(())
}
