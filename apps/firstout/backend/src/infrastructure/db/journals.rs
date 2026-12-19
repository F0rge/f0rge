//! `journal_entries` and `journal_lines`.

use std::collections::HashMap;

use chrono::{Datelike, Months, NaiveDate};
use diesel::{dsl::sql, expression::SqlLiteral, pg::Pg, prelude::*, sql_types::Bool};
use rust_decimal::Decimal;
use uuid::Uuid;

use super::schema::{accounts, bank_import_lines, journal_entries, journal_lines};
use crate::domain::{
    journals::{
        AccountAmount, Journal, JournalDocumentType, JournalLine, JournalScope, JournalStatus,
        NewJournal, ReversedJournal,
    },
    page::{Page, PageParams},
    time::Timestamp,
};

/// A journal without a line on Inventory, or a supplier bill. Its own names for the tables
/// inside, so a query that joins `journal_lines` and `accounts` itself can use it too.
const WITHOUT_STOCK_COST: &str = "(journal_entries.document_type = 'bill' OR NOT EXISTS (\
    SELECT 1 FROM journal_lines AS stock_line \
    JOIN accounts AS stock_account ON stock_account.id = stock_line.account_id \
    WHERE stock_line.entry_id = journal_entries.id \
    AND stock_line.team_id = journal_entries.team_id \
    AND stock_account.team_id = journal_entries.team_id \
    AND stock_account.code = '1300'))";

/// The one filter of every query that reads journals for a person: `.filter(in_scope(scope))`
/// on any query with `journal_entries` in it.
pub fn in_scope(scope: JournalScope) -> SqlLiteral<Bool> {
    sql(match scope {
        JournalScope::All => "TRUE",
        JournalScope::WithoutStockCost => WITHOUT_STOCK_COST,
    })
}

#[derive(Queryable, Selectable)]
#[diesel(table_name = journal_entries)]
#[diesel(check_for_backend(Pg))]
struct EntryRow {
    id: Uuid,
    document_type: JournalDocumentType,
    document_id: Uuid,
    memo: Option<String>,
    status: JournalStatus,
    source: Option<String>,
    journal_number: Option<String>,
    entry_date: NaiveDate,
    voided_by_id: Option<Uuid>,
    created_at: Timestamp,
}

impl EntryRow {
    fn with_lines(self, lines: Vec<JournalLine>) -> Journal {
        Journal {
            id: self.id,
            document_type: self.document_type,
            document_id: self.document_id,
            memo: self.memo,
            status: self.status,
            source: self.source,
            journal_number: self.journal_number,
            entry_date: self.entry_date,
            voided_by_id: self.voided_by_id,
            created_at: self.created_at,
            lines,
        }
    }
}

/// Adds the lines, in the order they were written: no column holds it, so they are read
/// without a join, which could reorder them.
fn load_lines(conn: &mut PgConnection, entries: Vec<EntryRow>) -> QueryResult<Vec<Journal>> {
    if entries.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<Uuid> = entries.iter().map(|entry| entry.id).collect();
    let rows: Vec<(Uuid, Uuid, Uuid, Decimal, Decimal)> = journal_lines::table
        .filter(journal_lines::entry_id.eq_any(ids))
        .select((
            journal_lines::entry_id,
            journal_lines::id,
            journal_lines::account_id,
            journal_lines::debit_zar,
            journal_lines::credit_zar,
        ))
        .load(conn)?;
    let mut account_ids: Vec<Uuid> = rows.iter().map(|row| row.2).collect();
    account_ids.sort_unstable();
    account_ids.dedup();
    let names: Vec<(Uuid, String, String)> = accounts::table
        .filter(accounts::id.eq_any(account_ids))
        .select((accounts::id, accounts::code, accounts::name))
        .load(conn)?;
    let names: HashMap<Uuid, (String, String)> = names
        .into_iter()
        .map(|(id, code, name)| (id, (code, name)))
        .collect();
    let mut by_entry: HashMap<Uuid, Vec<JournalLine>> = HashMap::new();
    for (entry_id, id, account_id, debit_zar, credit_zar) in rows {
        let (account_code, account_name) = names.get(&account_id).cloned().unwrap_or_default();
        by_entry.entry(entry_id).or_default().push(JournalLine {
            id,
            account_id,
            account_code,
            account_name,
            debit_zar,
            credit_zar,
        });
    }
    Ok(entries
        .into_iter()
        .map(|entry| {
            let lines = by_entry.remove(&entry.id).unwrap_or_default();
            entry.with_lines(lines)
        })
        .collect())
}

