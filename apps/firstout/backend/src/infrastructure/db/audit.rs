//! Books, stock cost, and both generations of MCP activity are paged as one stream.

use diesel::{prelude::*, sql_query, sql_types::*};
use uuid::Uuid;

use super::skus::escape_like;
use crate::domain::{
    audit::{AuditEventItem, AuditOrigin, AuditSource},
    error::{Error, Result},
    page::{Page, PageParams},
    text_enum::TextEnum,
    time::UtcTimestamp,
};

#[derive(QueryableByName)]
struct Event {
    #[diesel(sql_type = diesel::sql_types::Uuid)]
    id: Uuid,
    #[diesel(sql_type = Timestamptz)]
    at: UtcTimestamp,
    #[diesel(sql_type = Text)]
    source: String,
    #[diesel(sql_type = Text)]
    actor: String,
    #[diesel(sql_type = Text)]
    summary: String,
    #[diesel(sql_type = Nullable<Text>)]
    href: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    origin: Option<String>,
    #[diesel(sql_type = Nullable<diesel::sql_types::Uuid>)]
    token_id: Option<Uuid>,
    #[diesel(sql_type = Nullable<diesel::sql_types::Uuid>)]
    operation_id: Option<Uuid>,
    #[diesel(sql_type = Nullable<diesel::sql_types::Uuid>)]
    record_id: Option<Uuid>,
}

impl TryFrom<Event> for AuditEventItem {
    type Error = Error;

    fn try_from(row: Event) -> Result<Self> {
        Ok(Self {
            id: row.id,
            at: row.at,
            source: AuditSource::parse(&row.source)
                .ok_or_else(|| Error::internal("Invalid audit source"))?,
            actor: row.actor,
            summary: row.summary,
            href: row.href,
            origin: row
                .origin
                .as_deref()
                .map(|origin| {
                    AuditOrigin::parse(origin)
                        .ok_or_else(|| Error::internal("Invalid audit origin"))
                })
                .transpose()?,
            token_id: row.token_id,
            operation_id: row.operation_id,
            record_id: row.record_id,
        })
    }
}

/// The legacy token activity and newer action activity share a common projection.
/// Bind the team as `$1` and an optional owning user as `$2`.
pub const ACTIVITY_STREAM: &str = "
    SELECT id, team_id, user_id, token_id, token_name, action, NULL::text AS action_name,
           NULL::uuid AS operation_id, source, result, occurred_at
    FROM mcp_token_activity WHERE team_id = $1 AND ($2 IS NULL OR user_id = $2)
    UNION ALL
    SELECT id, team_id, user_id, token_id, token_name, action, action_name,
           operation_id, source, result, occurred_at
    FROM mcp_action_activity WHERE team_id = $1 AND ($2 IS NULL OR user_id = $2)
";

