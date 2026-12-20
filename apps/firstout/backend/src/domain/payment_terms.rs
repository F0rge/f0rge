//! When an invoice falls due.

use chrono::{NaiveDate, TimeDelta};

use super::team_settings::DEFAULT_PAYMENT_TERMS_DAYS;

/// The customer's own terms, else the business's, else the default a settings row starts with.
pub fn effective_terms_days(customer_days: Option<i32>, team_days: Option<i32>) -> i32 {
    customer_days
        .or(team_days)
        .unwrap_or(DEFAULT_PAYMENT_TERMS_DAYS)
}

pub fn compute_due_date(
    issue_date: NaiveDate,
    customer_days: Option<i32>,
    team_days: Option<i32>,
) -> NaiveDate {
    after(issue_date, effective_terms_days(customer_days, team_days))
}

/// The due date to show and to age by. The date stored on the invoice wins. Old rows without
/// one keep 30 days, never the current terms.
pub fn effective_due_date(issue_date: NaiveDate, due_date: Option<NaiveDate>) -> NaiveDate {
    due_date.unwrap_or_else(|| after(issue_date, DEFAULT_PAYMENT_TERMS_DAYS))
}

/// The terms to print beside `due_date`: 30 for an old row without one.
pub fn display_terms_days(
    due_date: Option<NaiveDate>,
    customer_days: Option<i32>,
    team_days: Option<i32>,
) -> i32 {
    match due_date {
        None => DEFAULT_PAYMENT_TERMS_DAYS,
        Some(_) => effective_terms_days(customer_days, team_days),
    }
}

fn after(date: NaiveDate, days: i32) -> NaiveDate {
    date + TimeDelta::days(days.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    #[test]
    fn test_effective_due_date_null_uses_fixed_30_not_current_terms() {
        assert_eq!(
            effective_due_date(day("2026-08-01"), None),
            day("2026-08-31")
        );
        assert_eq!(DEFAULT_PAYMENT_TERMS_DAYS, 30);
    }

    #[test]
    fn test_display_terms_days_null_due_ignores_current_terms() {
        assert_eq!(display_terms_days(None, Some(7), Some(14)), 30);
        assert_eq!(
            display_terms_days(Some(day("2026-08-15")), Some(7), Some(14)),
            7
        );
    }

    #[test]
    fn customer_terms_win_over_the_business() {
        let due = |customer, team| compute_due_date(day("2026-01-31"), customer, team);
        assert_eq!(due(Some(0), Some(14)), day("2026-01-31"));
        assert_eq!(due(None, Some(14)), day("2026-02-14"));
        assert_eq!(due(None, None), day("2026-03-02"));
    }
}
