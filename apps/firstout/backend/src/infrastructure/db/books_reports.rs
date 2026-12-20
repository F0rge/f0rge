//! Books read queries. Journal visibility always uses the posting service's scope.

use chrono::NaiveDate;
use diesel::{
    PgConnection,
    dsl::{sql, sum},
    prelude::*,
    sql_types::{Array, BigInt, Bool, Date, Nullable, Numeric, Text, Uuid as SqlUuid},
};
use rust_decimal::Decimal;
use uuid::Uuid;

use super::{
    journals,
    schema::{journal_entries as j, journal_lines as l},
};
use crate::domain::{
    books_reports::{AccountLedgerRow, ClearingDay, LedgerMonth, ReconciliationProgress},
    journals::{JournalDocumentType, JournalScope, JournalStatus},
};

/// The twelve chart months plus one bucket for the balances standing before them.
pub fn ledger_months(
    conn: &mut PgConnection,
    start: NaiveDate,
    end: NaiveDate,
    opening_month: NaiveDate,
    scope: JournalScope,
) -> QueryResult<Vec<LedgerMonth>> {
    let month =
        sql::<Date>("greatest(date_trunc('month', journal_entries.entry_date::timestamp)::date, ")
            .bind::<Date, _>(opening_month)
            .sql(")");
    let debit = sql::<Nullable<Numeric>>(
        "sum(journal_lines.debit_zar) FILTER (WHERE journal_entries.entry_date >= ",
    )
    .bind::<Date, _>(start)
    .sql(")");
    let credit = sql::<Nullable<Numeric>>(
        "sum(journal_lines.credit_zar) FILTER (WHERE journal_entries.entry_date >= ",
    )
    .bind::<Date, _>(start)
    .sql(")");
    let rows = l::table
        .inner_join(j::table.on(j::id.eq(l::entry_id)))
        .filter(j::status.ne(JournalStatus::Draft))
        .filter(j::entry_date.le(end))
        .filter(journals::in_scope(scope))
        .group_by(sql::<(SqlUuid, Date)>("1, 2"))
        .select((
            sql::<SqlUuid>("journal_lines.account_id"),
            month,
            sum(l::debit_zar - l::credit_zar),
            debit,
            credit,
        ))
        .load::<(
            Uuid,
            NaiveDate,
            Option<Decimal>,
            Option<Decimal>,
            Option<Decimal>,
        )>(conn)?;
    Ok(rows
        .into_iter()
        .map(
            |(account_id, month, net, period_debit, period_credit)| LedgerMonth {
                account_id,
                month,
                net: net.unwrap_or_default(),
                period_debit,
                period_credit,
            },
        )
        .collect())
}

/// Only the clearing accounts need a daily balance history to date the current non-zero run.
pub fn clearing_days(
    conn: &mut PgConnection,
    end: NaiveDate,
    ids: &[Uuid],
    scope: JournalScope,
) -> QueryResult<Vec<ClearingDay>> {
    let rows = l::table
        .inner_join(j::table.on(j::id.eq(l::entry_id)))
        .filter(l::account_id.eq_any(ids))
        .filter(j::status.ne(JournalStatus::Draft))
        .filter(j::entry_date.le(end))
        .filter(journals::in_scope(scope))
        .group_by(sql::<(SqlUuid, Date)>("1, 2"))
        .order(sql::<Date>("journal_entries.entry_date"))
        .select((
            sql::<SqlUuid>("journal_lines.account_id"),
            sql::<Date>("journal_entries.entry_date"),
            sum(l::debit_zar - l::credit_zar),
        ))
        .load::<(Uuid, NaiveDate, Option<Decimal>)>(conn)?;
    Ok(rows
        .into_iter()
        .map(|(account_id, date, net)| ClearingDay {
            account_id,
            date,
            net: net.unwrap_or_default(),
        })
        .collect())
}

