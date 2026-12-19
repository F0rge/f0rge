//! Books periods. Nothing is posted on a date inside a locked one.

use chrono::{Datelike, Days, Months, NaiveDate};
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    error::{Error, Kind, Result},
    time::Timestamp,
};
use crate::text_enum;

text_enum! {
    pub enum BooksPeriodStatus { Open = "open", Locked = "locked" }
}

text_enum! {
    pub enum BooksPeriodEventAction { Lock = "lock", Reopen = "reopen" }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = BooksPeriodResponse)]
pub struct BooksPeriod {
    pub id: Uuid,
    pub period_from: NaiveDate,
    pub period_to: NaiveDate,
    pub status: BooksPeriodStatus,
    pub locked_at: Option<Timestamp>,
    pub locked_by_user_id: Option<Uuid>,
    pub reopen_reason: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = BooksPeriodEventResponse)]
pub struct BooksPeriodEvent {
    pub id: Uuid,
    pub action: BooksPeriodEventAction,
    pub actor_user_id: Option<Uuid>,
    /// The colleague's name, or their email without one.
    pub actor: Option<String>,
    pub created_at: Option<Timestamp>,
    pub reason: Option<String>,
}

const LOCKED: &str = "Books period is locked for this date";

/// A posting dated in a locked books period.
pub fn period_locked() -> Error {
    Error::conflict(LOCKED)
}

/// Python's `except BooksPeriodLockedError`, for what `assert_date_postable` refused.
pub fn is_period_locked(error: &Error) -> bool {
    matches!(error, Error::Refused(refusal)
        if refusal.kind == Kind::Conflict && refusal.detail == LOCKED)
}

pub fn overlaps() -> Error {
    Error::conflict("Books period overlaps an existing period")
}

pub fn check_range(from: NaiveDate, to: NaiveDate) -> Result<()> {
    if from > to {
        return Err(Error::validation(
            "period_from must be on or before period_to",
        ));
    }
    Ok(())
}

/// `lock_through` takes whole months, a year at most.
pub fn check_lock_range(from: NaiveDate, to: NaiveDate) -> Result<()> {
    check_range(from, to)?;
    if from.day() != 1 || to != month_end(to) || (to - from).num_days() > 365 {
        return Err(Error::validation("Choose up to twelve complete months"));
    }
    Ok(())
}

fn month_end(day: NaiveDate) -> NaiveDate {
    let next = day
        .with_day(1)
        .and_then(|first| first.checked_add_months(Months::new(1)));
    next.and_then(|first| first.pred_opt()).unwrap_or(day)
}

/// One step of `lock_through`: a period that exists, or a month (or part) still without one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LockStep {
    Existing(BooksPeriod),
    New(NaiveDate, NaiveDate),
}

/// Covers `from` to `to` without gaps: existing periods keep their boundaries and the days
/// between them become new periods, one per month. `existing` are the periods that touch the
/// range, oldest first.
pub fn plan_lock(
    from: NaiveDate,
    to: NaiveDate,
    existing: Vec<BooksPeriod>,
) -> Result<Vec<LockStep>> {
    if existing
        .iter()
        .any(|period| period.period_from < from || period.period_to > to)
    {
        return Err(Error::conflict(
            "An existing books period crosses the selected dates. \
             Choose a range that includes the whole period.",
        ));
    }
    let mut steps = Vec::new();
    let mut existing = existing.into_iter().peekable();
    let mut cursor = from;
    while cursor <= to {
        let found = existing.next_if(|period| period.period_from == cursor);
        let (step, end) = match found {
            Some(period) => {
                let end = period.period_to;
                (LockStep::Existing(period), end)
            }
            None => {
                let mut end = month_end(cursor);
                if let Some(next) = existing.peek() {
                    end = end.min(next.period_from - Days::new(1));
                }
                if end < cursor {
                    return Err(Error::conflict("Books periods overlap"));
                }
                (LockStep::New(cursor, end), end)
            }
        };
        steps.push(step);
        if end == to {
            break;
        }
        cursor = end + Days::new(1);
    }
    Ok(steps)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    fn period(from: &str, to: &str) -> BooksPeriod {
        let now = Timestamp::new("2026-01-01T00:00:00".parse().unwrap());
        BooksPeriod {
            id: Uuid::nil(),
            period_from: d(from),
            period_to: d(to),
            status: BooksPeriodStatus::Open,
            locked_at: None,
            locked_by_user_id: None,
            reopen_reason: None,
            created_at: now,
            updated_at: now,
        }
    }

    #[test]
    fn only_complete_months_up_to_a_year_can_be_locked_through() {
        for (from, to) in [("2026-01-01", "2026-12-31"), ("2028-02-01", "2028-02-29")] {
            assert!(check_lock_range(d(from), d(to)).is_ok(), "{from} {to}");
        }
        for (from, to) in [
            ("2026-01-02", "2026-01-31"),
            ("2026-01-01", "2026-01-30"),
            ("2026-01-01", "2027-01-31"),
            ("2026-02-01", "2026-01-31"),
        ] {
            assert!(check_lock_range(d(from), d(to)).is_err(), "{from} {to}");
        }
    }

    #[test]
    fn the_plan_fills_the_gaps_around_existing_periods() {
        let existing = period("2026-01-15", "2026-02-10");
        let steps = plan_lock(d("2026-01-01"), d("2026-03-31"), vec![existing.clone()]).unwrap();
        assert_eq!(
            steps,
            [
                LockStep::New(d("2026-01-01"), d("2026-01-14")),
                LockStep::Existing(existing),
                LockStep::New(d("2026-02-11"), d("2026-02-28")),
                LockStep::New(d("2026-03-01"), d("2026-03-31")),
            ]
        );
    }

    #[test]
    fn periods_that_cross_the_range_or_each_other_are_refused() {
        let plan = |periods| {
            let error = plan_lock(d("2026-01-01"), d("2026-02-28"), periods).unwrap_err();
            error.to_string()
        };
        assert!(
            plan(vec![period("2025-12-15", "2026-01-15")])
                .starts_with("An existing books period crosses the selected dates. Choose a range")
        );
        let overlapping = vec![
            period("2026-01-01", "2026-01-20"),
            period("2026-01-10", "2026-01-31"),
        ];
        assert_eq!(plan(overlapping), "Books periods overlap");
    }

    #[test]
    fn only_the_period_refusal_reads_as_a_locked_period() {
        assert!(is_period_locked(&period_locked()));
        assert!(!is_period_locked(&overlaps()));
    }
}
