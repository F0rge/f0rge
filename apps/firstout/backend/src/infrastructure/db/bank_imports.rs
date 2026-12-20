//! Bank statements and their lines under tenant RLS.

use std::collections::HashMap;

use chrono::NaiveDate;
use diesel::{dsl::count_star, prelude::*};
use rust_decimal::Decimal;
use uuid::Uuid;

use super::schema::{
    bank_import_line_allocations as alloc, bank_import_lines as l, bank_imports as i,
    journal_entries as j, payments as p,
};
use crate::domain::{
    bank_csv::BankCsvLine,
    bank_imports::{BankImport, BankLine, BankLineAllocationResponse, BankStatementClosing},
    time::{Timestamp, UtcTimestamp},
};

#[derive(Queryable, Selectable)]
#[diesel(table_name = i)]
struct ImportRow {
    id: Uuid,
    filename: String,
    line_count: i32,
    account_id: Uuid,
    created_at: Timestamp,
    updated_at: Timestamp,
    closing_balance_zar: Option<Decimal>,
    closing_date: Option<NaiveDate>,
}

impl From<ImportRow> for BankImport {
    fn from(row: ImportRow) -> Self {
        Self {
            id: row.id,
            filename: row.filename,
            line_count: row.line_count,
            account_id: row.account_id,
            created_at: row.created_at,
            updated_at: row.updated_at,
            closing: BankStatementClosing {
                closing_balance_zar: row.closing_balance_zar,
                closing_date: row.closing_date,
            },
        }
    }
}

#[derive(Queryable, Selectable)]
#[diesel(table_name = l)]
struct LineRow {
    id: Uuid,
    import_id: Uuid,
    transaction_date: NaiveDate,
    description: String,
    reference: Option<String>,
    amount_zar: Decimal,
    matched_payment_id: Option<Uuid>,
    matched_journal_id: Option<Uuid>,
    excluded_at: Option<UtcTimestamp>,
}

impl From<LineRow> for BankLine {
    fn from(row: LineRow) -> Self {
        Self {
            id: row.id,
            import_id: row.import_id,
            transaction_date: row.transaction_date,
            description: row.description,
            reference: row.reference,
            amount_zar: row.amount_zar,
            matched_payment_id: row.matched_payment_id,
            matched_journal_id: row.matched_journal_id,
            excluded_at: row.excluded_at,
        }
    }
}

pub fn by_id(conn: &mut PgConnection, id: Uuid) -> QueryResult<Option<BankImport>> {
    i::table
        .find(id)
        .select(ImportRow::as_select())
        .first(conn)
        .optional()
        .map(|row| row.map(Into::into))
}

pub fn lock_import(conn: &mut PgConnection, id: Uuid) -> QueryResult<Option<BankImport>> {
    i::table
        .find(id)
        .select(ImportRow::as_select())
        .for_update()
        .first(conn)
        .optional()
        .map(|row| row.map(Into::into))
}

pub fn list(conn: &mut PgConnection) -> QueryResult<Vec<BankImport>> {
    i::table
        .order(i::created_at.desc())
        .select(ImportRow::as_select())
        .load(conn)
        .map(|rows| rows.into_iter().map(Into::into).collect())
}

pub fn insert(
    conn: &mut PgConnection,
    import: &BankImport,
    lines: &[BankCsvLine],
) -> QueryResult<()> {
    diesel::insert_into(i::table)
        .values((
            i::id.eq(import.id),
            i::filename.eq(&import.filename),
            i::line_count.eq(import.line_count),
            i::account_id.eq(import.account_id),
            i::created_at.eq(import.created_at),
            i::updated_at.eq(import.updated_at),
            i::closing_date.eq(import.closing.closing_date),
            i::closing_balance_zar.eq(import.closing.closing_balance_zar),
        ))
        .execute(conn)?;
    // Bound parameters stay below the PostgreSQL statement limit for large statements.
    for lines in lines.chunks(4_000) {
        let rows: Vec<_> = lines
            .iter()
            .map(|line| {
                (
                    l::id.eq(Uuid::new_v4()),
                    l::import_id.eq(import.id),
                    l::transaction_date.eq(line.transaction_date),
                    l::description.eq(&line.description),
                    l::reference.eq(&line.reference),
                    l::amount_zar.eq(line.amount_zar),
                    l::created_at.eq(import.created_at),
                    l::updated_at.eq(import.created_at),
                )
            })
            .collect();
        diesel::insert_into(l::table).values(&rows).execute(conn)?;
    }
    Ok(())
}

