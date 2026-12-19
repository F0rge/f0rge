//! `sales_staff`, and the invoices and credit notes that earn them commission.

use chrono::NaiveDate;
use diesel::{
    dsl::{exists, max, sum},
    prelude::*,
};
use rust_decimal::Decimal;
use uuid::Uuid;

use super::{
    functions::lower,
    rows::row,
    schema::{
        credit_notes, customers, invoice_lines, quotes, sales_staff, stock_return_lines,
        stock_returns, tax_invoices,
    },
};
use crate::domain::{
    sales_staff::{CreditedLine, NewSalesColleague, SalesColleague},
    time::Timestamp,
};

row! {
    struct ColleagueRow in sales_staff for SalesColleague {
        id: Uuid,
        name: String,
        short_name: Option<String>,
        commission_rate: Decimal,
        is_active: bool,
        created_at: Timestamp,
        updated_at: Timestamp,
    }
}

/// By name, whatever the capitals. `None` lists everyone.
pub fn list(conn: &mut PgConnection, active: Option<bool>) -> QueryResult<Vec<SalesColleague>> {
    let mut query = sales_staff::table
        .order((lower(sales_staff::name), sales_staff::id))
        .select(ColleagueRow::as_select())
        .into_boxed();
    if let Some(active) = active {
        query = query.filter(sales_staff::is_active.eq(active));
    }
    let rows = query.load(conn)?;
    Ok(rows.into_iter().map(SalesColleague::from).collect())
}

pub fn by_id(conn: &mut PgConnection, id: Uuid) -> QueryResult<Option<SalesColleague>> {
    let found = sales_staff::table
        .find(id)
        .select(ColleagueRow::as_select())
        .first(conn)
        .optional()?;
    Ok(found.map(SalesColleague::from))
}

pub fn lock(conn: &mut PgConnection, id: Uuid) -> QueryResult<Option<SalesColleague>> {
    let found = sales_staff::table
        .find(id)
        .select(ColleagueRow::as_select())
        .for_update()
        .first(conn)
        .optional()?;
    Ok(found.map(SalesColleague::from))
}

pub fn any_active(conn: &mut PgConnection) -> QueryResult<bool> {
    let active = sales_staff::table.filter(sales_staff::is_active.eq(true));
    diesel::select(exists(active)).get_result(conn)
}

/// Whether an invoice or a quote names the colleague.
pub fn is_named(conn: &mut PgConnection, id: Uuid) -> QueryResult<bool> {
    let invoices = tax_invoices::table.filter(tax_invoices::sales_staff_id.eq(id));
    let on_quotes = quotes::table.filter(quotes::sales_staff_id.eq(id));
    diesel::select(exists(invoices).or(exists(on_quotes))).get_result(conn)
}

pub fn insert(
    conn: &mut PgConnection,
    colleague: &NewSalesColleague,
    now: Timestamp,
) -> QueryResult<SalesColleague> {
    diesel::insert_into(sales_staff::table)
        .values((
            sales_staff::id.eq(Uuid::new_v4()),
            sales_staff::name.eq(&colleague.name),
            sales_staff::short_name.eq(&colleague.short_name),
            sales_staff::commission_rate.eq(colleague.commission_rate),
            sales_staff::is_active.eq(colleague.is_active),
            sales_staff::created_at.eq(now),
            sales_staff::updated_at.eq(now),
        ))
        .returning(ColleagueRow::as_returning())
        .get_result(conn)
        .map(SalesColleague::from)
}

/// Writes the fields that differ from `before`, and no other. Call it only when one differs.
pub fn save(
    conn: &mut PgConnection,
    before: &SalesColleague,
    colleague: &SalesColleague,
    now: Timestamp,
) -> QueryResult<SalesColleague> {
    diesel::update(sales_staff::table.find(colleague.id))
        .set((
            (before.name != colleague.name).then(|| sales_staff::name.eq(&colleague.name)),
            (before.short_name != colleague.short_name)
                .then(|| sales_staff::short_name.eq(&colleague.short_name)),
            (before.commission_rate != colleague.commission_rate)
                .then(|| sales_staff::commission_rate.eq(colleague.commission_rate)),
            (before.is_active != colleague.is_active)
                .then(|| sales_staff::is_active.eq(colleague.is_active)),
            sales_staff::updated_at.eq(now),
        ))
        .returning(ColleagueRow::as_returning())
        .get_result(conn)
        .map(SalesColleague::from)
}

pub fn delete(conn: &mut PgConnection, id: Uuid) -> QueryResult<()> {
    diesel::delete(sales_staff::table.find(id)).execute(conn)?;
    Ok(())
}

/// An invoice of the month with its lines added up.
#[derive(Debug, Queryable)]
pub struct InvoiceRow {
    pub id: Uuid,
    pub invoice_number: String,
    pub issue_date: NaiveDate,
    pub sales_staff_id: Option<Uuid>,
    pub customer_name: String,
    pub commissionable_ex_vat: Option<Decimal>,
    pub excluded_ex_vat: Option<Decimal>,
}