pub fn by_id(conn: &mut PgConnection, team_id: Uuid, id: Uuid) -> QueryResult<Option<Journal>> {
    let found = journal_entries::table
        .filter(
            journal_entries::id
                .eq(id)
                .and(journal_entries::team_id.eq(team_id)),
        )
        .select(EntryRow::as_select())
        .load(conn)?;
    Ok(load_lines(conn, found)?.pop())
}

/// The journal as it is now, with its row locked.
pub fn lock_by_id(
    conn: &mut PgConnection,
    team_id: Uuid,
    id: Uuid,
) -> QueryResult<Option<Journal>> {
    let found = journal_entries::table
        .filter(
            journal_entries::id
                .eq(id)
                .and(journal_entries::team_id.eq(team_id)),
        )
        .select(EntryRow::as_select())
        .for_update()
        .load(conn)?;
    Ok(load_lines(conn, found)?.pop())
}

pub fn exists_in_scope(
    conn: &mut PgConnection,
    team_id: Uuid,
    id: Uuid,
    scope: JournalScope,
) -> QueryResult<bool> {
    let visible = journal_entries::table
        .filter(
            journal_entries::id
                .eq(id)
                .and(journal_entries::team_id.eq(team_id)),
        )
        .filter(in_scope(scope));
    diesel::select(diesel::dsl::exists(visible)).get_result(conn)
}

/// A document's posted journals; reversed ones are no longer among them.
pub fn list_posted_for_document(
    conn: &mut PgConnection,
    document_type: JournalDocumentType,
    document_id: Uuid,
    scope: JournalScope,
) -> QueryResult<Vec<Journal>> {
    let found = journal_entries::table
        .filter(journal_entries::document_type.eq(document_type))
        .filter(journal_entries::document_id.eq(document_id))
        .filter(journal_entries::status.eq(JournalStatus::Posted))
        .filter(in_scope(scope))
        .select(EntryRow::as_select())
        .load(conn)?;
    load_lines(conn, found)
}

/// In no order.
pub fn list_by_ids(conn: &mut PgConnection, ids: &[Uuid]) -> QueryResult<Vec<Journal>> {
    let found = journal_entries::table
        .filter(journal_entries::id.eq_any(ids))
        .select(EntryRow::as_select())
        .load(conn)?;
    load_lines(conn, found)
}

/// Latest date first, then highest number. The search text may hold `%` and `_` wildcards.
pub fn list_page(
    conn: &mut PgConnection,
    params: &PageParams,
    scope: JournalScope,
) -> QueryResult<Page<Journal>> {
    let filtered = || {
        let mut query = journal_entries::table.filter(in_scope(scope)).into_boxed();
        if let Some(q) = &params.q {
            let pattern = format!("%{q}%");
            query = query.filter(
                journal_entries::journal_number
                    .ilike(pattern.clone())
                    .or(journal_entries::memo.ilike(pattern)),
            );
        }
        query
    };
    let total = filtered().count().get_result(conn)?;
    let found = filtered()
        .order((
            journal_entries::entry_date.desc(),
            journal_entries::journal_number.desc().nulls_last(),
        ))
        .limit(params.limit)
        .offset(params.offset)
        .select(EntryRow::as_select())
        .load(conn)?;
    Ok(Page {
        items: load_lines(conn, found)?,
        total,
    })
}

/// The journal that was reversed by this one.
pub fn reversed_by(
    conn: &mut PgConnection,
    team_id: Uuid,
    reversal_id: Uuid,
) -> QueryResult<Option<ReversedJournal>> {
    let found: Option<(Uuid, Option<String>)> = journal_entries::table
        .filter(journal_entries::voided_by_id.eq(reversal_id))
        .filter(journal_entries::team_id.eq(team_id))
        .select((journal_entries::id, journal_entries::journal_number))
        .first(conn)
        .optional()?;
    Ok(found.map(|(id, journal_number)| ReversedJournal { id, journal_number }))
}

/// Whether a source has a posted journal in the calendar month of `date`.
pub fn has_posted_in_month(
    conn: &mut PgConnection,
    source: &str,
    date: NaiveDate,
) -> QueryResult<bool> {
    let first = date.with_day(1).unwrap_or(date);
    let next = first.checked_add_months(Months::new(1)).unwrap_or(first);
    let posted = journal_entries::table
        .filter(journal_entries::source.eq(source))
        .filter(journal_entries::status.eq(JournalStatus::Posted))
        .filter(journal_entries::entry_date.ge(first))
        .filter(journal_entries::entry_date.lt(next));
    diesel::select(diesel::dsl::exists(posted)).get_result(conn)
}