pub fn set_closing(
    conn: &mut PgConnection,
    id: Uuid,
    closing: BankStatementClosing,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(i::table.find(id))
        .set((
            i::closing_date.eq(closing.closing_date),
            i::closing_balance_zar.eq(closing.closing_balance_zar),
            i::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}

pub fn latest_closing(
    conn: &mut PgConnection,
    account_id: Uuid,
) -> QueryResult<Option<(NaiveDate, Decimal)>> {
    i::table
        .filter(i::account_id.eq(account_id))
        .filter(i::closing_date.is_not_null())
        .filter(i::closing_balance_zar.is_not_null())
        .order((i::closing_date.desc(), i::created_at.desc(), i::id))
        .select((
            i::closing_date.assume_not_null(),
            i::closing_balance_zar.assume_not_null(),
        ))
        .first(conn)
        .optional()
}

pub type LineKey = (NaiveDate, Decimal, String, Option<String>);

pub fn imported_line_counts(
    conn: &mut PgConnection,
    account_id: Uuid,
    dates: &[NaiveDate],
) -> QueryResult<HashMap<LineKey, i64>> {
    l::table
        .inner_join(i::table.on(i::id.eq(l::import_id).and(i::team_id.eq(l::team_id))))
        .filter(i::account_id.eq(account_id))
        .filter(l::transaction_date.eq_any(dates))
        .group_by((
            l::transaction_date,
            l::amount_zar,
            l::description,
            l::reference,
        ))
        .select((
            (
                l::transaction_date,
                l::amount_zar,
                l::description,
                l::reference,
            ),
            count_star(),
        ))
        .load::<(LineKey, i64)>(conn)
        .map(|rows| rows.into_iter().collect())
}

pub fn delete(conn: &mut PgConnection, id: Uuid) -> QueryResult<()> {
    diesel::delete(i::table.find(id)).execute(conn)?;
    Ok(())
}

pub fn lock_and_count_matches(conn: &mut PgConnection, import_id: Uuid) -> QueryResult<usize> {
    let rows = l::table
        .filter(l::import_id.eq(import_id))
        .order(l::id)
        .for_update()
        .select((l::matched_payment_id, l::matched_journal_id))
        .load::<(Option<Uuid>, Option<Uuid>)>(conn)?;
    Ok(rows
        .iter()
        .filter(|(payment, journal)| payment.is_some() || journal.is_some())
        .count())
}

pub fn lines(conn: &mut PgConnection, import_id: Uuid) -> QueryResult<Vec<BankLine>> {
    l::table
        .filter(l::import_id.eq(import_id))
        .order(l::transaction_date)
        .select(LineRow::as_select())
        .load(conn)
        .map(|rows| rows.into_iter().map(Into::into).collect())
}

pub fn line(conn: &mut PgConnection, import_id: Uuid, id: Uuid) -> QueryResult<Option<BankLine>> {
    l::table
        .find(id)
        .filter(l::import_id.eq(import_id))
        .select(LineRow::as_select())
        .first(conn)
        .optional()
        .map(|row| row.map(Into::into))
}

pub fn line_for_matching(
    conn: &mut PgConnection,
    import_id: Uuid,
    id: Uuid,
) -> QueryResult<Option<(BankLine, Uuid)>> {
    l::table
        .inner_join(i::table.on(i::id.eq(l::import_id).and(i::team_id.eq(l::team_id))))
        .filter(l::id.eq(id))
        .filter(l::import_id.eq(import_id))
        .select((LineRow::as_select(), i::account_id))
        .first::<(LineRow, Uuid)>(conn)
        .optional()
        .map(|row| row.map(|(line, account)| (line.into(), account)))
}

pub fn lock_line(
    conn: &mut PgConnection,
    import_id: Option<Uuid>,
    id: Uuid,
) -> QueryResult<Option<BankLine>> {
    let query = l::table.find(id).select(LineRow::as_select()).for_update();
    let row = if let Some(import_id) = import_id {
        query.filter(l::import_id.eq(import_id)).first(conn)
    } else {
        query.first(conn)
    };
    row.optional().map(|row| row.map(Into::into))
}

pub fn unmatched(
    conn: &mut PgConnection,
    account_id: Option<Uuid>,
) -> QueryResult<Vec<(BankLine, Uuid)>> {
    let mut query = l::table
        .inner_join(i::table.on(i::id.eq(l::import_id).and(i::team_id.eq(l::team_id))))
        .filter(l::matched_payment_id.is_null())
        .filter(l::matched_journal_id.is_null())
        .filter(l::excluded_at.is_null())
        .order(l::transaction_date.desc())
        .select((LineRow::as_select(), i::account_id))
        .into_boxed();
    if let Some(account) = account_id {
        query = query.filter(i::account_id.eq(account));
    }
    query
        .load::<(LineRow, Uuid)>(conn)
        .map(|rows| rows.into_iter().map(|(row, id)| (row.into(), id)).collect())
}

pub fn unmatched_counts(conn: &mut PgConnection) -> QueryResult<HashMap<Uuid, i64>> {
    l::table
        .inner_join(i::table.on(i::id.eq(l::import_id).and(i::team_id.eq(l::team_id))))
        .filter(l::matched_payment_id.is_null())
        .filter(l::matched_journal_id.is_null())
        .filter(l::excluded_at.is_null())
        .group_by(i::account_id)
        .select((i::account_id, count_star()))
        .load::<(Uuid, i64)>(conn)
        .map(|rows| rows.into_iter().collect())
}

#[derive(QueryableByName)]
pub struct ImportCounts {
    #[diesel(sql_type = diesel::sql_types::Uuid)]
    pub import_id: Uuid,
    #[diesel(sql_type = diesel::sql_types::BigInt)]
    pub matched: i64,
    #[diesel(sql_type = diesel::sql_types::BigInt)]
    pub excluded: i64,
}

pub fn import_counts(conn: &mut PgConnection) -> QueryResult<HashMap<Uuid, ImportCounts>> {
    diesel::sql_query("SELECT import_id,
        count(*) FILTER (WHERE matched_payment_id IS NOT NULL OR matched_journal_id IS NOT NULL) AS matched,
        count(*) FILTER (WHERE excluded_at IS NOT NULL) AS excluded
        FROM bank_import_lines GROUP BY import_id")
        .load::<ImportCounts>(conn)
        .map(|rows| rows.into_iter().map(|row| (row.import_id, row)).collect())
}

pub fn set_exclusion(
    conn: &mut PgConnection,
    id: Uuid,
    value: Option<UtcTimestamp>,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(l::table.find(id))
        .set((l::excluded_at.eq(value), l::updated_at.eq(now)))
        .execute(conn)?;
    Ok(())
}

pub fn link_payment(
    conn: &mut PgConnection,
    id: Uuid,
    payment: Uuid,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(l::table.find(id))
        .set((l::matched_payment_id.eq(payment), l::updated_at.eq(now)))
        .execute(conn)?;
    Ok(())
}

pub fn link_journal(
    conn: &mut PgConnection,
    id: Uuid,
    journal: Uuid,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(l::table.find(id))
        .set((l::matched_journal_id.eq(journal), l::updated_at.eq(now)))
        .execute(conn)?;
    Ok(())
}

pub fn unlink(conn: &mut PgConnection, id: Uuid, now: Timestamp) -> QueryResult<()> {
    diesel::delete(alloc::table.filter(alloc::line_id.eq(id))).execute(conn)?;
    diesel::update(l::table.find(id))
        .set((
            l::matched_payment_id.eq(None::<Uuid>),
            l::matched_journal_id.eq(None::<Uuid>),
            l::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}

pub fn add_allocation(
    conn: &mut PgConnection,
    line: Uuid,
    payment: Uuid,
    amount: Decimal,
    number: &str,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::insert_into(alloc::table)
        .values((
            alloc::id.eq(Uuid::new_v4()),
            alloc::line_id.eq(line),
            alloc::payment_id.eq(payment),
            alloc::document_number.eq(number),
            alloc::amount_zar.eq(amount),
            alloc::created_at.eq(now),
            alloc::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}

pub fn allocations(
    conn: &mut PgConnection,
    ids: &[Uuid],
) -> QueryResult<HashMap<Uuid, Vec<BankLineAllocationResponse>>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = alloc::table
        .filter(alloc::line_id.eq_any(ids))
        .select((
            alloc::line_id,
            alloc::payment_id,
            alloc::amount_zar,
            alloc::document_number,
        ))
        .load::<(Uuid, Uuid, Decimal, String)>(conn)?;
    let mut found = HashMap::<_, Vec<_>>::new();
    for (line_id, payment_id, amount_zar, number) in rows {
        found
            .entry(line_id)
            .or_default()
            .push(BankLineAllocationResponse {
                payment_id,
                amount_zar,
                document_number: Some(number),
                payment_number: None,
            });
    }
    Ok(found)
}

pub fn payment_numbers(
    conn: &mut PgConnection,
    ids: &[Uuid],
) -> QueryResult<HashMap<Uuid, String>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    p::table
        .filter(p::id.eq_any(ids))
        .select((p::id, p::payment_number))
        .load(conn)
        .map(|rows| rows.into_iter().collect())
}

pub struct MatchedJournal {
    pub number: Option<String>,
    pub source: Option<String>,
}

pub fn matched_journals(
    conn: &mut PgConnection,
    ids: &[Uuid],
) -> QueryResult<HashMap<Uuid, MatchedJournal>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    j::table
        .filter(j::id.eq_any(ids))
        .select((j::id, j::journal_number, j::source))
        .load::<(Uuid, Option<String>, Option<String>)>(conn)
        .map(|rows| {
            rows.into_iter()
                .map(|(id, number, source)| (id, MatchedJournal { number, source }))
                .collect()
        })
}
