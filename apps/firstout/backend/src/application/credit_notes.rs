//! Credit notes: giving back an invoice, in full or for a return.

use uuid::Uuid;

use super::{ledger, numbering, sales_staff, tax_invoice_issue::sales_accounts, tax_invoices};
use crate::{
    domain::{
        accounts::{CODE_AR, CODE_VAT},
        credit_notes::{CreditNote, CreditNoteResponse, CreditedAmounts, document},
        error::{Error, Found, Result},
        journals::{JournalDocumentType, Posting, PostingLine, collapse},
        money::cents,
        numbering::DocumentType,
        page::{Page, PageParams},
        printed_document::DocumentData,
        tax_invoices::TaxInvoice,
    },
    infrastructure::db::{Tx, credit_notes, customers, skus, tax_invoices as invoices},
};

const NOT_FOUND: &str = "Credit note not found";

/// `invoice_ids` limits the list to these invoices.
pub fn list(
    tx: &mut Tx<'_>,
    params: &PageParams,
    invoice_ids: Option<&[Uuid]>,
) -> Result<Page<CreditNoteResponse>> {
    Ok(credit_notes::list_page(tx, params, invoice_ids)?)
}

/// In no particular order.
pub fn list_by_ids(tx: &mut Tx<'_>, ids: &[Uuid]) -> Result<Vec<CreditNoteResponse>> {
    Ok(credit_notes::list_by_ids(tx, ids)?)
}

pub fn get(tx: &mut Tx<'_>, id: Uuid) -> Result<CreditNoteResponse> {
    let found = credit_notes::list_by_ids(tx, &[id])?;
    found.into_iter().next().found(NOT_FOUND)
}

/// Credits a whole invoice. An invoice is credited once.
pub fn create(
    tx: &mut Tx<'_>,
    invoice_id: Uuid,
    reason: Option<String>,
) -> Result<CreditNoteResponse> {
    let invoice = tax_invoices::lock(tx, invoice_id)?;
    require_uncredited(tx, invoice_id)?;
    let lines = invoices::lines(tx, invoice_id)?;
    let credited = CreditedAmounts::in_full(&invoice, &lines);
    let note = issue(tx, &invoice, reason, &credited)?;
    get(tx, note.id)
}

/// A return checks this too, also under the invoice's lock.
pub fn require_uncredited(tx: &mut Tx<'_>, invoice_id: Uuid) -> Result<()> {
    if credit_notes::number_for_invoice(tx, invoice_id)?.is_some() {
        return Err(Error::conflict("This invoice has already been credited"));
    }
    Ok(())
}

/// Numbers, stores and posts a credit note dated today, at the invoice's VAT rate, and adds it
/// to what the invoice was credited. Nothing else writes `amount_credited`, so an invoice's
/// balance always equals what account 1200 holds for it.
///
/// `invoice` comes from `tax_invoices::lock`, and `require_uncredited` has passed.
pub fn issue(
    tx: &mut Tx<'_>,
    invoice: &TaxInvoice,
    reason: Option<String>,
    credited: &CreditedAmounts,
) -> Result<CreditNote> {
    let number = numbering::allocate(tx, DocumentType::CreditNote)?;
    let now = tx.now();
    let after = TaxInvoice {
        amount_credited: cents(invoice.amount_credited + credited.total_inc_vat),
        ..invoice.clone()
    };
    invoices::save(tx, invoice, &after, now)?;
    let note = CreditNote {
        id: Uuid::new_v4(),
        credit_note_number: number,
        invoice_id: invoice.id,
        reason,
        issue_date: tx.today(),
        subtotal_ex_vat: credited.subtotal_ex_vat,
        vat_amount: credited.vat_amount,
        total_inc_vat: credited.total_inc_vat,
        vat_rate: invoice.vat_rate,
        created_at: now,
        updated_at: now,
    };
    let stored = credit_notes::insert(tx, &note)?;
    let mut lines: Vec<PostingLine> = sales_accounts(tx, credited.sales_splits.iter().copied())?
        .into_iter()
        .map(|(code, amount)| PostingLine::debit(code, amount))
        .collect();
    lines.push(PostingLine::debit(CODE_VAT, credited.vat_amount));
    lines.push(PostingLine::credit(CODE_AR, credited.total_inc_vat));
    let lines = collapse(&lines);
    let memo = format!("Credit note {}", note.credit_note_number);
    let posting = Posting::new(JournalDocumentType::CreditNote, note.id, &memo, &lines);
    ledger::post(tx, &posting.on(note.issue_date))?;
    Ok(stored)
}

/// What the printed credit note says.
pub fn document_data(tx: &mut Tx<'_>, id: Uuid) -> Result<DocumentData> {
    let note = credit_notes::by_id(tx, id)?.found(NOT_FOUND)?;
    let invoice = invoices::by_id(tx, note.invoice_id)?.found("Invoice not found")?;
    let lines = invoices::lines(tx, invoice.id)?;
    let ids: Vec<Uuid> = lines.iter().filter_map(|line| line.sku_id).collect();
    let team_id = tx.team_id()?;
    let skus = skus::list_by_ids(tx, team_id, &ids)?;
    let customer =
        customers::by_id(tx, team_id, invoice.customer_id)?.found("Customer not found")?;
    let served_by = sales_staff::served_by(tx, invoice.sales_staff_id)?;
    Ok(document(
        &note, &invoice, &lines, &customer, &skus, served_by,
    ))
}