pub fn late_journals(
    conn: &mut PgConnection,
    start: NaiveDate,
    end: NaiveDate,
    scope: JournalScope,
) -> QueryResult<Vec<(Uuid, i64)>> {
    j::table.filter(j::status.ne(JournalStatus::Draft))
        .filter(j::entry_date.between(start, end)).filter(journals::in_scope(scope))
        .filter(sql::<Bool>(
            "date_trunc('month', timezone('Africa/Johannesburg', timezone('UTC', coalesce(
                (SELECT min(e.created_at) FROM books_events e
                 WHERE e.team_id = journal_entries.team_id AND e.document_type = 'journal'
                   AND e.document_id = journal_entries.id AND e.action = 'posted'),
                journal_entries.created_at)))) > date_trunc('month', journal_entries.entry_date::timestamp)"
        ))
        .order((j::entry_date, j::id)).limit(20)
        .select((j::id, sql::<BigInt>("count(*) OVER ()"))).load(conn)
}

#[derive(QueryableByName)]
struct BankProgress {
    #[diesel(sql_type = Text)]
    code: String,
    #[diesel(sql_type = Text)]
    name: String,
    #[diesel(sql_type = Nullable<Date>)]
    last_imported: Option<NaiveDate>,
    #[diesel(sql_type = Nullable<Date>)]
    first_unmatched: Option<NaiveDate>,
    #[diesel(sql_type = Nullable<Date>)]
    matched_through: Option<NaiveDate>,
}

pub fn bank_progress(
    conn: &mut PgConnection,
    team: Uuid,
    end: NaiveDate,
    clearing: &[&str],
) -> QueryResult<Vec<ReconciliationProgress>> {
    Ok(diesel::sql_query(
        "WITH lines AS (
            SELECT i.account_id, l.transaction_date AS day,
                min(l.transaction_date) FILTER (WHERE l.matched_payment_id IS NULL
                    AND l.matched_journal_id IS NULL AND l.excluded_at IS NULL)
                    OVER (PARTITION BY i.account_id) AS gap
            FROM bank_imports i JOIN bank_import_lines l ON l.import_id = i.id AND l.team_id = i.team_id
            WHERE i.team_id = $1 AND l.transaction_date <= $2
        )
        SELECT a.code, a.name, max(day) AS last_imported, min(gap) AS first_unmatched,
               max(day) FILTER (WHERE gap IS NULL OR day < gap) AS matched_through
        FROM accounts a LEFT JOIN lines ON a.id = lines.account_id
        WHERE a.team_id = $1 AND a.is_bank AND NOT a.is_archived AND a.code <> ALL($3)
        GROUP BY a.id ORDER BY a.code",
    ).bind::<SqlUuid,_>(team).bind::<Date,_>(end).bind::<Array<Text>,_>(clearing)
    .load::<BankProgress>(conn)?.into_iter().map(|row| ReconciliationProgress {
        code: row.code, name: row.name, last_imported: row.last_imported, first_unmatched: row.first_unmatched, matched_through: row.matched_through,
    }).collect())
}

pub fn opening_balance(
    conn: &mut PgConnection,
    account_id: Uuid,
    start: NaiveDate,
    scope: JournalScope,
) -> QueryResult<Decimal> {
    Ok(l::table
        .inner_join(j::table.on(j::id.eq(l::entry_id)))
        .filter(l::account_id.eq(account_id))
        .filter(j::status.ne(JournalStatus::Draft))
        .filter(j::entry_date.lt(start))
        .filter(journals::in_scope(scope))
        .select(sum(l::debit_zar - l::credit_zar))
        .first::<Option<Decimal>>(conn)?
        .unwrap_or_default())
}