/// Imported invoices are left out. An invoice without lines counts with nothing.
pub fn invoices_issued(
    conn: &mut PgConnection,
    (first, last): (NaiveDate, NaiveDate),
) -> QueryResult<Vec<InvoiceRow>> {
    let is_excluded = || invoice_lines::exclude_from_commission.assume_not_null();
    tax_invoices::table
        .inner_join(customers::table.on(customers::id.eq(tax_invoices::customer_id)))
        .left_join(invoice_lines::table.on(invoice_lines::invoice_id.eq(tax_invoices::id)))
        .filter(tax_invoices::issue_date.between(first, last))
        .filter(tax_invoices::is_archive.eq(false))
        .group_by(tax_invoices::id)
        .order((tax_invoices::issue_date, tax_invoices::invoice_number))
        .select((
            tax_invoices::id,
            tax_invoices::invoice_number,
            tax_invoices::issue_date,
            tax_invoices::sales_staff_id,
            // An invoice has one customer. Diesel cannot group by columns of two tables.
            max(customers::name).assume_not_null(),
            sum(invoice_lines::ex_vat.nullable()).aggregate_filter(is_excluded().eq(false)),
            sum(invoice_lines::ex_vat.nullable()).aggregate_filter(is_excluded().eq(true)),
        ))
        .load(conn)
}

/// A credit note of the month with the invoice it credits.
#[derive(Debug, Queryable)]
pub struct CreditNoteRow {
    pub id: Uuid,
    pub credit_note_number: String,
    pub issue_date: NaiveDate,
    pub invoice_id: Uuid,
    pub invoice_number: String,
    pub sales_staff_id: Option<Uuid>,
    pub customer_name: String,
}

pub fn credit_notes_issued(
    conn: &mut PgConnection,
    (first, last): (NaiveDate, NaiveDate),
) -> QueryResult<Vec<CreditNoteRow>> {
    credit_notes::table
        .inner_join(tax_invoices::table.on(tax_invoices::id.eq(credit_notes::invoice_id)))
        .inner_join(customers::table.on(customers::id.eq(tax_invoices::customer_id)))
        .filter(credit_notes::issue_date.between(first, last))
        .filter(tax_invoices::is_archive.eq(false))
        .order((credit_notes::issue_date, credit_notes::credit_note_number))
        .select((
            credit_notes::id,
            credit_notes::credit_note_number,
            credit_notes::issue_date,
            tax_invoices::id,
            tax_invoices::invoice_number,
            tax_invoices::sales_staff_id,
            customers::name,
        ))
        .load(conn)
}

type LineRow = (Uuid, Decimal, i32, i32, bool);

fn credited_lines(rows: Vec<LineRow>) -> Vec<(Uuid, CreditedLine)> {
    rows.into_iter()
        .map(
            |(id, ex_vat, quantity, credited_quantity, exclude_from_commission)| {
                let line = CreditedLine {
                    ex_vat,
                    quantity,
                    credited_quantity,
                    exclude_from_commission,
                };
                (id, line)
            },
        )
        .collect()
}

/// What the credit notes of stock returns credit, with the credit note's ID.
pub fn returned_lines(
    conn: &mut PgConnection,
    credit_note_ids: &[Uuid],
) -> QueryResult<Vec<(Uuid, CreditedLine)>> {
    let rows: Vec<LineRow> = stock_returns::table
        .inner_join(
            stock_return_lines::table.on(stock_return_lines::return_id.eq(stock_returns::id)),
        )
        .inner_join(
            invoice_lines::table.on(invoice_lines::id.eq(stock_return_lines::invoice_line_id)),
        )
        .filter(stock_returns::credit_note_id.eq_any(credit_note_ids))
        .select((
            stock_returns::credit_note_id.assume_not_null(),
            invoice_lines::ex_vat,
            invoice_lines::qty,
            stock_return_lines::qty,
            invoice_lines::exclude_from_commission,
        ))
        .load(conn)?;
    Ok(credited_lines(rows))
}

/// Every line of these invoices as credited in full, with the invoice's ID.
pub fn whole_invoice_lines(
    conn: &mut PgConnection,
    invoice_ids: &[Uuid],
) -> QueryResult<Vec<(Uuid, CreditedLine)>> {
    let rows: Vec<LineRow> = invoice_lines::table
        .filter(invoice_lines::invoice_id.eq_any(invoice_ids))
        .select((
            invoice_lines::invoice_id,
            invoice_lines::ex_vat,
            invoice_lines::qty,
            invoice_lines::qty,
            invoice_lines::exclude_from_commission,
        ))
        .load(conn)?;
    Ok(credited_lines(rows))
}
