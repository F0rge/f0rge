//! Narrow projections for MCP reads. Every query binds the current business.

use diesel::{
    PgConnection,
    prelude::*,
    sql_types::{BigInt, Jsonb, Nullable, Text, Uuid as SqlUuid},
};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{
    journals,
    schema::{journal_entries as entries, location_bins as bins},
    skus,
};
use crate::domain::{journals::JournalScope, page::PageParams};

// Pydantic emits six fractional digits for a nonzero microsecond, and none otherwise.
// Both to_char calls return SQL NULL for an absent timestamp.
macro_rules! legacy_timestamp {
    ($column:literal) => {
        concat!(
            "CASE WHEN date_trunc('second', ",
            $column,
            ") = ",
            $column,
            " THEN to_char(",
            $column,
            ", 'YYYY-MM-DD\"T\"HH24:MI:SS')",
            " ELSE to_char(",
            $column,
            ", 'YYYY-MM-DD\"T\"HH24:MI:SS.US') END AS ",
            $column
        )
    };
}

#[derive(QueryableByName)]
struct JsonRow {
    #[diesel(sql_type = Jsonb)]
    value: Value,
}

pub fn directory(
    conn: &mut PgConnection,
    team: Uuid,
    name: &str,
    page: &PageParams,
) -> QueryResult<Option<Vec<Value>>> {
    let (table, columns, search, condition, order) = match name {
        "locations_list" => (
            "locations",
            "id, name, type",
            "name",
            "NOT is_archived",
            "name, id",
        ),
        "suppliers_find" => (
            "suppliers",
            "id, name, default_currency",
            "name",
            "NOT is_archived",
            "name, id",
        ),
        "price_lists_find" => (
            "price_lists",
            "id, name",
            "name",
            "NOT is_archived",
            "name, id",
        ),
        "proformas_find" => (
            "proformas",
            "id, invoice_number, invoice_date, currency",
            "invoice_number",
            "NOT is_archived",
            "invoice_number, id",
        ),
        "stocktakes_find" => (
            "stocktakes",
            concat!(
                "id, status, location_id, ",
                legacy_timestamp!("started_at"),
                ", ",
                legacy_timestamp!("completed_at"),
            ),
            "status::text",
            "TRUE",
            "status, id",
        ),
        "adjustments_find" => (
            "stock_adjustments",
            "id, status, location_id",
            "status::text",
            "TRUE",
            "status, id",
        ),
        "purchase_orders_find" => (
            "purchase_orders",
            "id, po_number, status, is_archive",
            "po_number",
            "TRUE",
            "po_number, id",
        ),
        "picks_find" => (
            "picks",
            "id, number, status, staging_location_id",
            "number",
            "TRUE",
            "number, id",
        ),
        "customers_find" => (
            "customers",
            "id, name",
            "name",
            "NOT is_archived",
            "name, id",
        ),
        "quotes_find" => (
            "quotes",
            "id, quote_number, status, total_inc_vat::text",
            "quote_number",
            "TRUE",
            "quote_number, id",
        ),
        "sales_orders_find" => (
            "sales_orders",
            "id, so_number, status, awaiting_stock, is_archive",
            "so_number",
            "TRUE",
            "so_number, id",
        ),
        "laybys_find" => (
            "laybys",
            "id, layby_number, status, due_date",
            "layby_number",
            "TRUE",
            "layby_number, id",
        ),
        "returns_find" => (
            "stock_returns",
            "id, return_number, status, invoice_id",
            "return_number",
            "TRUE",
            "return_number, id",
        ),
        "deliveries_find" => (
            "deliveries",
            "id, delivery_number, status, delivery_date",
            "delivery_number",
            "TRUE",
            "delivery_number, id",
        ),
        "accounts_find" => (
            "accounts",
            "id, code, name, type, is_bank",
            "code",
            "NOT is_archived",
            "code, name, id",
        ),
        "repeating_invoices_find" => (
            "repeating_invoices",
            "id, name, next_date, is_active",
            "name",
            "TRUE",
            "name, id",
        ),
        "invoices_find" => (
            "tax_invoices",
            r#"id, invoice_number, due_date, is_archive,
            CASE WHEN is_archive THEN 'unknown'
                 WHEN round(amount_credited, 2) > 0 AND round(amount_credited, 2) >= round(total_inc_vat, 2)
                 THEN 'credited' ELSE payment_status::text END AS payment_status,
            round(total_inc_vat - amount_paid - amount_credited, 2)::text AS balance"#,
            "invoice_number",
            "TRUE",
            "invoice_number, id",
        ),
        "credit_notes_find" => (
            "credit_notes",
            "id, credit_note_number, invoice_id, issue_date",
            "credit_note_number",
            "TRUE",
            "credit_note_number, id",
        ),
        "bills_find" => (
            "bills",
            "id, bill_number, issue_date, due_date, currency, approval_status, payment_status, is_archive",
            "bill_number",
            "TRUE",
            "bill_number, id",
        ),
        "payments_find" => (
            "payments",
            "id, payment_number, direction, paid_on, is_reconciled",
            "payment_number",
            "TRUE",
            "payment_number, id",
        ),
        "roles_find" => ("roles", "id, name, slug", "name", "TRUE", "name, slug, id"),
        "receiving_purchase_orders" => (
            "purchase_orders",
            "id, po_number, status, supplier_id",
            "po_number",
            "NOT is_archive AND status = 'landed'",
            "po_number, id",
        ),
        "transit_purchase_orders" => (
            "purchase_orders",
            "id, po_number, status, supplier_id",
            "po_number",
            "NOT is_archive AND status = 'on_water'",
            "po_number, id",
        ),
        "books_periods_list" => (
            "books_periods",
            "id, period_from, period_to, status",
            "NULL::text",
            "TRUE",
            "period_from DESC, id",
        ),
        "vat201_periods_list" => (
            "vat201_periods",
            "id, period_from, period_to, status",
            "NULL::text",
            "TRUE",
            "period_from DESC, id",
        ),
        "document_number_formats" => (
            "document_sequences",
            "doc_type, prefix, padding",
            "NULL::text",
            "TRUE",
            "doc_type",
        ),
        _ => return Ok(None),
    };
    let other_search = match name {
        "accounts_find" => "OR strpos(lower(name), lower($2)) > 0",
        "roles_find" => "OR strpos(lower(slug), lower($2)) > 0",
        _ => "",
    };
    let query = format!(
        "SELECT to_jsonb(row) AS value FROM (
            SELECT {columns} FROM {table}
            WHERE team_id = $1 AND ({condition})
              AND ($2 IS NULL OR strpos(lower({search}), lower($2)) > 0 {other_search})
            ORDER BY {order} LIMIT $3 OFFSET $4
        ) AS row"
    );
    paged(conn, &query, team, page).map(Some)
}

