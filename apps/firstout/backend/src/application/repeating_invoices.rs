//! Schedule edits and invoice issuance share a row lock.

use chrono::NaiveDate;
use rust_decimal::Decimal;
use uuid::Uuid;

use super::{party_archive::require_active_customer, tax_invoices};
use crate::{
    domain::{
        error::{Error, Found, Result},
        repeating_invoices::{
            RepeatingInvoiceChange, RepeatingInvoiceDraft, RepeatingInvoiceResponse,
            RepeatingInvoiceRunResponse,
        },
        tax_invoices::{InvoiceRequest, RequestedLine},
    },
    infrastructure::db::{Tx, repeating_invoices as schedules},
};

const NOT_FOUND: &str = "Repeating invoice not found";

pub fn list(tx: &mut Tx<'_>) -> Result<Vec<RepeatingInvoiceResponse>> {
    let today = tx.today();
    Ok(schedules::responses(tx, None, today)?)
}

/// Resolve workspace records by IDs in the current tenant.
pub fn list_by_ids(tx: &mut Tx<'_>, ids: &[Uuid]) -> Result<Vec<RepeatingInvoiceResponse>> {
    let today = tx.today();
    Ok(schedules::responses(tx, Some(ids), today)?)
}

pub fn get(tx: &mut Tx<'_>, id: Uuid) -> Result<RepeatingInvoiceResponse> {
    list_by_ids(tx, &[id])?.pop().found(NOT_FOUND)
}

pub fn create(tx: &mut Tx<'_>, new: RepeatingInvoiceDraft) -> Result<RepeatingInvoiceResponse> {
    require_active_customer(tx, new.customer_id)?;
    let (user, now) = (tx.user_id()?, tx.now());
    let id = schedules::insert(tx, &new, user, *now)?;
    get(tx, id)
}

/// Apply a partial schedule edit, also used by workspace record actions.
pub fn update(
    tx: &mut Tx<'_>,
    id: Uuid,
    change: RepeatingInvoiceChange,
) -> Result<RepeatingInvoiceResponse> {
    let before = schedules::lock(tx, id)?.found(NOT_FOUND)?;
    if let Some(customer) = change.customer_id.filter(|id| *id != before.customer_id) {
        require_active_customer(tx, customer)?;
    }
    let now = tx.now();
    schedules::update(tx, &before, &change, *now)?;
    get(tx, id)
}

pub fn delete(tx: &mut Tx<'_>, id: Uuid) -> Result<()> {
    let schedule = schedules::lock(tx, id)?.found(NOT_FOUND)?;
    match schedule.has_issued {
        Some(true) => Err(Error::conflict(
            "This schedule has issued invoices. You can pause it or set an end date.",
        )),
        None => Err(Error::conflict(
            "This schedule predates issue tracking. You can pause it or set an end date.",
        )),
        Some(false) => Ok(schedules::delete(tx, id)?),
    }
}

pub fn run(
    tx: &mut Tx<'_>,
    id: Uuid,
    expected: Option<NaiveDate>,
) -> Result<RepeatingInvoiceRunResponse> {
    // Capture the period before waiting for another occurrence to commit.
    let observed = match expected {
        Some(date) => Some(date),
        None => schedules::next_date(tx, id)?,
    };
    let schedule = schedules::lock(tx, id)?.found(NOT_FOUND)?;
    if Some(schedule.next_date) != observed {
        return Err(Error::conflict(
            "The next invoice date changed. Refresh the schedule and try again.",
        ));
    }
    let today = tx.today();
    if schedule.ended(today) {
        return Err(Error::validation(
            "This repeating invoice schedule has ended.",
        ));
    }
    if !schedule.is_active {
        return Err(Error::validation("Repeating invoice is not active"));
    }
    let lines = schedules::lines_for(tx, &[id])?
        .remove(&id)
        .unwrap_or_default();
    if lines.is_empty() {
        return Err(Error::validation("Repeating invoice has no lines"));
    }
    let lines = lines
        .into_iter()
        .map(|line| RequestedLine {
            description: line.description,
            qty: line.qty,
            unit_ex_vat: Some(line.unit_ex_vat),
            sku_id: None,
            discount_percent: Decimal::ZERO,
        })
        .collect();
    let request = InvoiceRequest::new(schedule.customer_id, schedule.next_date.min(today), lines);
    let user = Some(tx.user_id()?);
    let invoice = tax_invoices::stage_create(tx, &request, user)?;
    let next = schedule
        .following_date()
        .ok_or_else(|| Error::internal("Repeating invoice date overflow"))?;
    let now = tx.now();
    schedules::issued(tx, id, next, *now)?;
    Ok(RepeatingInvoiceRunResponse {
        schedule: get(tx, id)?,
        invoice: tax_invoices::get(tx, invoice.id, user)?,
    })
}
