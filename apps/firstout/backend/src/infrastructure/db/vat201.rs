//! VAT201 periods, snapshot history and posted VAT source rows.

use std::{collections::HashSet, io};

use chrono::NaiveDate;
use diesel::{
    PgConnection,
    prelude::*,
    sql_types::{
        Bool, Date, Nullable, Numeric, Text, Timestamp as SqlTimestamp, Uuid as SqlUuid, VarChar,
    },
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
        Vat201PeriodEventAction, Vat201PeriodResponse, Vat201PeriodStatus, VatDocument, VatPeriod,
        VatPosting, VatSale, ZERO_VAT,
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
    snapshot_json: Option<Value>,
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

impl TryFrom<PeriodRow> for VatPeriod {
    type Error = diesel::result::Error;

    fn try_from(row: PeriodRow) -> QueryResult<Self> {
        Ok(Self {
            response: Vat201PeriodResponse {
                id: row.id,
                period_from: row.period_from,
                period_to: row.period_to,
                status: enum_text(&row.status)?,
                locked_at: row.locked_at,
                locked_by_user_id: row.locked_by_user_id,
                reopen_reason: row.reopen_reason,
                created_at: row.created_at,
                updated_at: row.updated_at,
            },
            snapshot: row.snapshot_json,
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

pub fn periods(conn: &mut PgConnection, team: Uuid) -> QueryResult<Vec<VatPeriod>> {
    periods::table
        .filter(periods::team_id.eq(team))
        .order((periods::period_from.desc(), periods::id.desc()))
        .select(PeriodRow::as_select())
        .load(conn)?
        .into_iter()
        .map(VatPeriod::try_from)
        .collect()
}

pub fn by_id(conn: &mut PgConnection, team: Uuid, id: Uuid) -> QueryResult<Option<VatPeriod>> {
    periods::table
        .filter(periods::team_id.eq(team))
        .find(id)
        .select(PeriodRow::as_select())
        .first(conn)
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
    let row = diesel::update(periods::table.find(id))
        .set((
            periods::status.eq(Vat201PeriodStatus::Locked.as_str()),
            periods::snapshot_json.eq(snapshot),
            periods::locked_at.eq(locked_at),
            periods::locked_by_user_id.eq(actor),
            periods::updated_at.eq(updated_at),
        ))
        .returning(PeriodRow::as_returning())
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
    #[diesel(sql_type = SqlTimestamp)]
    created_at: Timestamp,
}

pub fn sales(
    conn: &mut PgConnection,
    team: Uuid,
    start: NaiveDate,
    end: NaiveDate,
) -> QueryResult<Vec<VatSale>> {
    let rows = diesel::sql_query(
        "SELECT i.id, i.invoice_number AS number, false AS credit, c.name AS party, i.issue_date AS date,
                i.subtotal_ex_vat AS amount_ex, i.vat_amount AS vat, i.vat_rate, i.created_at
         FROM tax_invoices i JOIN customers c ON c.id = i.customer_id AND c.team_id = i.team_id
         WHERE i.team_id = $1 AND NOT i.is_archive AND i.issue_date BETWEEN $2 AND $3
         UNION ALL
         SELECT n.id, n.credit_note_number, true, c.name, n.issue_date,
                -n.subtotal_ex_vat, -n.vat_amount, n.vat_rate, n.created_at
         FROM credit_notes n JOIN tax_invoices i ON i.id = n.invoice_id AND i.team_id = n.team_id
         JOIN customers c ON c.id = i.customer_id AND c.team_id = i.team_id
         WHERE n.team_id = $1 AND n.issue_date BETWEEN $2 AND $3
         ORDER BY date, number, id",
    ).bind::<SqlUuid,_>(team).bind::<Date,_>(start).bind::<Date,_>(end).load::<SalesRow>(conn)?;
    Ok(rows
        .into_iter()
        .map(|row| VatSale {
            document: VatDocument {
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
            .classify(row.vat_rate),
            created_at: row.created_at,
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

#[derive(QueryableByName)]
struct EntryRow {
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
    #[diesel(sql_type = VarChar)]
    document_type: JournalDocumentType,
    #[diesel(sql_type = Nullable<Bool>)]
    bank_only: Option<bool>,
    #[diesel(sql_type = Bool)]
    is_input: bool,
    #[diesel(sql_type = Bool)]
    is_reversal: bool,
    #[diesel(sql_type = SqlTimestamp)]
    posted_at: Timestamp,
    #[diesel(sql_type = Nullable<SqlUuid>)]
    voided_by_id: Option<Uuid>,
    #[diesel(sql_type = Nullable<Text>)]
    void_number: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    void_memo: Option<String>,
    #[diesel(sql_type = Nullable<SqlTimestamp>)]
    voided_at: Option<Timestamp>,
}

pub fn postings(
    conn: &mut PgConnection,
    team: Uuid,
    from: NaiveDate,
    to: NaiveDate,
) -> QueryResult<Vec<VatPosting>> {
    Ok(diesel::sql_query(
        "WITH entries AS (
            SELECT j.id, j.journal_number AS number, j.memo, j.entry_date AS date, j.created_at,
                   j.document_type, j.document_id, j.voided_by_id,
                   sum(l.debit_zar) FILTER (WHERE a.code = '2200') AS debit,
                   sum(l.credit_zar) FILTER (WHERE a.code = '2200') AS credit,
                   bool_and(a.is_bank AND a.code NOT IN ('1130','1140','1150'))
                       FILTER (WHERE a.code <> '2200') AS bank_only,
                   bool_or(l.debit_zar > 0 AND a.type IN ('expense','asset') AND NOT a.is_bank AND a.code <> '2200') AS purchase
            FROM journal_entries j JOIN journal_lines l ON l.entry_id = j.id AND l.team_id = j.team_id
            JOIN accounts a ON a.id = l.account_id AND a.team_id = j.team_id
            WHERE j.team_id = $1 AND j.status <> 'draft' AND j.entry_date BETWEEN $2 AND $3
            GROUP BY j.id HAVING bool_or(a.code = '2200')
        )
        SELECT e.id, e.number, e.memo, e.date, e.debit - e.credit AS amount, e.document_type, e.bank_only,
               e.debit > 0 AND e.credit = 0 AND (e.document_type = 'bill' OR (e.document_type = 'manual' AND e.purchase)) AS is_input,
               EXISTS (SELECT 1 FROM journal_entries orig WHERE orig.team_id = $1 AND orig.voided_by_id = e.id) AS is_reversal,
               coalesce((SELECT max(ev.created_at) FROM books_events ev
                   WHERE ev.team_id = $1 AND ev.document_id = e.document_id
                   AND ev.document_type = CASE WHEN e.document_type = 'bill' THEN 'bill' ELSE 'journal' END
                   AND (ev.action = 'posted' OR (e.document_type = 'bill' AND ev.action = 'created'))
               ), e.created_at) AS posted_at,
               e.voided_by_id, r.journal_number AS void_number, r.memo AS void_memo,
               coalesce((SELECT max(ev.created_at) FROM books_events ev
                   WHERE ev.team_id = $1 AND ev.document_id = e.document_id
                   AND ev.document_type = CASE WHEN e.document_type = 'bill' THEN 'bill' ELSE 'journal' END
                   AND ev.action = 'voided'
               ), r.created_at) AS voided_at
        FROM entries e LEFT JOIN journal_entries r ON r.id = e.voided_by_id AND r.team_id = $1
        ORDER BY e.date, e.created_at, e.id",
    ).bind::<SqlUuid,_>(team).bind::<Date,_>(from).bind::<Date,_>(to)
    .load::<EntryRow>(conn)?.into_iter().map(|row| VatPosting {
        entry: crate::domain::vat201::VatControlEntry { id: row.id, number: row.number, memo: row.memo, date: row.date, amount: row.amount },
        document_type: row.document_type, bank_only: row.bank_only.unwrap_or(false), is_input: row.is_input,
        is_reversal: row.is_reversal, posted_at: row.posted_at, voided_by_id: row.voided_by_id,
        void_number: row.void_number, void_memo: row.void_memo, voided_at: row.voided_at,
    }).collect())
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