fn paged(
    conn: &mut PgConnection,
    query: &str,
    team: Uuid,
    page: &PageParams,
) -> QueryResult<Vec<Value>> {
    diesel::sql_query(query)
        .bind::<SqlUuid, _>(team)
        .bind::<Nullable<Text>, _>(page.q.as_deref())
        .bind::<BigInt, _>(page.limit + 1)
        .bind::<BigInt, _>(page.offset)
        .load::<JsonRow>(conn)
        .map(|rows| rows.into_iter().map(|row| row.value).collect())
}

pub fn team_members(
    conn: &mut PgConnection,
    team: Uuid,
    page: &PageParams,
) -> QueryResult<Vec<Value>> {
    paged(conn, "
        SELECT to_jsonb(row) AS value FROM (
            SELECT u.id, u.display_name, CASE WHEN m.is_legacy_home THEN u.role ELSE m.role END AS role
            FROM memberships m JOIN users u ON u.id = m.user_id
            WHERE m.team_id = $1 AND NOT m.is_disabled AND NOT u.is_disabled AND u.role <> 'system'
              AND ($2 IS NULL OR strpos(lower(u.display_name), lower($2)) > 0)
            ORDER BY u.display_name, u.id LIMIT $3 OFFSET $4
        ) AS row
    ", team, page)
}

pub fn unmatched(
    conn: &mut PgConnection,
    team: Uuid,
    page: &PageParams,
) -> QueryResult<Vec<Value>> {
    paged(
        conn,
        "
        SELECT to_jsonb(row) AS value FROM (
            SELECT b.account_id, count(*) AS unmatched_lines
            FROM bank_import_lines l JOIN bank_imports b ON b.id = l.import_id AND b.team_id = $1
            WHERE l.team_id = $1 AND l.matched_payment_id IS NULL AND l.matched_journal_id IS NULL
              AND $2::text IS NULL
            GROUP BY b.account_id ORDER BY b.account_id LIMIT $3 OFFSET $4
        ) AS row
    ",
        team,
        page,
    )
}

pub fn single(conn: &mut PgConnection, team: Uuid, kind: &str) -> QueryResult<Option<Value>> {
    let query = match kind {
        "home_summary" => "SELECT jsonb_build_object(
            'on_hand_qty', (SELECT coalesce(sum(on_hand), 0)::text FROM location_stock WHERE team_id = $1 AND on_hand > 0),
            'on_order_qty', (SELECT coalesce(sum(on_order), 0)::text FROM sku_stock WHERE team_id = $1)
        ) AS value",
        "current_business" => "SELECT jsonb_build_object('id',id,'name',name,'slug',slug) AS value FROM teams WHERE id = $1",
        "business_settings" => "SELECT to_jsonb(row) AS value FROM (
            SELECT trading_name, home_currency, vat_rate::text, payment_terms_days,
                   default_receive_location_id, default_till_location_id, label_width_mm, label_height_mm
            FROM team_settings WHERE team_id = $1
        ) row",
        _ => return Err(diesel::result::Error::NotFound),
    };
    diesel::sql_query(query)
        .bind::<SqlUuid, _>(team)
        .get_result::<JsonRow>(conn)
        .optional()
        .map(|row| row.map(|row| row.value))
}

