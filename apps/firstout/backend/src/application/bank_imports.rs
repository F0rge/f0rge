//! Bank statements and coding existing lines to the ledger.

use std::collections::{BTreeSet, HashMap};

use rust_decimal::Decimal;
use uuid::Uuid;

use super::{
    bank_match::{self, Suggestions},
    books_events,
    books_periods::assert_date_postable,
    journals, ledger, payments,
};
use crate::{
    domain::{
        accounts::{Account, CODE_BANK},
        bank_csv::parse_bank_csv,
        bank_imports::{
            BankImport, BankImportLineResponse, BankImportResponse, BankImportSummary, BankLine,
            BankStatementBalance, BankStatementClosing, BankUnmatchedCount, LINE_JOURNAL,
            RULE_JOURNAL, created_journal,
        },
        bank_rules,
        books_events::{BooksDocumentType, BooksEventAction},
        error::{Error, Found, Result},
        journals::{AccountAmount, JournalDocumentType, JournalStatus, ManualJournal},
        money::{cents, format_money},
        text::strip,
        time::UtcTimestamp,
    },
    infrastructure::db::{
        Tx,
        accounts::{self, BalanceFilter},
        bank_imports as statements, bank_match as movements, bank_rules as rules,
        journals as journal_rows, payments as payment_rows,
    },
};

const IMPORT_NOT_FOUND: &str = "Bank import not found";
const LINE_NOT_FOUND: &str = "Bank import line not found";
const ACCOUNT_NOT_FOUND: &str = "Account not found";

pub fn list(tx: &mut Tx<'_>) -> Result<Vec<BankImportSummary>> {
    let team = tx.team_id()?;
    let accounts: HashMap<_, _> = accounts::list(tx, team)?
        .into_iter()
        .map(|a| (a.id, a))
        .collect();
    let counts = statements::import_counts(tx)?;
    statements::list(tx)?
        .into_iter()
        .map(|import| {
            let account = accounts.get(&import.account_id).found(ACCOUNT_NOT_FOUND)?;
            let (matched, excluded) = counts
                .get(&import.id)
                .map_or((0, 0), |c| (c.matched, c.excluded));
            Ok(BankImportSummary {
                id: import.id,
                filename: import.filename,
                line_count: import.line_count,
                matched_count: matched,
                excluded_count: excluded,
                unmatched_count: i64::from(import.line_count) - matched - excluded,
                account_id: account.id,
                account_code: account.code.clone(),
                account_name: account.name.clone(),
                created_at: import.created_at,
            })
        })
        .collect()
}

pub fn get(tx: &mut Tx<'_>, id: Uuid) -> Result<BankImportResponse> {
    let import = require_import(tx, id)?;
    let account = account(tx, import.account_id)?;
    let lines = statements::lines(tx, id)?
        .into_iter()
        .map(|line| (line, account.id))
        .collect();
    Ok(BankImportResponse {
        id,
        filename: import.filename,
        line_count: import.line_count,
        account_id: account.id,
        account_code: account.code,
        account_name: account.name,
        lines: responses(tx, lines)?,
        created_at: import.created_at,
        updated_at: import.updated_at,
        closing_date: import.closing.closing_date,
        closing_balance_zar: import.closing.closing_balance_zar,
        skipped_duplicate_count: 0,
    })
}

pub fn statement_balance(
    tx: &mut Tx<'_>,
    account_id: Uuid,
) -> Result<Option<BankStatementBalance>> {
    let account = resolve_bank(tx, Some(account_id), false)?;
    let Some((closing_date, closing_balance_zar)) = statements::latest_closing(tx, account.id)?
    else {
        return Ok(None);
    };
    let filter = BalanceFilter {
        as_of: Some(closing_date),
        account_ids: Some(vec![account.id]),
        scope: ledger::journal_scope(tx),
        ..BalanceFilter::default()
    };
    let balance = cents(
        accounts::balances(tx, &filter)?
            .remove(&account.id)
            .unwrap_or_default(),
    );
    Ok(Some(BankStatementBalance {
        closing_date,
        closing_balance_zar,
        books_balance_zar: balance,
        difference_zar: balance - closing_balance_zar,
    }))
}

