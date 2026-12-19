//! Writing to the ledger: the one way for every other use case to post and reverse journals.

use uuid::Uuid;

use super::{books_periods::assert_date_postable, numbering};
use crate::{
    domain::{
        accounts::Account,
        error::{Error, Found, Result},
        journals::{
            AccountAmount, Journal, JournalDocumentType, JournalScope, JournalStatus, NewJournal,
            Posting,
        },
        numbering::DocumentType,
        permissions::STOCK_COST_VIEW,
    },
    infrastructure::db::{Tx, accounts, journals},
};

/// Which journals the caller may read: without `stock.cost.view`, not those that move stock
/// at cost. Every journal read (list, get, report, workspace) filters with it.
pub fn journal_scope(tx: &Tx<'_>) -> JournalScope {
    if tx.may(STOCK_COST_VIEW) {
        JournalScope::All
    } else {
        JournalScope::WithoutStockCost
    }
}

/// Posts a balanced journal for a document and returns its ID.
///
/// Refuses an entry that does not balance (400), a date in a locked books period (409), an
/// unknown account (404) or an archived one (409), before it writes anything. Let the
/// refusal end your `unit_of_work`, so that the whole document is rolled back.
pub fn post(tx: &mut Tx<'_>, posting: &Posting<'_>) -> Result<Uuid> {
    posting.require_balance()?;
    let entry_date = posting.entry_date.unwrap_or_else(|| tx.today());
    assert_date_postable(tx, entry_date)?;

    let team_id = tx.team_id()?;
    let codes: Vec<&str> = posting
        .lines
        .iter()
        .map(|line| line.code.as_str())
        .collect();
    let accounts = accounts::lock_for_posting_by_code(tx, team_id, &codes)?;
    let lines = posting
        .lines
        .iter()
        .map(|line| {
            let account = accounts
                .iter()
                .find(|account| account.code == line.code)
                .found(&format!("Account {} not found", line.code))?;
            account.require_postable()?;
            Ok(AccountAmount {
                account_id: account.id,
                debit: line.debit,
                credit: line.credit,
            })
        })
        .collect::<Result<Vec<_>>>()?;

    let id = Uuid::new_v4();
    let journal = NewJournal {
        id,
        document_type: posting.document_type,
        document_id: posting.document_id,
        memo: Some(posting.memo),
        status: JournalStatus::Posted,
        source: posting.source,
        journal_number: None,
        entry_date,
    };
    let now = tx.now();
    journals::insert(tx, &journal, &lines, now)?;
    Ok(id)
}

/// Posts the mirror image of `journal` on its date, marks `journal` as voided and returns the
/// new journal's ID. Bank lines matched to `journal` go back to the queue.
///
/// The caller has checked `assert_date_postable(journal.entry_date)` and holds the lock of the
/// document or of the journal. `document` is the source document the reversal belongs to;
/// the reversal of a manual journal (`None`) is its own document.
pub fn reverse(
    tx: &mut Tx<'_>,
    journal: &Journal,
    memo: &str,
    document: Option<(JournalDocumentType, Uuid)>,
) -> Result<Uuid> {
    let team_id = tx.team_id()?;
    // A reversal uses the original accounts, also when they have been archived since. The
    // lock keeps this change of their balances and archiving apart.
    accounts::lock_for_posting(tx, team_id, &journal.account_ids())?;
    let id = Uuid::new_v4();
    let (document_type, document_id) = document.unwrap_or((JournalDocumentType::Manual, id));
    let journal_number = numbering::allocate(tx, DocumentType::Journal)?;
    let reversal = NewJournal {
        id,
        document_type,
        document_id,
        memo: Some(memo),
        status: JournalStatus::Posted,
        source: Some("void"),
        journal_number: Some(&journal_number),
        entry_date: journal.entry_date,
    };
    let mirrored: Vec<AccountAmount> = journal
        .lines
        .iter()
        .map(|line| AccountAmount {
            account_id: line.account_id,
            debit: line.credit_zar,
            credit: line.debit_zar,
        })
        .collect();
    let now = tx.now();
    journals::insert(tx, &reversal, &mirrored, now)?;
    journals::set_voided(tx, team_id, journal.id, id, now)?;
    Ok(id)
}

/// Locks the accounts a journal names and checks that each exists and takes postings.
/// `ids` without repeats. Returns them in the order of their IDs.
pub fn require_postable_accounts(tx: &mut Tx<'_>, ids: &[Uuid]) -> Result<Vec<Account>> {
    let team_id = tx.team_id()?;
    let accounts = accounts::lock_for_posting(tx, team_id, ids)?;
    if accounts.len() != ids.len() {
        return Err(Error::not_found("Account not found"));
    }
    accounts.iter().try_for_each(Account::require_postable)?;
    Ok(accounts)
}
