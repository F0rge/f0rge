//! Importing a SimplePay payroll file as journals.

use std::collections::HashMap;

use chrono::NaiveDate;
use uuid::Uuid;

use super::journals;
use crate::{
    domain::{
        books_periods::is_period_locked,
        error::{Error, Result},
        journal_csv::{
            JournalCsv, JournalCsvGroup, RowError, SIMPLEPAY_SOURCE, day_label, parse_journal_csv,
        },
        journals::{AccountAmount, JournalResponse, JournalStatus, ManualJournal},
    },
    infrastructure::db::{Tx, accounts, journals as journal_rows},
};

/// The file as it was read, its problems, and the account of each code in it.
pub struct CheckedImport {
    pub parsed: JournalCsv,
    pub errors: Vec<RowError>,
    accounts: HashMap<String, Uuid>,
}

/// Reads the file and looks up its accounts. Writes nothing.
pub fn preview(tx: &mut Tx<'_>, content: &[u8]) -> Result<CheckedImport> {
    let parsed = parse_journal_csv(content)?;
    let codes: Vec<&str> = parsed
        .lines
        .iter()
        .map(|line| line.account_code.as_str())
        .collect();
    let accounts: HashMap<String, Uuid> = accounts::list_by_codes(tx, &codes)?
        .into_iter()
        .map(|account| (account.code, account.id))
        .collect();
    let mut errors = parsed.errors.clone();
    for line in &parsed.lines {
        let code = &line.account_code;
        if !code.is_empty() && !accounts.contains_key(code) {
            errors.push(RowError::new(line.row, format!("Account {code} not found")));
        }
    }
    Ok(CheckedImport {
        parsed,
        errors,
        accounts,
    })
}

/// One posted journal per date in the file, all or nothing.
pub fn commit(tx: &mut Tx<'_>, content: &[u8], user_id: Uuid) -> Result<Vec<JournalResponse>> {
    let import = preview(tx, content)?;
    if let Some(error) = import.errors.first() {
        return Err(Error::validation(error.message.as_str()));
    }
    let groups = &import.parsed.groups;
    if groups.is_empty() {
        return Err(Error::validation("date is required"));
    }
    let several = groups.len() > 1;
    let mut checked = Vec::new();
    for group in groups {
        if journal_rows::has_posted_in_month(tx, SIMPLEPAY_SOURCE, group.entry_date)? {
            return Err(already_imported(group.entry_date, several));
        }
        let journal = journal_of(group, &import.accounts)?;
        let lines = journals::validate(tx, &journal).map_err(|error| {
            if several && is_period_locked(&error) {
                let day = day_label(group.entry_date);
                Error::conflict(format!(
                    "Books period is locked for {day}. Nothing was imported."
                ))
            } else {
                error
            }
        })?;
        checked.push((journal, lines));
    }
    let mut ids = Vec::new();
    for (journal, lines) in &checked {
        ids.push(journals::insert(tx, journal, lines, user_id)?);
    }
    ids.into_iter()
        .map(|id| journals::response(tx, id))
        .collect()
}

fn already_imported(date: NaiveDate, several: bool) -> Error {
    Error::conflict(if several {
        format!(
            "SimplePay import already exists for {}",
            date.format("%B %Y")
        )
    } else {
        "SimplePay import already exists for this month".to_owned()
    })
}

fn journal_of(group: &JournalCsvGroup, accounts: &HashMap<String, Uuid>) -> Result<ManualJournal> {
    let lines = group.lines.iter().map(|line| {
        let account_id = accounts.get(&line.account_code).copied();
        Ok(AccountAmount {
            // Every code was found, or the import would have stopped at its errors.
            account_id: account_id
                .ok_or_else(|| Error::internal("An import line lost its account"))?,
            debit: line.debit_zar,
            credit: line.credit_zar,
        })
    });
    Ok(ManualJournal {
        entry_date: group.entry_date,
        memo: Some(group.narration.clone()),
        source: SIMPLEPAY_SOURCE.to_owned(),
        status: JournalStatus::Posted,
        lines: lines.collect::<Result<_>>()?,
    })
}