pub fn update_closing(tx: &mut Tx<'_>, id: Uuid, closing: BankStatementClosing) -> Result<()> {
    let import = statements::lock_import(tx, id)?.found(IMPORT_NOT_FOUND)?;
    let closing = closing.validate()?;
    if closing.closing_date != import.closing.closing_date
        || closing.closing_balance_zar != import.closing.closing_balance_zar
    {
        let now = tx.now();
        statements::set_closing(tx, id, closing, now)?;
    }
    Ok(())
}

pub fn delete(tx: &mut Tx<'_>, id: Uuid) -> Result<()> {
    let import = statements::lock_import(tx, id)?.found(IMPORT_NOT_FOUND)?;
    let matched = statements::lock_and_count_matches(tx, id)?;
    if matched != 0 {
        let lines = if matched == 1 { "line is" } else { "lines are" };
        return Err(Error::validation(format!(
            "Cannot delete this import. {matched} {lines} matched."
        )));
    }
    let count = import.line_count;
    let label = if count == 1 { "line" } else { "lines" };
    let note = format!("Deleted bank import {} ({count} {label}).", import.filename);
    record_import(tx, id, &note)?;
    Ok(statements::delete(tx, id)?)
}

pub fn set_exclusion(tx: &mut Tx<'_>, import: Uuid, id: Uuid, excluded: bool) -> Result<()> {
    let line = statements::lock_line(tx, Some(import), id)?.found(LINE_NOT_FOUND)?;
    if line.is_matched() {
        return Err(Error::validation("Line is already matched"));
    }
    if line.excluded_at.is_some() != excluded {
        let now = tx.now();
        statements::set_exclusion(tx, id, excluded.then(|| UtcTimestamp(now.and_utc())), now)?;
        let note = if excluded {
            format!("Excluded bank line {id}. Not a transaction of this account.")
        } else {
            format!("Restored bank line {id}.")
        };
        record_import(tx, import, &note)?;
    }
    Ok(())
}

/// Import a statement within a caller's transaction, for playground seeding.
pub fn create_from_csv(
    tx: &mut Tx<'_>,
    filename: &str,
    content: &[u8],
    account_id: Option<Uuid>,
    closing: BankStatementClosing,
) -> Result<BankImportResponse> {
    let saved = stage_import(tx, filename, content, account_id, closing)?;
    imported_response(tx, saved)
}

pub struct ImportedStatement {
    id: Uuid,
    skipped_duplicates: usize,
}

/// Save the statement under the selected account's lock. The HTTP response is
/// loaded after this transaction commits.
pub fn stage_import(
    tx: &mut Tx<'_>,
    filename: &str,
    content: &[u8],
    account_id: Option<Uuid>,
    closing: BankStatementClosing,
) -> Result<ImportedStatement> {
    let mut lines = parse_bank_csv(content)?;
    let account = resolve_bank(tx, account_id, true)?;
    let dates: BTreeSet<_> = lines.iter().map(|line| line.transaction_date).collect();
    let mut imported =
        statements::imported_line_counts(tx, account.id, &dates.into_iter().collect::<Vec<_>>())?;
    let before = lines.len();
    lines.retain(|line| {
        let key = (
            line.transaction_date,
            cents(line.amount_zar),
            line.description.clone(),
            line.reference.clone(),
        );
        if let Some(count) = imported.get_mut(&key).filter(|count| **count > 0) {
            *count -= 1;
            return false;
        }
        true
    });
    if lines.is_empty() {
        return Err(Error::validation("This statement is already imported."));
    }
    let now = tx.now();
    let import = BankImport {
        id: Uuid::new_v4(),
        filename: filename.to_owned(),
        line_count: lines.len() as i32,
        account_id: account.id,
        created_at: now,
        updated_at: now,
        closing: closing.validate()?,
    };
    statements::insert(tx, &import, &lines)?;
    Ok(ImportedStatement {
        id: import.id,
        skipped_duplicates: before - lines.len(),
    })
}

pub fn imported_response(tx: &mut Tx<'_>, saved: ImportedStatement) -> Result<BankImportResponse> {
    let mut response = get(tx, saved.id)?;
    response.skipped_duplicate_count = saved.skipped_duplicates;
    Ok(response)
}

pub fn list_unmatched(
    tx: &mut Tx<'_>,
    account_id: Option<Uuid>,
) -> Result<Vec<BankImportLineResponse>> {
    let lines = statements::unmatched(tx, account_id)?;
    responses(tx, lines)
}

