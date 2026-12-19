//! Journals written by staff: drafts, posting and voiding. Other documents post through
//! `ledger`.

use chrono::NaiveDate;
use uuid::Uuid;

use super::{
    books_events,
    books_periods::assert_date_postable,
    ledger::{self, journal_scope, require_postable_accounts},
    numbering,
};
use crate::{
    domain::{
        books_events::{BooksDocumentType, BooksEventAction},
        error::{Error, Found, Result},
        journals::{
            AccountAmount, Journal, JournalDocumentType, JournalListItem, JournalResponse,
            JournalScope, JournalStatus, ManualJournal, NewJournal, account_ids, balanced_lines,
        },
        numbering::DocumentType,
        page::{Page, PageParams},
    },
    infrastructure::db::{Tx, journals},
};

const NOT_FOUND: &str = "Journal not found";

pub fn list(tx: &mut Tx<'_>, params: &PageParams) -> Result<Page<JournalListItem>> {
    let scope = journal_scope(tx);
    Ok(journals::list_page(tx, params, scope)?.map(JournalListItem::from))
}

pub fn get(tx: &mut Tx<'_>, id: Uuid) -> Result<JournalResponse> {
    require_visible(tx, id)?;
    response(tx, id)
}

/// The journal as routes answer it. Checks no visibility: use `get` for a read.
pub fn response(tx: &mut Tx<'_>, id: Uuid) -> Result<JournalResponse> {
    let team_id = tx.team_id()?;
    let journal = journals::by_id(tx, team_id, id)?.found(NOT_FOUND)?;
    let reverses = journals::reversed_by(tx, team_id, id)?;
    Ok(JournalResponse::new(journal, reverses))
}

/// 404 for a journal this caller may not read, before any route loads or changes it.
fn require_visible(tx: &mut Tx<'_>, id: Uuid) -> Result<()> {
    let (scope, team_id) = (journal_scope(tx), tx.team_id()?);
    if scope == JournalScope::All || journals::exists_in_scope(tx, team_id, id, scope)? {
        Ok(())
    } else {
        Err(Error::not_found(NOT_FOUND))
    }
}

fn lock_visible(tx: &mut Tx<'_>, id: Uuid) -> Result<Journal> {
    require_visible(tx, id)?;
    let team_id = tx.team_id()?;
    journals::lock_by_id(tx, team_id, id)?.found(NOT_FOUND)
}

pub fn create(tx: &mut Tx<'_>, new: &ManualJournal, user_id: Uuid) -> Result<JournalResponse> {
    let lines = validate(tx, new)?;
    let id = insert(tx, new, &lines, user_id)?;
    response(tx, id)
}

/// Checks a journal before it is written: its status, its date and its lines, which come back
/// in cents. Hand those to `insert`. Imports check all their journals before the first insert.
pub fn validate(tx: &mut Tx<'_>, new: &ManualJournal) -> Result<Vec<AccountAmount>> {
    if new.status == JournalStatus::Voided {
        return Err(Error::validation("Cannot create a voided journal"));
    }
    assert_date_postable(tx, new.entry_date)?;
    balanced_lines(&new.lines)
}

/// Writes a manual journal with the next JE number and its history, and returns its ID.
/// `lines` come from `validate`.
pub fn insert(
    tx: &mut Tx<'_>,
    new: &ManualJournal,
    lines: &[AccountAmount],
    user_id: Uuid,
) -> Result<Uuid> {
    require_postable_accounts(tx, &account_ids(lines))?;
    let id = Uuid::new_v4();
    let journal_number = numbering::allocate(tx, DocumentType::Journal)?;
    let journal = NewJournal {
        id,
        document_type: JournalDocumentType::Manual,
        document_id: id,
        memo: new.memo.as_deref(),
        status: new.status,
        source: Some(&new.source),
        journal_number: Some(&journal_number),
        entry_date: new.entry_date,
    };
    let now = tx.now();
    journals::insert(tx, &journal, lines, now)?;
    let action = if new.status == JournalStatus::Posted {
        BooksEventAction::Posted
    } else {
        BooksEventAction::Created
    };
    record(tx, id, action, user_id)?;
    Ok(id)
}

fn record(tx: &mut Tx<'_>, id: Uuid, action: BooksEventAction, user_id: Uuid) -> Result<()> {
    let journal = BooksDocumentType::Journal;
    books_events::record(tx, journal, id, action, Some(user_id), None)
}

pub fn post(tx: &mut Tx<'_>, id: Uuid, user_id: Uuid) -> Result<JournalResponse> {
    let journal = lock_visible(tx, id)?;
    journal.require_draft("Journal is not a draft")?;
    assert_date_postable(tx, journal.entry_date)?;
    require_postable_accounts(tx, &journal.account_ids())?;
    journals::set_posted(tx, id)?;
    record(tx, id, BooksEventAction::Posted, user_id)?;
    response(tx, id)
}

/// Replaces a draft's date, memo and lines.
pub fn update(
    tx: &mut Tx<'_>,
    id: Uuid,
    entry_date: NaiveDate,
    memo: Option<&str>,
    lines: &[AccountAmount],
    user_id: Uuid,
) -> Result<JournalResponse> {
    let journal = lock_visible(tx, id)?;
    journal.require_draft("Only draft journals can be edited")?;
    assert_date_postable(tx, entry_date)?;
    let lines = balanced_lines(lines)?;
    require_postable_accounts(tx, &account_ids(&lines))?;
    journals::rewrite(tx, &journal, entry_date, memo, &lines)?;
    record(tx, id, BooksEventAction::Updated, user_id)?;
    response(tx, id)
}

/// A draft was never posted, so it goes without a trace in the ledger. Its JE number is not
/// used again: the sequence keeps the gap.
pub fn delete(tx: &mut Tx<'_>, id: Uuid) -> Result<()> {
    let journal = lock_visible(tx, id)?;
    journal.require_draft("Only draft journals can be deleted")?;
    Ok(journals::delete(tx, id)?)
}

pub fn void(tx: &mut Tx<'_>, id: Uuid, user_id: Uuid) -> Result<JournalResponse> {
    let journal = lock_visible(tx, id)?;
    let team_id = tx.team_id()?;
    let reverses = journals::reversed_by(tx, team_id, id)?;
    journal.require_voidable(reverses.as_ref())?;
    assert_date_postable(tx, journal.entry_date)?;
    let memo = format!("Void of {}", journal.label());
    ledger::reverse(tx, &journal, &memo, None)?;
    record(tx, id, BooksEventAction::Voided, user_id)?;
    response(tx, id)
}
