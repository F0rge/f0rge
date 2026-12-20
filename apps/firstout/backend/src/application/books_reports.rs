//! Books screens and their tenant-scoped supporting reports.

use chrono::{Datelike, NaiveDate};
use uuid::Uuid;

use crate::{
    application::ledger::journal_scope,
    domain::{
        abc::check_range,
        books_reports::*,
        error::{Error, Found, Result},
        journals::JournalScope,
    },
    infrastructure::db::{Tx, accounts, books_reports},
};

pub fn ledger(tx: &mut Tx<'_>, start: NaiveDate, end: NaiveDate) -> Result<BooksLedger> {
    check_range(start, end)?;
    if end.year() < 2 {
        return Err(Error::validation(
            "Select a date with twelve months of history",
        ));
    }
    let team = tx.team_id()?;
    let scope = journal_scope(tx);
    let accounts = accounts::list(tx, team)?;
    let costs = CostCodes::from_maps(accounts::list_category_maps(tx)?);
    let totals = books_reports::ledger_months(tx, start, end, month_start(end, 12), scope)?;
    let clearing_ids = accounts
        .iter()
        .filter(|account| CLEARING.contains(&account.code.as_str()))
        .map(|account| account.id)
        .collect::<Vec<_>>();
    let clearing_days = books_reports::clearing_days(tx, end, &clearing_ids, scope)?;
    Ok(project_ledger(
        accounts,
        costs,
        totals,
        clearing_days,
        start,
        end,
        matches!(scope, JournalScope::WithoutStockCost),
    ))
}

pub fn account_ledger(
    tx: &mut Tx<'_>,
    id: Uuid,
    start: NaiveDate,
    end: NaiveDate,
) -> Result<AccountLedger> {
    check_range(start, end)?;
    let team = tx.team_id()?;
    let scope = journal_scope(tx);
    let account = accounts::by_id(tx, team, id)?.found("Account not found")?;
    if matches!(scope, JournalScope::WithoutStockCost)
        && CostCodes::from_maps(accounts::list_category_maps(tx)?)
            .restricted
            .contains(&account.code)
    {
        return Err(Error::not_found("Account not found"));
    }
    let opening = books_reports::opening_balance(tx, id, start, scope)?;
    let items = books_reports::account_postings(tx, id, start, end, account.is_bank, scope)?;
    Ok(account_summary(id, start, end, opening, items))
}

pub fn pre_lock(tx: &mut Tx<'_>, start: NaiveDate, end: NaiveDate) -> Result<PreLockSummary> {
    check_range(start, end)?;
    let scope = journal_scope(tx);
    let team = tx.team_id()?;
    let late = books_reports::late_journals(tx, start, end, scope)?;
    Ok(PreLockSummary {
        late_count: late.first().map_or(0, |row| row.1),
        late_journals: late.into_iter().map(|row| row.0).collect(),
        banks: books_reports::bank_progress(tx, team, end, &CLEARING)?,
    })
}