pub fn stock_on_hand(
    conn: &mut PgConnection,
    team: Uuid,
    sku: Uuid,
    location: Option<Uuid>,
    page: &PageParams,
) -> QueryResult<Vec<Value>> {
    diesel::sql_query(
        "
        SELECT to_jsonb(row) AS value FROM (
            SELECT s.sku_id, s.location_id, l.name AS location_name, s.on_hand::text
            FROM location_stock s JOIN locations l ON l.id = s.location_id AND l.team_id = $1
            WHERE s.team_id = $1 AND s.sku_id = $2 AND ($3 IS NULL OR s.location_id = $3)
            ORDER BY l.name, l.id LIMIT $4 OFFSET $5
        ) AS row
    ",
    )
    .bind::<SqlUuid, _>(team)
    .bind::<SqlUuid, _>(sku)
    .bind::<Nullable<SqlUuid>, _>(location)
    .bind::<BigInt, _>(page.limit + 1)
    .bind::<BigInt, _>(page.offset)
    .load::<JsonRow>(conn)
    .map(|rows| rows.into_iter().map(|row| row.value).collect())
}

pub fn location_bins(
    conn: &mut PgConnection,
    team: Uuid,
    location: Uuid,
    page: &PageParams,
) -> QueryResult<Vec<Value>> {
    bins::table
        .filter(bins::team_id.eq(team))
        .filter(bins::location_id.eq(location))
        .filter(bins::is_archived.eq(false))
        .order((bins::is_default.desc(), bins::code, bins::id))
        .limit(page.limit + 1)
        .offset(page.offset)
        .select((bins::id, bins::code, bins::is_default))
        .load::<(Uuid, String, bool)>(conn)
        .map(|rows| {
            rows.into_iter()
                .map(|(id, code, is_default)| json!({"id":id,"code":code,"is_default":is_default}))
                .collect()
        })
}

