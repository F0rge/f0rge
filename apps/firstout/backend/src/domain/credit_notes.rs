//! Credit notes: each takes back one tax invoice, in full or for what was returned.

use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    customers::Customer,
    document_template::DocumentKind,
    pricing::{pdf_unit_basis_note, pdf_unit_header, two_decimals},
    printed_document::DocumentData,
    skus::Sku,
    tax_invoices::{InvoiceLine, TaxInvoice, buyer, printed_line, sku_of},
    time::Timestamp,
};

#[derive(Debug, Clone, PartialEq)]
pub struct CreditNote {
    pub id: Uuid,
    pub credit_note_number: String,
    pub invoice_id: Uuid,
    pub reason: Option<String>,
    pub issue_date: NaiveDate,
    pub subtotal_ex_vat: Decimal,
    pub vat_amount: Decimal,
    pub total_inc_vat: Decimal,
    /// The invoice's rate, never today's (Firstout ADR 0003).
    pub vat_rate: Decimal,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// What a credit note gives back: the amounts, and how the sales part splits over SKUs.
#[derive(Debug, Clone)]
pub struct CreditedAmounts {
    pub subtotal_ex_vat: Decimal,
    pub vat_amount: Decimal,
    pub total_inc_vat: Decimal,
    /// A SKU decides which sales account is debited; `None` is the general one.
    pub sales_splits: Vec<(Option<Uuid>, Decimal)>,
}

impl CreditedAmounts {
    pub fn in_full(invoice: &TaxInvoice, lines: &[InvoiceLine]) -> Self {
        Self {
            subtotal_ex_vat: invoice.subtotal_ex_vat,
            vat_amount: invoice.vat_amount,
            total_inc_vat: invoice.total_inc_vat,
            sales_splits: lines
                .iter()
                .map(|line| (line.sku_id, line.ex_vat))
                .collect(),
        }
    }
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct CreditNoteResponse {
    pub id: Uuid,
    pub credit_note_number: String,
    pub invoice_id: Uuid,
    pub invoice_number: String,
    pub customer_email: Option<String>,
    pub reason: Option<String>,
    pub issue_date: NaiveDate,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub subtotal_ex_vat: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub vat_amount: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub total_inc_vat: Decimal,
    /// The rate the amounts use (0.15 is 15%), stored with the document.
    #[schema(value_type = String, pattern = r"^(?!^[-+.]*$)[+-]?0*\d*\.?\d*$")]
    pub vat_rate: Decimal,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl CreditNoteResponse {
    pub fn new(note: CreditNote, invoice_number: String, customer_email: Option<String>) -> Self {
        Self {
            id: note.id,
            credit_note_number: note.credit_note_number,
            invoice_id: note.invoice_id,
            invoice_number,
            customer_email,
            reason: note.reason,
            issue_date: note.issue_date,
            subtotal_ex_vat: note.subtotal_ex_vat,
            vat_amount: note.vat_amount,
            total_inc_vat: note.total_inc_vat,
            vat_rate: note.vat_rate,
            created_at: note.created_at,
            updated_at: note.updated_at,
        }
    }
}

/// What a credit note prints: every line of its invoice, and the amounts credited.
pub fn document(
    note: &CreditNote,
    invoice: &TaxInvoice,
    lines: &[InvoiceLine],
    customer: &Customer,
    skus: &[Sku],
    served_by: Option<String>,
) -> DocumentData {
    let basis = (invoice.prices_include_vat, note.vat_rate);
    let printed = lines
        .iter()
        .map(|line| printed_line(line, sku_of(line, skus), "", basis));
    let mut details = vec![("Against invoice".into(), invoice.invoice_number.clone())];
    if let Some(reason) = note.reason.as_deref().filter(|reason| !reason.is_empty()) {
        details.push(("Reason".into(), reason.to_owned()));
    }
    DocumentData {
        details,
        served_by,
        lines: printed.collect(),
        subtotal_ex_vat: Some(two_decimals(note.subtotal_ex_vat)),
        vat_amount: Some(two_decimals(note.vat_amount)),
        vat_rate: Some(note.vat_rate),
        unit_basis_note: Some(pdf_unit_basis_note(invoice.prices_include_vat).into()),
        unit_header: pdf_unit_header(invoice.prices_include_vat).into(),
        ..DocumentData::new(
            DocumentKind::CreditNote,
            note.credit_note_number.as_str(),
            note.issue_date.to_string(),
            buyer(customer),
            two_decimals(note.total_inc_vat),
        )
    }
}
