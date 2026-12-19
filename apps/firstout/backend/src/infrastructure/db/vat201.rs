//! VAT201 periods, snapshot history and posted VAT source rows.

use std::{collections::HashSet, io};

use chrono::NaiveDate;
use diesel::{
    PgConnection,
    prelude::*,
    sql_types::{Bool, Date, Nullable, Numeric, Text, Uuid as SqlUuid, VarChar},
};
use rust_decimal::Decimal;
use serde_json::Value;
use uuid::Uuid;

use super::{
    functions::{hashtextextended, pg_advisory_xact_lock},
    journals,
    schema::{journal_entries, users, vat201_period_events as events, vat201_periods as periods},
};
use crate::domain::{
    books_reports::VatHistoryItem,
    journals::{JournalDocumentType, JournalScope},
    text_enum::TextEnum,
    time::Timestamp,
    vat201::{
        LateVatDocument, LateVatPurchase, Vat201PeriodEventAction, Vat201PeriodResponse,
        Vat201PeriodStatus, VatControlEntry, VatDocument, VatPeriod, VatPosting, VatSale, ZERO_VAT,
    },
};

#[derive(Queryable, Selectable)]
#[diesel(table_name = periods)]
#[diesel(check_for_backend(diesel::pg::Pg))]
struct PeriodRow {
    id: Uuid,
    period_from: NaiveDate,
    period_to: NaiveDate,
    status: String,
    locked_at: Option<Timestamp>,
    locked_by_user_id: Option<Uuid>,
    reopen_reason: Option<String>,
    created_at: Timestamp,
    updated_at: Timestamp,
}

fn enum_text<T: TextEnum>(text: &str) -> QueryResult<T> {
    T::parse(text).ok_or_else(|| {
        diesel::result::Error::DeserializationError(Box::new(io::Error::other(format!(
            "Invalid {} in VAT201 data",
            T::NAME
        ))))
    })
}

impl TryFrom<PeriodRow> for Vat201PeriodResponse {
    type Error = diesel::result::Error;

