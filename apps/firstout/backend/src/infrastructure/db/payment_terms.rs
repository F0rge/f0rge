//! Open and overdue invoices as SQL conditions on `tax_invoices`.

use chrono::{NaiveDate, TimeDelta};
use diesel::{
    dsl::auto_type,
    prelude::*,
    sql_types::{Integer, Numeric},
};
use rust_decimal::Decimal;

use super::schema::tax_invoices;
use crate::domain::team_settings::DEFAULT_PAYMENT_TERMS_DAYS;

diesel::define_sql_function! {
    /// Half away from zero, like `domain::money::cents`.
    #[sql_name = "round"]
    fn round_places(value: Numeric, places: Integer) -> Numeric;
}

/// `domain::settlement::invoice_balance` in SQL.
#[auto_type]
pub fn invoice_balance() -> _ {
    let owing = tax_invoices::total_inc_vat - tax_invoices::amount_paid;
    round_places(owing - tax_invoices::amount_credited, 2_i32)
}

/// Invoices still owing past their due date. Due today is not overdue. An old invoice without
/// a due date counts 30 days from its issue date.
#[auto_type]
pub fn invoice_overdue(as_of: NaiveDate) -> _ {
    let cutoff: NaiveDate = as_of - TimeDelta::days(DEFAULT_PAYMENT_TERMS_DAYS as i64);
    let nothing: Decimal = Decimal::ZERO;
    tax_invoices::is_archive
        .eq(false)
        .and(invoice_balance().gt(nothing))
        .and(
            tax_invoices::due_date
                .is_not_null()
                .and(tax_invoices::due_date.lt(as_of))
                .or(tax_invoices::due_date
                    .is_null()
                    .and(tax_invoices::issue_date.lt(cutoff))),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_overdue_predicate_uses_strict_less_than_on_both_paths() {
        let query = tax_invoices::table
            .filter(invoice_overdue("2026-09-14".parse().unwrap()))
            .select(tax_invoices::id);
        let sql = diesel::debug_query::<diesel::pg::Pg, _>(&query).to_string();
        assert!(sql.contains("\"due_date\" <"), "{sql}");
        assert!(sql.contains("\"issue_date\" <"));
        assert!(!sql.contains("\"issue_date\" <="));
        assert!(!sql.contains("\"due_date\" <="));
        assert!(sql.contains("2026-08-15"));
    }
}