#[derive(QueryableByName)]
struct PostingRow {
    #[diesel(sql_type = SqlUuid)]
    line_id: Uuid,
    #[diesel(sql_type = SqlUuid)]
    entry_id: Uuid,
    #[diesel(sql_type = Date)]
    entry_date: NaiveDate,
    #[diesel(sql_type = Nullable<Text>)]
    journal_number: Option<String>,
    #[diesel(sql_type = diesel::sql_types::VarChar)]
    document_type: JournalDocumentType,
    #[diesel(sql_type = SqlUuid)]
    document_id: Uuid,
    #[diesel(sql_type = Nullable<Text>)]
    document_number: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    source: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    party: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    memo: Option<String>,
    #[diesel(sql_type = diesel::sql_types::VarChar)]
    status: JournalStatus,
    #[diesel(sql_type = Numeric)]
    debit_zar: Decimal,
    #[diesel(sql_type = Numeric)]
    credit_zar: Decimal,
    #[diesel(sql_type = Nullable<Bool>)]
    reconciled: Option<bool>,
}

pub fn account_postings(
    conn: &mut PgConnection,
    account_id: Uuid,
    start: NaiveDate,
    end: NaiveDate,
    is_bank: bool,
    scope: JournalScope,
) -> QueryResult<Vec<AccountLedgerRow>> {
    let ids = l::table
        .inner_join(j::table.on(j::id.eq(l::entry_id)))
        .filter(l::account_id.eq(account_id))
        .filter(j::status.ne(JournalStatus::Draft))
        .filter(j::entry_date.between(start, end))
        .filter(journals::in_scope(scope))
        .select(l::id)
        .load::<Uuid>(conn)?;
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let rows = diesel::sql_query(
        "SELECT l.id AS line_id, j.id AS entry_id, j.entry_date, j.journal_number, j.document_type, j.document_id,
                coalesce(i.invoice_number, cn.credit_note_number, b.bill_number, p.payment_number, j.journal_number) AS document_number,
                j.source, coalesce(c.name, s.name) AS party, j.memo, j.status, l.debit_zar, l.credit_zar,
                CASE WHEN $2 THEN coalesce(p.is_reconciled, false) OR EXISTS (
                    SELECT 1 FROM bank_import_lines bl WHERE bl.team_id = j.team_id AND bl.matched_journal_id = j.id
                ) END AS reconciled
         FROM journal_lines l JOIN journal_entries j ON j.id = l.entry_id AND j.team_id = l.team_id
         LEFT JOIN tax_invoices i ON j.document_type = 'invoice' AND i.id = j.document_id AND i.team_id = j.team_id
         LEFT JOIN credit_notes cn ON j.document_type = 'credit_note' AND cn.id = j.document_id AND cn.team_id = j.team_id
         LEFT JOIN bills b ON j.document_type = 'bill' AND b.id = j.document_id AND b.team_id = j.team_id
         LEFT JOIN payments p ON j.document_type = 'payment' AND p.id = j.document_id AND p.team_id = j.team_id
         LEFT JOIN tax_invoices pi ON pi.id = coalesce(i.id, cn.invoice_id, p.invoice_id) AND pi.team_id = j.team_id
         LEFT JOIN bills pb ON pb.id = coalesce(b.id, p.bill_id) AND pb.team_id = j.team_id
         LEFT JOIN customers c ON c.id = coalesce(pi.customer_id, p.customer_id) AND c.team_id = j.team_id
         LEFT JOIN suppliers s ON s.id = coalesce(pb.supplier_id, p.supplier_id) AND s.team_id = j.team_id
         WHERE l.id = ANY($1)
         ORDER BY j.entry_date, j.created_at, j.journal_number, j.id, l.id",
    ).bind::<Array<SqlUuid>,_>(ids).bind::<Bool,_>(is_bank).load::<PostingRow>(conn)?;
    Ok(rows
        .into_iter()
        .map(|row| AccountLedgerRow {
            line_id: row.line_id,
            entry_id: row.entry_id,
            entry_date: row.entry_date,
            journal_number: row.journal_number,
            document_type: row.document_type,
            document_id: row.document_id,
            document_number: row.document_number,
            source: row.source,
            party: row.party,
            memo: row.memo,
            status: row.status,
            debit_zar: row.debit_zar,
            credit_zar: row.credit_zar,
            balance_zar: Decimal::ZERO,
            reconciled: row.reconciled,
        })
        .collect())
}
