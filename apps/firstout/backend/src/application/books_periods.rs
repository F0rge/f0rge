//! Opening, locking and reopening books periods, and the check every posting makes.

use chrono::NaiveDate;
use uuid::Uuid;

use crate::{
    domain::{
        books_periods::{
            BooksPeriod, BooksPeriodEvent, BooksPeriodEventAction, BooksPeriodStatus, LockStep,
            check_lock_range, check_range, overlaps, period_locked, plan_lock,
        },
        error::{Error, Found, Result},
        text::strip,
    },
    infrastructure::db::{OnIntegrity, Tx, books_periods},
};

const NOT_FOUND: &str = "Books period not found";

/// Refuses a date inside a locked period with a 409. `ledger::post` already checks it; call
/// it yourself before a movement of stock or a reversal.
pub fn assert_date_postable(tx: &mut Tx<'_>, date: NaiveDate) -> Result<()> {
    match books_periods::locked_covering(tx, date)? {
        Some(_) => Err(period_locked()),
        None => Ok(()),
    }
}

pub fn list(tx: &mut Tx<'_>) -> Result<Vec<BooksPeriod>> {
    Ok(books_periods::list(tx)?)
}

pub fn create(tx: &mut Tx<'_>, from: NaiveDate, to: NaiveDate) -> Result<BooksPeriod> {
    check_range(from, to)?;
    let team_id = tx.team_id()?;
    if books_periods::overlapping(tx, team_id, from, to)?.is_some() {
        return Err(overlaps());
    }
    let now = tx.now();
    tx.unit_of_work(|tx| Ok(books_periods::insert(tx, from, to, now)?))
        .on_integrity(overlaps)
}

pub fn get(tx: &mut Tx<'_>, id: Uuid) -> Result<(BooksPeriod, Vec<BooksPeriodEvent>)> {
    let team_id = tx.team_id()?;
    let period = books_periods::by_id(tx, team_id, id)?.found(NOT_FOUND)?;
    let events = books_periods::events(tx, team_id, id)?;
    Ok((period, events))
}

pub fn lock(tx: &mut Tx<'_>, id: Uuid, user_id: Uuid) -> Result<BooksPeriod> {
    let team_id = tx.team_id()?;
    let period = books_periods::lock_by_id(tx, team_id, id)?.found(NOT_FOUND)?;
    if period.status == BooksPeriodStatus::Locked {
        return Err(Error::conflict("Books period is already locked"));
    }
    apply_lock(tx, id, user_id)
}

/// Locks an open period and writes its history. For a period that is new in this transaction
/// or whose row the caller has locked.
pub fn apply_lock(tx: &mut Tx<'_>, id: Uuid, user_id: Uuid) -> Result<BooksPeriod> {
    let now = tx.now();
    let period = books_periods::set_locked(tx, id, user_id, now)?;
    books_periods::insert_event(tx, id, BooksPeriodEventAction::Lock, user_id, None, now)?;
    Ok(period)
}

/// A period that did not exist, locked at once. Its caller has checked for overlaps and turns
/// a broken rule into `overlaps()`, for two requests that create it together.
pub fn create_locked(
    tx: &mut Tx<'_>,
    from: NaiveDate,
    to: NaiveDate,
    user_id: Uuid,
) -> Result<BooksPeriod> {
    let now = tx.now();
    let period = books_periods::insert(tx, from, to, now)?;
    apply_lock(tx, period.id, user_id)
}

/// Locks every day of a range of whole months, all or nothing. Existing periods keep their
/// boundaries, and their history when they are locked already.
pub fn lock_through(
    tx: &mut Tx<'_>,
    from: NaiveDate,
    to: NaiveDate,
    user_id: Uuid,
) -> Result<Vec<BooksPeriod>> {
    check_lock_range(from, to)?;
    let team_id = tx.team_id()?;
    tx.unit_of_work(|tx| {
        let existing = books_periods::lock_overlapping(tx, team_id, from, to)?;
        plan_lock(from, to, existing)?
            .into_iter()
            .map(|step| match step {
                LockStep::Existing(period) if period.status == BooksPeriodStatus::Locked => {
                    Ok(period)
                }
                LockStep::Existing(period) => apply_lock(tx, period.id, user_id),
                LockStep::New(from, to) => create_locked(tx, from, to, user_id),
            })
            .collect()
    })
    .on_integrity(overlaps)
}

pub fn reopen(tx: &mut Tx<'_>, id: Uuid, user_id: Uuid, reason: &str) -> Result<BooksPeriod> {
    let reason = strip(reason);
    if reason.is_empty() {
        return Err(Error::validation("reason is required"));
    }
    let team_id = tx.team_id()?;
    let period = books_periods::lock_by_id(tx, team_id, id)?.found(NOT_FOUND)?;
    if period.status != BooksPeriodStatus::Locked {
        return Err(Error::conflict("Books period is not locked"));
    }
    let now = tx.now();
    let period = books_periods::set_open(tx, id, reason, now)?;
    let action = BooksPeriodEventAction::Reopen;
    books_periods::insert_event(tx, id, action, user_id, Some(reason), now)?;
    Ok(period)
}