    fn try_from(row: PeriodRow) -> QueryResult<Self> {
        Ok(Self {
            id: row.id,
            period_from: row.period_from,
            period_to: row.period_to,
            status: enum_text(&row.status)?,
            locked_at: row.locked_at,
            locked_by_user_id: row.locked_by_user_id,
            reopen_reason: row.reopen_reason,
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }
}

impl TryFrom<(PeriodRow, Option<Value>)> for VatPeriod {
    type Error = diesel::result::Error;

    fn try_from((row, snapshot): (PeriodRow, Option<Value>)) -> QueryResult<Self> {
        Ok(Self {
            response: row.try_into()?,
            snapshot,
        })
    }
}

/// Serializes claim changes before reading period boundaries or filing membership.
pub fn serialize_changes(conn: &mut PgConnection, team: Uuid) -> QueryResult<()> {
    diesel::select(pg_advisory_xact_lock(hashtextextended(
        format!("vat201:{team}"),
        0_i64,
    )))
    .get_result::<Option<String>>(conn)?;
    Ok(())
}

pub fn periods(conn: &mut PgConnection, team: Uuid) -> QueryResult<Vec<Vat201PeriodResponse>> {
    periods::table
        .filter(periods::team_id.eq(team))
        .order((periods::period_from.desc(), periods::id.desc()))
        .select(PeriodRow::as_select())
        .load(conn)?
        .into_iter()
        .map(Vat201PeriodResponse::try_from)
        .collect()
}

pub fn by_id(conn: &mut PgConnection, team: Uuid, id: Uuid) -> QueryResult<Option<VatPeriod>> {
    periods::table
        .filter(periods::team_id.eq(team))
        .find(id)
        .select((PeriodRow::as_select(), periods::snapshot_json))
        .first::<(PeriodRow, Option<Value>)>(conn)
        .optional()?
        .map(VatPeriod::try_from)
        .transpose()
}

pub fn overlaps(
    conn: &mut PgConnection,
    team: Uuid,
    from: NaiveDate,
    to: NaiveDate,
) -> QueryResult<bool> {
    diesel::select(diesel::dsl::exists(
        periods::table
            .filter(periods::team_id.eq(team))
            .filter(periods::period_from.le(to))
            .filter(periods::period_to.ge(from)),
    ))
    .get_result(conn)
}

pub fn insert(
    conn: &mut PgConnection,
    from: NaiveDate,
    to: NaiveDate,
    now: Timestamp,
) -> QueryResult<Uuid> {
    diesel::insert_into(periods::table)
        .values((
            periods::id.eq(Uuid::new_v4()),
            periods::period_from.eq(from),
            periods::period_to.eq(to),
            periods::status.eq(Vat201PeriodStatus::Draft.as_str()),
            periods::created_at.eq(now),
            periods::updated_at.eq(now),
        ))
        .returning(periods::id)
        .get_result(conn)
}

pub fn lock(
    conn: &mut PgConnection,
    id: Uuid,
    actor: Uuid,
    snapshot: &Value,
    locked_at: Timestamp,
    updated_at: Timestamp,
) -> QueryResult<VatPeriod> {
    let row: (PeriodRow, Option<Value>) = diesel::update(periods::table.find(id))
        .set((
            periods::status.eq(Vat201PeriodStatus::Locked.as_str()),
            periods::snapshot_json.eq(snapshot),
            periods::locked_at.eq(locked_at),
            periods::locked_by_user_id.eq(actor),
            periods::updated_at.eq(updated_at),
        ))
        .returning((PeriodRow::as_returning(), periods::snapshot_json))
        .get_result(conn)?;
    VatPeriod::try_from(row)
}

pub fn reopen(conn: &mut PgConnection, id: Uuid, reason: &str, now: Timestamp) -> QueryResult<()> {
    diesel::update(periods::table.find(id))
        .set((
            periods::status.eq(Vat201PeriodStatus::Draft.as_str()),
            periods::reopen_reason.eq(reason),
            periods::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}

pub fn add_event(
    conn: &mut PgConnection,
    id: Uuid,
    actor: Uuid,
    action: Vat201PeriodEventAction,
    snapshot: Option<&Value>,
    reason: Option<&str>,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::insert_into(events::table)
        .values((
            events::id.eq(Uuid::new_v4()),
            events::period_id.eq(id),
            events::actor_user_id.eq(actor),
            events::action.eq(action.as_str()),
            events::snapshot_json.eq(snapshot),
            events::reason.eq(reason),
            events::created_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}

pub fn history(conn: &mut PgConnection, team: Uuid, id: Uuid) -> QueryResult<Vec<VatHistoryItem>> {
    let rows = events::table
        .inner_join(
            users::table.on(users::id
                .eq(events::actor_user_id)
                .and(users::team_id.eq(team))),
        )
        .filter(events::team_id.eq(team))
        .filter(events::period_id.eq(id))
        .order(events::created_at.desc())
        .select((
            events::id,
            events::action,
            users::display_name,
            users::email,
            events::created_at,
            events::reason,
        ))
        .load::<(
            Uuid,
            String,
            Option<String>,
            String,
            Timestamp,
            Option<String>,
        )>(conn)?;
    rows.into_iter()
        .map(|(id, action, display_name, email, created_at, reason)| {
            Ok(VatHistoryItem {
                id,
                action: enum_text(&action)?,
                actor: display_name.unwrap_or(email),
                created_at,
                reason,
            })
        })
        .collect()
}

/// Only an exact open return can carry late reports into its worksheet.
pub fn open_return(
    conn: &mut PgConnection,
    team: Uuid,
    start: NaiveDate,
    end: NaiveDate,
) -> QueryResult<Option<Uuid>> {
    periods::table
        .filter(periods::team_id.eq(team))
        .filter(periods::period_from.eq(start))
        .filter(periods::period_to.eq(end))
        .filter(periods::status.ne(Vat201PeriodStatus::Locked.as_str()))
        .select(periods::id)
        .first(conn)
        .optional()
}

// Resolve carry destinations and membership inside PostgreSQL. Large snapshots
// stay on the server, and a pending query only returns unfiled eligible rows.
const LOCKED_SOURCES: &str = "
    SELECT s.* FROM (
        SELECT p.id AS source_id, p.period_from, p.period_to, p.locked_at,
               p.snapshot_json->'document_ids' IS NOT NULL AS has_sales,
               p.snapshot_json->'control'->'purchases' IS NOT NULL AS has_purchases,
               p.snapshot_json->'control'->'purchase_ids' IS NOT NULL AS has_all_postings,
               (SELECT later.id FROM vat201_periods later
                WHERE later.team_id = $1 AND later.status <> 'locked'
                  AND later.period_from > p.period_to
                ORDER BY later.period_from LIMIT 1) AS target_id
        FROM vat201_periods p WHERE p.team_id = $1 AND p.status = 'locked'
    ) s WHERE $2::uuid IS NULL OR s.target_id = $2";

const SALE_CLAIMS: &str = "
    SELECT DISTINCT claim.id::uuid AS id FROM vat201_periods p
    CROSS JOIN LATERAL jsonb_array_elements_text(nullif(p.snapshot_json->'document_ids', 'null')) claim(id)
    WHERE p.team_id = $1 AND p.status = 'locked'";

const PURCHASE_CLAIMS: &str = "
    SELECT DISTINCT claim.id::uuid AS id FROM vat201_periods p
    CROSS JOIN LATERAL jsonb_array_elements_text(
        coalesce(nullif(p.snapshot_json->'control'->'purchase_ids', 'null'),
                 jsonb_path_query_array(p.snapshot_json->'control'->'purchases', '$[*].id'))
    ) claim(id)
    WHERE p.team_id = $1 AND p.status = 'locked'";

const SALES_IN_RANGES: &str = "
    SELECT i.id, i.invoice_number AS number, false AS credit, c.name AS party, i.issue_date AS date,
           i.subtotal_ex_vat AS amount_ex, i.vat_amount AS vat, i.vat_rate, i.created_at,
           s.source_id
    FROM ranges s JOIN tax_invoices i ON i.issue_date BETWEEN s.period_from AND s.period_to
    JOIN customers c ON c.id = i.customer_id AND c.team_id = i.team_id
    WHERE i.team_id = $1 AND NOT i.is_archive
    UNION ALL
    SELECT n.id, n.credit_note_number, true, c.name, n.issue_date,
           -n.subtotal_ex_vat, -n.vat_amount, n.vat_rate, n.created_at, s.source_id
    FROM ranges s JOIN credit_notes n ON n.issue_date BETWEEN s.period_from AND s.period_to
    JOIN tax_invoices i ON i.id = n.invoice_id AND i.team_id = n.team_id
    JOIN customers c ON c.id = i.customer_id AND c.team_id = i.team_id
    WHERE n.team_id = $1";

#[derive(QueryableByName)]
struct SalesRow {
    #[diesel(sql_type = SqlUuid)]
    id: Uuid,
    #[diesel(sql_type = Text)]
    number: String,
    #[diesel(sql_type = Bool)]
    credit: bool,
    #[diesel(sql_type = Text)]
    party: String,
    #[diesel(sql_type = Date)]
    date: NaiveDate,
    #[diesel(sql_type = Numeric)]
    amount_ex: Decimal,
    #[diesel(sql_type = Numeric)]
    vat: Decimal,
    #[diesel(sql_type = Numeric)]
    vat_rate: Decimal,
}

impl From<SalesRow> for VatDocument {
    fn from(row: SalesRow) -> Self {
        Self {
            id: row.id,
            number: row.number,
            credit: row.credit,
            party: row.party,
            date: row.date,
            amount_ex: row.amount_ex,
            vat: row.vat,
            supply_field: None,
            tax_field: None,
        }
        .classify(row.vat_rate)
    }
}

#[derive(QueryableByName)]
struct CurrentSale {
    #[diesel(embed)]
    document: SalesRow,
    #[diesel(sql_type = Bool)]
    claimed: bool,
}

pub fn sales(
    conn: &mut PgConnection,
    team: Uuid,
    start: NaiveDate,
    end: NaiveDate,
    honour_claims: bool,
) -> QueryResult<Vec<VatSale>> {
    let query = format!(
        "WITH ranges AS (SELECT $2::date AS period_from, $3::date AS period_to, NULL::uuid AS source_id),
              documents AS ({SALES_IN_RANGES}), claimed AS ({SALE_CLAIMS})
         SELECT d.*, $4 AND EXISTS (SELECT 1 FROM claimed c WHERE c.id = d.id) AS claimed
         FROM documents d ORDER BY d.date, d.number, d.id"
    );
    Ok(diesel::sql_query(query)
        .bind::<SqlUuid, _>(team)
        .bind::<Date, _>(start)
        .bind::<Date, _>(end)
        .bind::<Bool, _>(honour_claims)
        .load::<CurrentSale>(conn)?
        .into_iter()
        .map(|row| VatSale {
            document: row.document.into(),
            claimed: row.claimed,
        })
        .collect())
}

#[derive(QueryableByName)]
struct SourceRow {
    #[diesel(sql_type = SqlUuid)]
    source_id: Uuid,
    #[diesel(sql_type = Date)]
    source_from: NaiveDate,
    #[diesel(sql_type = Date)]
    source_to: NaiveDate,
    #[diesel(sql_type = Nullable<SqlUuid>)]
    target_id: Option<Uuid>,
}

#[derive(QueryableByName)]
struct PendingSale {
    #[diesel(embed)]
    document: SalesRow,
    #[diesel(embed)]
    source: SourceRow,
}

pub fn pending_sales(
    conn: &mut PgConnection,
    team: Uuid,
    target: Option<Uuid>,
) -> QueryResult<Vec<LateVatDocument>> {
    let query = format!(
        "WITH ranges AS ({LOCKED_SOURCES}), documents AS ({SALES_IN_RANGES}), claimed AS ({SALE_CLAIMS})
         SELECT d.*, s.period_from AS source_from, s.period_to AS source_to, s.target_id
         FROM documents d JOIN ranges s USING (source_id)
         WHERE (s.has_sales OR d.created_at > s.locked_at)
           AND NOT EXISTS (SELECT 1 FROM claimed c WHERE c.id = d.id)
         ORDER BY d.date, d.number, d.id"
    );
    Ok(diesel::sql_query(query)
        .bind::<SqlUuid, _>(team)
        .bind::<Nullable<SqlUuid>, _>(target)
        .load::<PendingSale>(conn)?
        .into_iter()
        .map(|row| {
            let d = VatDocument::from(row.document);
            LateVatDocument {
                id: d.id,
                number: d.number,
                credit: d.credit,
                party: d.party,
                date: d.date,
                amount_ex: d.amount_ex,
                vat: d.vat,
                supply_field: d.supply_field,
                tax_field: d.tax_field,
                source_id: row.source.source_id,
                source_from: row.source.source_from,
                source_to: row.source.source_to,
                target_id: row.source.target_id,
            }
        })
        .collect())
}

#[derive(QueryableByName)]
struct AmountRow {
    #[diesel(sql_type = Nullable<Numeric>)]
    amount: Option<Decimal>,
}

pub fn opening(conn: &mut PgConnection, team: Uuid, from: NaiveDate) -> QueryResult<Decimal> {
    let row = diesel::sql_query(
        "SELECT sum(l.credit_zar - l.debit_zar) AS amount
         FROM journal_entries j JOIN journal_lines l ON l.entry_id = j.id AND l.team_id = j.team_id
         JOIN accounts a ON a.id = l.account_id AND a.team_id = j.team_id
         WHERE j.team_id = $1 AND j.status <> 'draft' AND j.entry_date < $2 AND a.code = '2200'",
    )
    .bind::<SqlUuid, _>(team)
    .bind::<Date, _>(from)
    .get_result::<AmountRow>(conn)?;
    Ok(row
        .amount
        .filter(|amount| !amount.is_zero())
        .unwrap_or(ZERO_VAT))
}

const ENTRY_HEADER: &str = "
    j.id, j.journal_number AS number, j.memo, j.entry_date AS date,
    j.created_at, j.document_type, j.document_id, j.voided_by_id";

const ENTRY_AMOUNTS: &str = "
    sum(l.debit_zar) FILTER (WHERE a.code = '2200') AS debit,
    sum(l.credit_zar) FILTER (WHERE a.code = '2200') AS credit,
    bool_or(l.debit_zar > 0 AND a.type IN ('expense','asset')
            AND NOT a.is_bank AND a.code <> '2200') AS purchase";

const POSTED_LINES: &str = "
    JOIN journal_lines l ON l.entry_id = j.id AND l.team_id = j.team_id
    JOIN accounts a ON a.id = l.account_id AND a.team_id = j.team_id";

const IS_INPUT: &str = "
    e.debit > 0 AND e.credit = 0 AND (e.document_type = 'bill'
        OR (e.document_type = 'manual' AND e.purchase))";

#[derive(QueryableByName)]
struct ControlRow {
    #[diesel(sql_type = SqlUuid)]
    id: Uuid,
    #[diesel(sql_type = Nullable<Text>)]
    number: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    memo: Option<String>,
    #[diesel(sql_type = Date)]
    date: NaiveDate,
    #[diesel(sql_type = Numeric)]
    amount: Decimal,
}

impl From<ControlRow> for VatControlEntry {
    fn from(row: ControlRow) -> Self {
        Self {
            id: row.id,
            number: row.number,
            memo: row.memo,
            date: row.date,
            amount: row.amount,
        }
    }
}

#[derive(QueryableByName)]
struct EntryRow {
    #[diesel(embed)]
    entry: ControlRow,
    #[diesel(sql_type = VarChar)]
    document_type: JournalDocumentType,
    #[diesel(sql_type = Nullable<Bool>)]
    bank_only: Option<bool>,
    #[diesel(sql_type = Bool)]
    is_input: bool,
    #[diesel(sql_type = Bool)]
    claimed: bool,
    #[diesel(sql_type = Nullable<SqlUuid>)]
    voided_by_id: Option<Uuid>,
}

pub fn postings(
    conn: &mut PgConnection,
    team: Uuid,
    from: NaiveDate,
    to: NaiveDate,
    honour_claims: bool,
) -> QueryResult<Vec<VatPosting>> {
    let query = format!(
        "WITH claimed AS ({PURCHASE_CLAIMS}), entries AS (
            SELECT {ENTRY_HEADER}, {ENTRY_AMOUNTS},
                   bool_and(a.is_bank AND a.code NOT IN ('1130','1140','1150'))
                       FILTER (WHERE a.code <> '2200') AS bank_only
            FROM journal_entries j {POSTED_LINES}
            WHERE j.team_id = $1 AND j.status <> 'draft' AND j.entry_date BETWEEN $2 AND $3
            GROUP BY j.id HAVING bool_or(a.code = '2200')
        )
        SELECT e.id, e.number, e.memo, e.date, e.debit - e.credit AS amount, e.document_type,
               e.bank_only, {IS_INPUT} AS is_input, e.voided_by_id,
               $4 AND EXISTS (SELECT 1 FROM claimed c WHERE c.id = e.id) AS claimed
        FROM entries e ORDER BY e.date, e.created_at, e.id"
    );
    Ok(diesel::sql_query(query)
        .bind::<SqlUuid, _>(team)
        .bind::<Date, _>(from)
        .bind::<Date, _>(to)
        .bind::<Bool, _>(honour_claims)
        .load::<EntryRow>(conn)?
        .into_iter()
        .map(|row| VatPosting {
            entry: row.entry.into(),
            document_type: row.document_type,
            bank_only: row.bank_only.unwrap_or(false),
            is_input: row.is_input,
            claimed: row.claimed,
            voided_by_id: row.voided_by_id,
        })
        .collect())
}

#[derive(QueryableByName)]
struct PendingPosting {
    #[diesel(embed)]
    entry: ControlRow,
    #[diesel(embed)]
    source: SourceRow,
}

pub fn pending_purchases(
    conn: &mut PgConnection,
    team: Uuid,
    target: Option<Uuid>,
) -> QueryResult<Vec<LateVatPurchase>> {
    let query = format!(
        "WITH sources AS ({LOCKED_SOURCES}), claimed AS ({PURCHASE_CLAIMS}), entries AS (
            SELECT {ENTRY_HEADER}, {ENTRY_AMOUNTS},
                   s.source_id, s.period_from AS source_from, s.period_to AS source_to,
                   s.target_id, s.locked_at, s.has_purchases, s.has_all_postings,
                   c.id IS NOT NULL AS claimed, vc.id IS NOT NULL AS void_claimed
            FROM sources s JOIN journal_entries j ON j.entry_date BETWEEN s.period_from AND s.period_to
            {POSTED_LINES}
            LEFT JOIN claimed c ON c.id = j.id
            LEFT JOIN claimed vc ON vc.id = j.voided_by_id
            WHERE j.team_id = $1 AND j.status <> 'draft' AND j.document_type IN ('bill','manual')
              AND NOT EXISTS (SELECT 1 FROM journal_entries original
                              WHERE original.team_id = $1 AND original.voided_by_id = j.id)
              AND (c.id IS NULL OR (j.voided_by_id IS NOT NULL AND vc.id IS NULL))
            GROUP BY j.id, s.source_id, s.period_from, s.period_to, s.target_id,
                     s.locked_at, s.has_purchases, s.has_all_postings, c.id, vc.id
            HAVING bool_or(a.code = '2200')
        ), candidates AS (
            SELECT e.*, r.journal_number AS void_number, r.memo AS void_memo,
                   CASE WHEN e.has_purchases THEN true ELSE coalesce((
                       SELECT max(ev.created_at) FROM books_events ev
                       WHERE ev.team_id = $1 AND ev.document_id = e.document_id
                         AND ev.document_type = CASE WHEN e.document_type = 'bill' THEN 'bill' ELSE 'journal' END
                         AND (ev.action = 'posted' OR (e.document_type = 'bill' AND ev.action = 'created'))
                   ), e.created_at) > e.locked_at END AS late,
                   CASE WHEN e.has_all_postings THEN true ELSE coalesce((
                       SELECT max(ev.created_at) FROM books_events ev
                       WHERE ev.team_id = $1 AND ev.document_id = e.document_id
                         AND ev.document_type = CASE WHEN e.document_type = 'bill' THEN 'bill' ELSE 'journal' END
                         AND ev.action = 'voided'
                   ), r.created_at) > e.locked_at END AS late_void
            FROM entries e
            LEFT JOIN journal_entries r ON r.id = e.voided_by_id AND r.team_id = $1
            WHERE {IS_INPUT}
        )
        SELECT id, number, memo, date, debit - credit AS amount, source_id, source_from, source_to,
               target_id, created_at, id AS original_id, false AS reversal
        FROM candidates WHERE NOT claimed AND late
          AND NOT (has_purchases AND voided_by_id IS NOT NULL AND NOT coalesce(late_void, false))
        UNION ALL
        SELECT voided_by_id, void_number, void_memo, date, credit - debit, source_id, source_from,
               source_to, target_id, created_at, id, true
        FROM candidates WHERE voided_by_id IS NOT NULL AND NOT void_claimed
          AND (late_void OR (has_purchases AND claimed))
        ORDER BY date, created_at, original_id, reversal"
    );
    Ok(diesel::sql_query(query)
        .bind::<SqlUuid, _>(team)
        .bind::<Nullable<SqlUuid>, _>(target)
        .load::<PendingPosting>(conn)?
        .into_iter()
        .map(|row| LateVatPurchase {
            id: row.entry.id,
            number: row.entry.number,
            memo: row.entry.memo,
            date: row.entry.date,
            amount: row.entry.amount,
            source_id: row.source.source_id,
            source_from: row.source.source_from,
            source_to: row.source.source_to,
            target_id: row.source.target_id,
        })
        .collect())
}

pub fn visible_journals(
    conn: &mut PgConnection,
    team: Uuid,
    ids: &[Uuid],
    scope: JournalScope,
) -> QueryResult<HashSet<Uuid>> {
    Ok(journal_entries::table
        .filter(journal_entries::team_id.eq(team))
        .filter(journal_entries::id.eq_any(ids))
        .filter(journals::in_scope(scope))
        .select(journal_entries::id)
        .load(conn)?
        .into_iter()
        .collect())
}
