//! `credit_notes`.

use chrono::NaiveDate;
use diesel::prelude::*;
use rust_decimal::Decimal;
use uuid::Uuid;

use super::{
    rows::row,
    schema::{credit_notes, customers, tax_invoices},
};
use crate::domain::{
    credit_notes::{CreditNote, CreditNoteResponse},
    page::{Page, PageParams},
    time::Timestamp,
};

row! {
    struct CreditNoteRow in credit_notes for CreditNote {
        id: Uuid,
        credit_note_number: String,
        invoice_id: Uuid,
        reason: Option<String>,
        issue_date: NaiveDate,
        subtotal_ex_vat: Decimal,
        vat_amount: Decimal,
        total_inc_vat: Decimal,
        vat_rate: Decimal,
        created_at: Timestamp,
        updated_at: Timestamp,
    }
}

/// With the invoice's number and the customer's email.
type ShownRow = (CreditNoteRow, String, Option<String>);

fn shown((row, invoice_number, customer_email): ShownRow) -> CreditNoteResponse {
    CreditNoteResponse::new(row.into(), invoice_number, customer_email)
}

pub fn by_id(conn: &mut PgConnection, id: Uuid) -> QueryResult<Option<CreditNote>> {
    let found = credit_notes::table
        .find(id)
        .select(CreditNoteRow::as_select())
        .first(conn)
        .optional()?;
    Ok(found.map(CreditNote::from))
}

/// The number of the credit note against an invoice: there is at most one.
pub fn number_for_invoice(
    conn: &mut PgConnection,
    invoice_id: Uuid,
) -> QueryResult<Option<String>> {
    credit_notes::table
        .filter(credit_notes::invoice_id.eq(invoice_id))
        .select(credit_notes::credit_note_number)
        .first(conn)
        .optional()
}

/// As the API shows them, in no order.
pub fn list_by_ids(conn: &mut PgConnection, ids: &[Uuid]) -> QueryResult<Vec<CreditNoteResponse>> {
    let rows: Vec<ShownRow> = credit_notes::table
        .inner_join(tax_invoices::table.on(tax_invoices::id.eq(credit_notes::invoice_id)))
        .inner_join(customers::table.on(customers::id.eq(tax_invoices::customer_id)))
        .filter(credit_notes::id.eq_any(ids))
        .select((
            CreditNoteRow::as_select(),
            tax_invoices::invoice_number,
            customers::email,
        ))
        .load(conn)?;
    Ok(rows.into_iter().map(shown).collect())
}

/// Latest first, of all invoices or of these. The search text may hold `%` and `_` wildcards.
pub fn list_page(
    conn: &mut PgConnection,
    params: &PageParams,
    invoice_ids: Option<&[Uuid]>,
) -> QueryResult<Page<CreditNoteResponse>> {
    let filtered = || {
        let mut query = credit_notes::table
            .inner_join(tax_invoices::table.on(tax_invoices::id.eq(credit_notes::invoice_id)))
            .inner_join(customers::table.on(customers::id.eq(tax_invoices::customer_id)))
            .into_boxed();
        if let Some(ids) = invoice_ids {
            query = query.filter(credit_notes::invoice_id.eq_any(ids));
        }
        if let Some(q) = &params.q {
            let pattern = format!("%{q}%");
            query = query.filter(
                credit_notes::credit_note_number
                    .ilike(pattern.clone())
                    .or(tax_invoices::invoice_number.ilike(pattern.clone()))
                    .or(customers::name.ilike(pattern)),
            );
        }
        query
    };
    let total = filtered().count().get_result(conn)?;
    let rows: Vec<ShownRow> = filtered()
        .order((
            credit_notes::issue_date.desc(),
            credit_notes::credit_note_number.desc(),
        ))
        .limit(params.limit)
        .offset(params.offset)
        .select((
            CreditNoteRow::as_select(),
            tax_invoices::invoice_number,
            customers::email,
        ))
        .load(conn)?;
    Ok(Page {
        items: rows.into_iter().map(shown).collect(),
        total,
    })
}

pub fn insert(conn: &mut PgConnection, note: &CreditNote) -> QueryResult<CreditNote> {
    diesel::insert_into(credit_notes::table)
        .values((
            credit_notes::id.eq(note.id),
            credit_notes::credit_note_number.eq(&note.credit_note_number),
            credit_notes::invoice_id.eq(note.invoice_id),
            credit_notes::reason.eq(&note.reason),
            credit_notes::issue_date.eq(note.issue_date),
            credit_notes::subtotal_ex_vat.eq(note.subtotal_ex_vat),
            credit_notes::vat_amount.eq(note.vat_amount),
            credit_notes::total_inc_vat.eq(note.total_inc_vat),
            credit_notes::vat_rate.eq(note.vat_rate),
            credit_notes::created_at.eq(note.created_at),
            credit_notes::updated_at.eq(note.updated_at),
        ))
        .returning(CreditNoteRow::as_returning())
        .get_result(conn)
        .map(CreditNote::from)
}