pub fn unmatched_counts(tx: &mut Tx<'_>) -> Result<Vec<BankUnmatchedCount>> {
    let team = tx.team_id()?;
    let counts = statements::unmatched_counts(tx)?;
    Ok(accounts::list(tx, team)?
        .into_iter()
        .filter(|a| a.is_bank)
        .map(|a| BankUnmatchedCount {
            account_id: a.id,
            account_code: a.code,
            account_name: a.name,
            unmatched_count: counts.get(&a.id).copied().unwrap_or_default(),
        })
        .collect())
}

pub fn apply_rule(tx: &mut Tx<'_>, import: Uuid, id: Uuid, rule: Uuid) -> Result<()> {
    let import = require_import(tx, import)?;
    let line = lock_unmatched(tx, import.id, id)?;
    let rule = rules::by_id(tx, rule)?.found("Bank rule not found")?;
    if !rule.is_active {
        return Err(Error::validation("Bank rule is not active"));
    }
    if rule.bank_account_id != import.account_id {
        return Err(Error::validation(
            "Bank rule does not belong to this bank account",
        ));
    }
    account(tx, rule.target_account_id)?.require_bank_coding()?;
    post_line_journal(
        tx,
        import.account_id,
        &line,
        rule.target_account_id,
        &line.description,
        RULE_JOURNAL,
    )
}

pub fn create_journal(
    tx: &mut Tx<'_>,
    import: Uuid,
    id: Uuid,
    target: Uuid,
    memo: Option<&str>,
) -> Result<()> {
    let import = require_import(tx, import)?;
    let line = lock_unmatched(tx, import.id, id)?;
    account(tx, target)?.require_bank_coding()?;
    let memo = memo
        .map(strip)
        .filter(|memo| !memo.is_empty())
        .unwrap_or(&line.description);
    post_line_journal(tx, import.account_id, &line, target, memo, LINE_JOURNAL)
}

fn post_line_journal(
    tx: &mut Tx<'_>,
    bank: Uuid,
    line: &BankLine,
    target: Uuid,
    memo: &str,
    source: &str,
) -> Result<()> {
    if line.amount_zar.is_zero() {
        return Err(Error::validation("Bank line amount cannot be zero"));
    }
    if target == bank {
        return Err(Error::validation(
            "Target account cannot be the bank account",
        ));
    }
    let (debit, credit) = (
        line.amount_zar.max(Decimal::ZERO),
        (-line.amount_zar).max(Decimal::ZERO),
    );
    let draft = ManualJournal {
        entry_date: line.transaction_date,
        memo: Some(memo.to_owned()),
        source: source.to_owned(),
        status: JournalStatus::Posted,
        lines: vec![
            AccountAmount {
                account_id: bank,
                debit,
                credit,
            },
            AccountAmount {
                account_id: target,
                debit: credit,
                credit: debit,
            },
        ],
    };
    let user = tx.user_id()?;
    let lines = journals::validate(tx, &draft)?;
    let journal = journals::insert(tx, &draft, &lines, user)?;
    let now = tx.now();
    Ok(statements::link_journal(tx, line.id, journal, now)?)
}

pub fn recode(tx: &mut Tx<'_>, import: Uuid, id: Uuid, target: Uuid) -> Result<()> {
    let import = require_import(tx, import)?;
    let line = statements::line(tx, import.id, id)?.found(LINE_NOT_FOUND)?;
    if line.matched_payment_id.is_some() {
        return Err(Error::validation("Cannot recode a payment match"));
    }
    let journal = line
        .matched_journal_id
        .ok_or_else(|| Error::validation("Line is not matched to a journal"))?;
    let team = tx.team_id()?;
    let journal = journal_rows::lock_by_id(tx, team, journal)?.found("Journal not found")?;
    if journal.document_type != JournalDocumentType::Manual {
        return Err(Error::validation("Line is not matched to a manual journal"));
    }
    if journal.status == JournalStatus::Voided {
        return Err(Error::validation("Journal is voided"));
    }
    if journal.status != JournalStatus::Posted {
        return Err(Error::validation("Journal is not posted"));
    }
    assert_date_postable(tx, journal.entry_date)?;
    let mut counterparties = journal
        .lines
        .iter()
        .filter(|line| line.account_id != import.account_id);
    let source_line = counterparties
        .next()
        .filter(|_| counterparties.next().is_none())
        .ok_or_else(|| Error::validation("Journal must have exactly one non-bank line"))?;
    let locked = accounts::lock_for_posting(tx, team, &[source_line.account_id, target])?;
    let target = locked
        .iter()
        .find(|a| a.id == target)
        .found(ACCOUNT_NOT_FOUND)?;
    target.require_postable()?;
    let source = locked
        .iter()
        .find(|a| a.id == source_line.account_id)
        .found(ACCOUNT_NOT_FOUND)?;
    source.require_postable()?;
    if target.id == import.account_id {
        return Err(Error::validation(
            "Target account cannot be the bank account",
        ));
    }
    target.require_bank_coding()?;
    if source.id == target.id {
        return Err(Error::validation(format!(
            "The line is already coded to {} {}.",
            source.code, source.name
        )));
    }
    let description: String = line.description.chars().take(120).collect();
    let amount = format_money(line.amount_zar, "ZAR");
    let note = format!(
        "Recoded bank line {description} ({amount}) on {} from {} {} to {} {}.",
        journal.label(),
        source.code,
        source.name,
        target.code,
        target.name
    );
    movements::recode_line(tx, source_line.id, target.id)?;
    record(
        tx,
        BooksDocumentType::Journal,
        journal.id,
        BooksEventAction::Updated,
        &note,
    )?;
    record_import(tx, import.id, &note)
}

