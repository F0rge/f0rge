//! Whether a customer may buy on account: not on hold and within their credit limit, unless a
//! colleague with the permission says why not to care.

use rust_decimal::Decimal;
use uuid::Uuid;

use super::pricing::keys_of;
use crate::{
    domain::{
        customers::{CREDIT_OVERRIDE_KEYS, Customer},
        error::{Error, Result},
        text::strip,
    },
    infrastructure::db::{Tx, customers},
};

/// What the request says about selling anyway, and who asks. `user_id` is `None` for work no
/// colleague asked for.
#[derive(Debug, Clone, Copy, Default)]
pub struct CreditOverride<'a> {
    pub wanted: bool,
    pub reason: Option<&'a str>,
    pub user_id: Option<Uuid>,
}

/// Checks the sale and returns the note to keep on it when the limits were overridden.
pub fn assert_allowed(
    tx: &mut Tx<'_>,
    customer: &Customer,
    sale_total: Decimal,
    credit: CreditOverride<'_>,
) -> Result<Option<String>> {
    if customer.is_walk_in() {
        return Ok(None);
    }
    let note = authorize_override(tx, credit)?;
    assert_not_held(customer, credit.wanted)?;
    assert_within_limit(tx, customer, sale_total, credit.wanted)?;
    Ok(note)
}

pub fn authorize_override(tx: &mut Tx<'_>, credit: CreditOverride<'_>) -> Result<Option<String>> {
    if !credit.wanted {
        return Ok(None);
    }
    let reason = strip(credit.reason.unwrap_or_default());
    if reason.is_empty() {
        return Err(Error::validation("credit_override_reason is required"));
    }
    let keys = keys_of(tx, credit.user_id)?;
    if !CREDIT_OVERRIDE_KEYS.iter().any(|key| keys.contains(*key)) {
        return Err(Error::forbidden("Credit override permission required"));
    }
    Ok(Some(format!("credit override: {reason}")))
}

pub fn assert_not_held(customer: &Customer, credit_override: bool) -> Result<()> {
    if customer.on_hold && !credit_override && !customer.is_walk_in() {
        return Err(blocked("Customer is on hold"));
    }
    Ok(())
}

/// What the customer owes on open invoices counts towards the limit.
pub fn assert_within_limit(
    tx: &mut Tx<'_>,
    customer: &Customer,
    sale_total: Decimal,
    credit_override: bool,
) -> Result<()> {
    let Some(limit) = customer.credit_limit else {
        return Ok(());
    };
    if credit_override || customer.is_walk_in() {
        return Ok(());
    }
    let today = tx.today();
    let totals = customers::invoice_totals(tx, &[customer.id], today)?;
    let open_zar = totals
        .get(&customer.id)
        .map_or(Decimal::ZERO, |totals| totals.open_zar);
    if open_zar + sale_total > limit {
        return Err(blocked("Customer exceeds credit limit"));
    }
    Ok(())
}

/// The code tells the till to offer an override.
fn blocked(message: &str) -> Error {
    Error::coded_conflict("customer_credit_blocked", message)
}