// Only actor IDs recorded by trusted writers in already-scoped event rows can name a user.
// The client filters the result of that join and cannot nominate a directory ID.
const EVENTS: &str = "
), events AS MATERIALIZED (
    SELECT id, created_at AT TIME ZONE 'UTC' AS at, 'books' AS source, actor_user_id,
           CASE WHEN document_type = 'bank_import' THEN coalesce(note, 'Updated bank import')
                ELSE concat(action, ' ', document_type) END AS summary,
           CASE WHEN document_type = 'bank_import' THEN '/bank-reconciliation'
                ELSE concat('/', document_type,
                    CASE WHEN document_type IN ('payment', 'journal') THEN 's?record=' ELSE 's/' END,
                    document_id) END AS href,
           NULL::text AS origin, NULL::uuid AS token_id, NULL::uuid AS operation_id,
           document_id::text AS record_id
    FROM books_events WHERE team_id = $1 AND ($3 IS NULL OR $3 = 'books')
    UNION ALL
    SELECT id, created_at, 'cost', changed_by_user_id, concat(source, ' unit cost'),
           concat('/catalogue/', sku_id), NULL, NULL, NULL, sku_id::text
    FROM unit_cost_audit WHERE team_id = $1 AND $4 AND ($3 IS NULL OR $3 = 'cost')
    UNION ALL
    SELECT e.id, e.occurred_at, 'mcp', e.user_id,
           concat_ws(' · ', e.token_name,
               CASE WHEN e.action = 'write_requested' THEN
                   CASE
                       WHEN e.result = 'success' AND o.completed_at IS NOT NULL AND o.confirmed_by IS NULL
                           THEN 'write completed'
                       WHEN e.result = 'started' THEN 'write started'
                       WHEN e.result = 'failed' THEN 'write failed'
                       WHEN e.result = 'unknown' THEN 'write not confirmed'
                       ELSE replace(e.action, '_', ' ') END
                   ELSE replace(e.action, '_', ' ') END,
               replace(e.action_name, '_', ' '),
               coalesce(o.result->>'transfer_number', o.result->>'number', o.preview->>'transfer_number'),
               e.result),
           CASE WHEN coalesce(o.result->>'transfer_id', o.preview->>'transfer_id') IS NOT NULL THEN '/transfers'
                WHEN e.action_name = 'quotes_create_draft' AND o.result->>'id' IS NOT NULL THEN '/quotes'
                WHEN e.action_name = 'journals_create_draft' AND o.result->>'id' IS NOT NULL
                    THEN concat('/ledger?record=', o.result->>'id') END,
           e.source, e.token_id, e.operation_id,
           coalesce(o.result->>'transfer_id', o.preview->>'transfer_id', o.result->>'id')
    FROM activity e
    LEFT JOIN mcp_operations o ON o.id = e.operation_id AND o.team_id = e.team_id
    WHERE $3 IS NULL OR $3 = 'mcp'
), visible AS (
    SELECT e.*, coalesce(nullif(u.display_name, ''), u.email::text, 'system') AS actor
    FROM events e
    LEFT JOIN users u ON u.id = e.actor_user_id
), filtered AS (
    SELECT * FROM visible
    WHERE $5 IS NULL OR summary ILIKE $5 OR actor ILIKE $5 OR href ILIKE $5
        OR operation_id::text ILIKE $5 OR record_id ILIKE $5
)
";

#[derive(QueryableByName)]
struct Total {
    #[diesel(sql_type = BigInt)]
    total: i64,
}

pub fn list_events(
    conn: &mut PgConnection,
    team: Uuid,
    user: Option<Uuid>,
    source: Option<AuditSource>,
    show_cost: bool,
    page: Option<&PageParams>,
) -> Result<Page<AuditEventItem>> {
    let source = source.map(TextEnum::as_str);
    let pattern = page
        .and_then(|page| page.q.as_deref())
        .map(|q| format!("%{}%", escape_like(q)));
    let query = || {
        sql_query("WITH activity AS (")
            .into_boxed()
            .sql(ACTIVITY_STREAM)
            .sql(EVENTS)
            .bind::<diesel::sql_types::Uuid, _>(team)
            .bind::<Nullable<diesel::sql_types::Uuid>, _>(user)
            .bind::<Nullable<Text>, _>(source)
            .bind::<Bool, _>(show_cost)
            .bind::<Nullable<Text>, _>(pattern.as_deref())
    };
    let total = if page.is_some() {
        Some(
            query()
                .sql("SELECT count(*) AS total FROM filtered")
                .get_result::<Total>(conn)?
                .total,
        )
    } else {
        None
    };
    let rows = query()
        .sql("SELECT id, at, source, actor, summary, href, origin, token_id, operation_id, record_id::uuid
              FROM filtered ORDER BY at DESC, source, id LIMIT $6 OFFSET $7")
        .bind::<Nullable<BigInt>, _>(page.map(|page| page.limit))
        .bind::<BigInt, _>(page.map_or(0, |page| page.offset))
        .load::<Event>(conn)?;
    let total = total.unwrap_or(rows.len() as i64);
    let items = rows
        .into_iter()
        .map(AuditEventItem::try_from)
        .collect::<Result<_>>()?;
    Ok(Page { items, total })
}