pub fn insert(
    conn: &mut PgConnection,
    journal: &NewJournal<'_>,
    lines: &[AccountAmount],
    now: Timestamp,
) -> QueryResult<()> {
    diesel::insert_into(journal_entries::table)
        .values((
            journal_entries::id.eq(journal.id),
            journal_entries::document_type.eq(journal.document_type),
            journal_entries::document_id.eq(journal.document_id),
            journal_entries::memo.eq(journal.memo),
            journal_entries::status.eq(journal.status),
            journal_entries::source.eq(journal.source),
            journal_entries::journal_number.eq(journal.journal_number),
            journal_entries::entry_date.eq(journal.entry_date),
            journal_entries::created_at.eq(now),
        ))
        .execute(conn)?;
    insert_lines(conn, journal.id, lines)
}

fn insert_lines(
    conn: &mut PgConnection,
    entry_id: Uuid,
    lines: &[AccountAmount],
) -> QueryResult<()> {
    let rows: Vec<_> = lines
        .iter()
        .map(|line| {
            (
                journal_lines::id.eq(Uuid::new_v4()),
                journal_lines::entry_id.eq(entry_id),
                journal_lines::account_id.eq(line.account_id),
                journal_lines::debit_zar.eq(line.debit),
                journal_lines::credit_zar.eq(line.credit),
            )
        })
        .collect();
    diesel::insert_into(journal_lines::table)
        .values(rows)
        .execute(conn)
        .map(|_| ())
}

/// Gives a draft new lines, and its date and memo where they differ from `before`.
pub fn rewrite(
    conn: &mut PgConnection,
    before: &Journal,
    entry_date: NaiveDate,
    memo: Option<&str>,
    lines: &[AccountAmount],
) -> QueryResult<()> {
    let date =
        (before.entry_date != entry_date).then(|| journal_entries::entry_date.eq(entry_date));
    let text = (before.memo.as_deref() != memo).then(|| journal_entries::memo.eq(memo));
    if date.is_some() || text.is_some() {
        diesel::update(journal_entries::table.find(before.id))
            .set((date, text))
            .execute(conn)?;
    }
    diesel::delete(journal_lines::table.filter(journal_lines::entry_id.eq(before.id)))
        .execute(conn)?;
    insert_lines(conn, before.id, lines)
}

pub fn set_posted(conn: &mut PgConnection, id: Uuid) -> QueryResult<()> {
    diesel::update(journal_entries::table.find(id))
        .set(journal_entries::status.eq(JournalStatus::Posted))
        .execute(conn)
        .map(|_| ())
}

/// Marks a journal as reversed by another, and puts the bank lines matched to it back in the
/// queue: the journal no longer explains them.
pub fn set_voided(
    conn: &mut PgConnection,
    team_id: Uuid,
    id: Uuid,
    reversal_id: Uuid,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(journal_entries::table.find(id))
        .set((
            journal_entries::status.eq(JournalStatus::Voided),
            journal_entries::voided_by_id.eq(reversal_id),
        ))
        .execute(conn)?;
    let matched = bank_import_lines::table
        .filter(bank_import_lines::matched_journal_id.eq(id))
        .filter(bank_import_lines::team_id.eq(team_id));
    diesel::update(matched)
        .set((
            bank_import_lines::matched_journal_id.eq(None::<Uuid>),
            bank_import_lines::updated_at.eq(now),
        ))
        .execute(conn)
        .map(|_| ())
}

/// Deletes a journal; its lines go with it.
pub fn delete(conn: &mut PgConnection, id: Uuid) -> QueryResult<()> {
    diesel::delete(journal_entries::table.find(id))
        .execute(conn)
        .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{accounts::CODE_INVENTORY, text_enum::TextEnum};

    /// The condition is fixed text, so nothing else ties it to these two.
    #[test]
    fn the_scope_names_the_inventory_account_and_the_bill_type() {
        let code = format!("stock_account.code = '{CODE_INVENTORY}'");
        assert!(WITHOUT_STOCK_COST.contains(&code));
        let bill = JournalDocumentType::Bill.as_str();
        assert!(WITHOUT_STOCK_COST.contains(&format!("document_type = '{bill}'")));
    }
}