pub fn movement_bins(
    conn: &mut PgConnection,
    team: Uuid,
    locations: [Uuid; 2],
    ids: &[Uuid],
) -> QueryResult<Vec<(Uuid, Uuid, bool, bool)>> {
    bins::table
        .filter(bins::team_id.eq(team))
        .filter(bins::location_id.eq_any(locations))
        .filter(bins::is_default.or(bins::id.eq_any(ids)))
        .order(bins::id)
        .select((
            bins::id,
            bins::location_id,
            bins::is_default,
            bins::is_archived,
        ))
        .for_share()
        .load(conn)
}

pub fn journals(
    conn: &mut PgConnection,
    team: Uuid,
    page: &PageParams,
    scope: JournalScope,
) -> QueryResult<Vec<Value>> {
    let mut statement = entries::table
        .filter(entries::team_id.eq(team))
        .filter(journals::in_scope(scope))
        .into_boxed();
    if let Some(query) = &page.q {
        statement = statement
            .filter(entries::journal_number.ilike(format!("%{}%", skus::escape_like(query))));
    }
    statement
        .order((entries::journal_number, entries::id))
        .limit(page.limit + 1)
        .offset(page.offset)
        .select((
            entries::id,
            entries::journal_number,
            entries::entry_date,
            entries::status,
        ))
        .load::<(Uuid, Option<String>, chrono::NaiveDate, String)>(conn)
        .map(|rows| {
            rows.into_iter().map(|(id, journal_number, entry_date, status)| {
            json!({"id":id,"journal_number":journal_number,"entry_date":entry_date,"status":status})
        }).collect()
        })
}

const TRANSFER: &str = concat!(
    "id, transfer_number, status, from_location_id, to_location_id, ",
    legacy_timestamp!("dispatched_at"),
    ", ",
    legacy_timestamp!("received_at"),
);

pub fn transfers(
    conn: &mut PgConnection,
    team: Uuid,
    page: &PageParams,
    status: Option<&str>,
) -> QueryResult<Vec<Value>> {
    diesel::sql_query(format!(
        "
        SELECT to_jsonb(row) AS value FROM (
            SELECT {TRANSFER} FROM transfers
            WHERE team_id = $1 AND ($2 IS NULL OR strpos(lower(transfer_number), lower($2)) > 0)
              AND ($5 IS NULL OR status = $5)
            ORDER BY created_at DESC, id LIMIT $3 OFFSET $4
        ) AS row
    "
    ))
    .bind::<SqlUuid, _>(team)
    .bind::<Nullable<Text>, _>(page.q.as_deref())
    .bind::<BigInt, _>(page.limit + 1)
    .bind::<BigInt, _>(page.offset)
    .bind::<Nullable<Text>, _>(status)
    .load::<JsonRow>(conn)
    .map(|rows| rows.into_iter().map(|row| row.value).collect())
}

pub fn transfer(
    conn: &mut PgConnection,
    team: Uuid,
    id: Uuid,
    page: &PageParams,
) -> QueryResult<Option<(Value, Vec<Value>)>> {
    let head = diesel::sql_query(format!(
        "SELECT to_jsonb(row) AS value FROM (SELECT {TRANSFER} FROM transfers WHERE team_id = $1 AND id = $2) row"
    )).bind::<SqlUuid, _>(team).bind::<SqlUuid, _>(id).get_result::<JsonRow>(conn).optional()?;
    let Some(head) = head else {
        return Ok(None);
    };
    let lines = diesel::sql_query("
        SELECT to_jsonb(row) AS value FROM (
            SELECT id AS line_id, sku_id, qty_dispatched::text, qty_received::text, from_bin_id, to_bin_id
            FROM transfer_lines WHERE team_id = $1 AND transfer_id = $2
            ORDER BY id LIMIT $3 OFFSET $4
        ) row
    ").bind::<SqlUuid, _>(team).bind::<SqlUuid, _>(id)
        .bind::<BigInt, _>(page.limit + 1).bind::<BigInt, _>(page.offset)
        .load::<JsonRow>(conn)?.into_iter().map(|row| row.value).collect();
    Ok(Some((head.value, lines)))
}
