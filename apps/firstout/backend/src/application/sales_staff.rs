//! Sales colleagues, who a sale may name, and the monthly commission report.

use std::collections::HashMap;

use chrono::NaiveDate;
use uuid::Uuid;

use crate::{
    domain::{
        error::{Error, Found, Result},
        money::{HALF_EVEN, quantize},
        sales_staff::{
            CommissionDocument, CommissionReport, CreditedLine, NewSalesColleague, SalesColleague,
            SalesColleagueChange, commission_report as report, credited_split, month_bounds,
        },
    },
    infrastructure::db::{Tx, sales_staff},
};

/// `None` lists everyone.
pub fn list(tx: &mut Tx<'_>, active: Option<bool>) -> Result<Vec<SalesColleague>> {
    Ok(sales_staff::list(tx, active)?)
}

pub fn create(tx: &mut Tx<'_>, new: &NewSalesColleague) -> Result<SalesColleague> {
    let now = tx.now();
    Ok(sales_staff::insert(tx, new, now)?)
}

pub fn update(tx: &mut Tx<'_>, id: Uuid, change: SalesColleagueChange) -> Result<SalesColleague> {
    let before = lock(tx, id)?;
    let mut colleague = before.clone();
    change.apply(&mut colleague)?;
    if colleague == before {
        return Ok(colleague);
    }
    let now = tx.now();
    Ok(sales_staff::save(tx, &before, &colleague, now)?)
}

/// Only a colleague no invoice or quote names.
pub fn delete(tx: &mut Tx<'_>, id: Uuid) -> Result<()> {
    lock(tx, id)?;
    if sales_staff::is_named(tx, id)? {
        return Err(Error::conflict(
            "This colleague is named on invoices or quotes. Deactivate them instead.",
        ));
    }
    Ok(sales_staff::delete(tx, id)?)
}

fn lock(tx: &mut Tx<'_>, id: Uuid) -> Result<SalesColleague> {
    sales_staff::lock(tx, id)?.found("Sales colleague not found")
}

/// The name a printed document shows for who made the sale.
pub fn served_by(tx: &mut Tx<'_>, id: Option<Uuid>) -> Result<Option<String>> {
    let Some(id) = id else {
        return Ok(None);
    };
    let colleague = sales_staff::by_id(tx, id)?;
    Ok(colleague.map(|colleague| colleague.served_by().to_owned()))
}

/// For an old invoice: any colleague of this business, active or not.
pub fn assert_assignable(tx: &mut Tx<'_>, id: Uuid) -> Result<()> {
    sales_staff::by_id(tx, id)?.found("Sales colleague not found")?;
    Ok(())
}

/// A new sale names an active colleague whenever the business has one.
pub fn check_sale_colleague(tx: &mut Tx<'_>, id: Option<Uuid>) -> Result<()> {
    match id {
        Some(id) => {
            let colleague = sales_staff::by_id(tx, id)?;
            if !colleague.is_some_and(|colleague| colleague.is_active) {
                return Err(Error::validation("Choose an active sales colleague"));
            }
        }
        None => {
            if sales_staff::any_active(tx)? {
                return Err(Error::validation(
                    "Choose the sales colleague who made this sale",
                ));
            }
        }
    }
    Ok(())
}

/// `month` is `2026-12`.
pub fn commission_report(tx: &mut Tx<'_>, month: &str) -> Result<CommissionReport> {
    let bounds = month_bounds(month)?;
    let invoices = sales_staff::invoices_issued(tx, bounds)?.into_iter();
    let mut documents: Vec<_> = invoices
        .map(|invoice| {
            let cents = |sum: Option<_>| quantize(sum.unwrap_or_default(), 2, HALF_EVEN);
            let document = CommissionDocument {
                kind: "invoice",
                id: invoice.id,
                number: invoice.invoice_number.clone(),
                invoice_id: invoice.id,
                invoice_number: invoice.invoice_number,
                issue_date: invoice.issue_date,
                customer_name: invoice.customer_name,
                commissionable_ex_vat: cents(invoice.commissionable_ex_vat),
                excluded_ex_vat: cents(invoice.excluded_ex_vat),
            };
            (invoice.sales_staff_id, document)
        })
        .collect();
    documents.extend(credit_documents(tx, bounds)?);
    let colleagues = sales_staff::list(tx, None)?;
    Ok(report(bounds, colleagues, documents))
}

fn credit_documents(
    tx: &mut Tx<'_>,
    bounds: (NaiveDate, NaiveDate),
) -> Result<Vec<(Option<Uuid>, CommissionDocument)>> {
    let notes = sales_staff::credit_notes_issued(tx, bounds)?;
    if notes.is_empty() {
        return Ok(Vec::new());
    }
    // A return's credit note credits the returned units. Any other credits the whole invoice.
    let note_ids: Vec<Uuid> = notes.iter().map(|note| note.id).collect();
    let returned = grouped(sales_staff::returned_lines(tx, &note_ids)?);
    let in_full: Vec<Uuid> = notes
        .iter()
        .filter(|note| !returned.contains_key(&note.id))
        .map(|note| note.invoice_id)
        .collect();
    let whole = grouped(sales_staff::whole_invoice_lines(tx, &in_full)?);
    Ok(notes
        .into_iter()
        .map(|note| {
            let lines = returned
                .get(&note.id)
                .or_else(|| whole.get(&note.invoice_id));
            let (commissionable_ex_vat, excluded_ex_vat) =
                credited_split(lines.map(Vec::as_slice).unwrap_or_default());
            let document = CommissionDocument {
                kind: "credit_note",
                id: note.id,
                number: note.credit_note_number,
                invoice_id: note.invoice_id,
                invoice_number: note.invoice_number,
                issue_date: note.issue_date,
                customer_name: note.customer_name,
                commissionable_ex_vat,
                excluded_ex_vat,
            };
            (note.sales_staff_id, document)
        })
        .collect())
}

fn grouped(lines: Vec<(Uuid, CreditedLine)>) -> HashMap<Uuid, Vec<CreditedLine>> {
    let mut groups: HashMap<Uuid, Vec<CreditedLine>> = HashMap::new();
    for (id, line) in lines {
        groups.entry(id).or_default().push(line);
    }
    groups
}