pub fn unmatch(tx: &mut Tx<'_>, import: Uuid, id: Uuid) -> Result<()> {
    let import = require_import(tx, import)?;
    let line = statements::lock_line(tx, Some(import.id), id)?.found(LINE_NOT_FOUND)?;
    if !line.is_matched() {
        return Err(Error::validation("Line is not matched"));
    }
    let user = Some(tx.user_id()?);
    let description: String = line.description.chars().take(120).collect();
    let reason = format!("Bank line unmatched: {description}");
    let created: BTreeSet<_> = statements::allocations(tx, &[id])?
        .remove(&id)
        .unwrap_or_default()
        .into_iter()
        .map(|a| a.payment_id)
        .collect();
    let payment_ids: Vec<_> = if created.is_empty() {
        line.matched_payment_id.into_iter().collect()
    } else {
        created.iter().copied().collect()
    };
    let mut notes = Vec::new();
    for payment_id in payment_ids {
        let payment = payments::lock(tx, payment_id)?;
        let mut unreconciled = payment.clone();
        unreconciled.is_reconciled = false;
        unreconciled.reconciled_at = None;
        let now = tx.now();
        payment_rows::save(tx, &payment, &unreconciled, now)?;
        if created.is_empty() {
            notes.push(format!(
                "kept {} (it existed before the match; void it on Payments if it was wrong)",
                payment.payment_number
            ));
        } else {
            payments::stage_void(tx, &unreconciled, &reason, user)?;
            notes.push(format!("voided {}", payment.payment_number));
        }
    }
    let now = tx.now();
    statements::unlink(tx, id, now)?;
    if let Some(id) = line.matched_journal_id {
        let team = tx.team_id()?;
        let journal = journal_rows::lock_by_id(tx, team, id)?.found("Journal not found")?;
        if created_journal(journal.source.as_deref()) {
            assert_date_postable(tx, journal.entry_date)?;
            ledger::reverse(tx, &journal, &format!("Void of {}", journal.label()), None)?;
            record(
                tx,
                BooksDocumentType::Journal,
                id,
                BooksEventAction::Voided,
                &reason,
            )?;
            notes.push(format!("voided {}", journal.label()));
        } else {
            notes.push(format!("kept {}", journal.label()));
        }
    }
    let note: String = format!("{reason}; {}.", notes.join(", "))
        .chars()
        .take(512)
        .collect();
    record_import(tx, import.id, &note)
}

fn record_import(tx: &mut Tx<'_>, id: Uuid, note: &str) -> Result<()> {
    record(
        tx,
        BooksDocumentType::BankImport,
        id,
        BooksEventAction::Updated,
        note,
    )
}

fn record(
    tx: &mut Tx<'_>,
    kind: BooksDocumentType,
    id: Uuid,
    action: BooksEventAction,
    note: &str,
) -> Result<()> {
    let user = tx.user_id()?;
    books_events::record(tx, kind, id, action, Some(user), Some(note))
}

pub(super) fn account(tx: &mut Tx<'_>, id: Uuid) -> Result<Account> {
    let team = tx.team_id()?;
    accounts::by_id(tx, team, id)?.found(ACCOUNT_NOT_FOUND)
}

fn resolve_bank(tx: &mut Tx<'_>, id: Option<Uuid>, lock: bool) -> Result<Account> {
    let id = match id {
        Some(id) => id,
        None => {
            accounts::by_code(tx, CODE_BANK)?
                .found("Account 1100 not found")?
                .id
        }
    };
    let team = tx.team_id()?;
    let account = if lock {
        accounts::lock_by_id(tx, team, id)?
    } else {
        accounts::by_id(tx, team, id)?
    }
    .found(ACCOUNT_NOT_FOUND)?;
    if !account.is_bank {
        return Err(Error::validation(
            "Account is not a bank reconciliation target",
        ));
    }
    Ok(account)
}

pub(super) fn require_import(tx: &mut Tx<'_>, id: Uuid) -> Result<BankImport> {
    statements::by_id(tx, id)?.found(IMPORT_NOT_FOUND)
}

pub(super) fn lock_unmatched(tx: &mut Tx<'_>, import: Uuid, id: Uuid) -> Result<BankLine> {
    let line = statements::lock_line(tx, Some(import), id)?.found(LINE_NOT_FOUND)?;
    line.require_unmatched()?;
    Ok(line)
}

/// Reload the line and its suggestions after the route has committed the change.
pub fn line_response(tx: &mut Tx<'_>, import: Uuid, id: Uuid) -> Result<BankImportLineResponse> {
    let line = statements::line_for_matching(tx, import, id)?.found(LINE_NOT_FOUND)?;
    responses(tx, vec![line])?.pop().found(LINE_NOT_FOUND)
}

fn responses(tx: &mut Tx<'_>, lines: Vec<(BankLine, Uuid)>) -> Result<Vec<BankImportLineResponse>> {
    let ids: Vec<_> = lines.iter().map(|(line, _)| line.id).collect();
    let mut allocations = statements::allocations(tx, &ids)?;
    let payment_ids: Vec<_> = lines
        .iter()
        .filter_map(|(line, _)| line.matched_payment_id)
        .collect();
    let journal_ids: Vec<_> = lines
        .iter()
        .filter_map(|(line, _)| line.matched_journal_id)
        .collect();
    let payment_numbers = statements::payment_numbers(tx, &payment_ids)?;
    let journal_numbers = statements::matched_journals(tx, &journal_ids)?;
    let suggestions = Suggestions::load(tx, lines.iter().map(|(line, _)| line))?;
    let mut open = None;
    let mut rules_by_account = HashMap::new();
    let mut targets = HashMap::new();
    let mut results = Vec::with_capacity(lines.len());
    for (line, account_id) in lines {
        let is_unmatched = line.is_unmatched();
        let mut result = BankImportLineResponse::from(line.clone());
        result.allocations = allocations.remove(&line.id).unwrap_or_default();
        let matched_journal = line
            .matched_journal_id
            .and_then(|id| journal_numbers.get(&id));
        result.match_created = !result.allocations.is_empty()
            || matched_journal.is_some_and(|journal| created_journal(journal.source.as_deref()));
        result.matched_journal_number = matched_journal.and_then(|journal| journal.number.clone());
        result.matched_payment_number = line
            .matched_payment_id
            .and_then(|id| payment_numbers.get(&id).cloned());
        if is_unmatched {
            let rule_set = match rules_by_account.entry(account_id) {
                std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::hash_map::Entry::Vacant(entry) => {
                    entry.insert(rules::list(tx, Some(account_id), true)?)
                }
            };
            if let Some(rule) = bank_rules::first_match(&line.description, rule_set) {
                let target = match targets.entry(rule.target_account_id) {
                    std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        entry.insert(account(tx, rule.target_account_id)?)
                    }
                };
                result.suggested_rule_id = Some(rule.id);
                result.suggested_rule_pattern = Some(rule.pattern.clone());
                result.suggested_rule_blocked = target.control_account_reason();
                result.suggested_account_code = Some(target.code.clone());
                result.suggested_account_name = Some(target.name.clone());
            }
            if open.is_none() {
                open = Some(bank_match::open_documents(tx)?);
            }
            suggestions.enrich(
                tx,
                &line,
                account_id,
                open.as_deref().unwrap_or_default(),
                &mut result,
            )?;
        }
        results.push(result);
    }
    Ok(results)
}
