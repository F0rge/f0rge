//! Tax invoice issue: the moment a tax invoice gets its number and issue date.
//!
//! Every sale document that bills a customer (till sale, layby, sales order, books invoice)
//! issues through here, inside its own transaction. The caller prices the lines and posts what
//! is its own: the payment, cost of goods, stock.

use chrono::NaiveDate;
use rust_decimal::Decimal;
use uuid::Uuid;

use super::{books_events, category_accounts, ledger, numbering, team_settings};
use crate::{
    domain::{
        accounts::{CODE_AR, CODE_DEPOSITS, CODE_VAT},
        books_events::{BooksDocumentType, BooksEventAction},
        error::Result,
        journals::{JournalDocumentType, Posting, PostingLine, collapse},
        numbering::DocumentType,
        payment_terms::compute_due_date,
        settlement::SettlementStatus,
        tax_invoices::{Deposits, InvoiceLine, NewInvoice, TaxInvoice},
    },
    infrastructure::db::{Tx, skus, tax_invoices},
};

/// Numbers and stores an invoice, posts it (1200 against sales and 2200), sets off the
/// deposits and adds the first line of its history. Returns it as stored, with its lines in
/// the order given.
///
/// Refuses an issue date in a locked books period (409), after it has written the invoice: let
/// the refusal end your transaction or `unit_of_work`.
pub fn issue(tx: &mut Tx<'_>, new: &NewInvoice<'_>) -> Result<(TaxInvoice, Vec<InvoiceLine>)> {
    let due_date = match new.due_date {
        Some(due_date) => due_date,
        None => {
            // Only reads: creating the settings would commit the caller's transaction.
            let settings = team_settings::find(tx)?;
            let team_days = settings.map(|settings| settings.payment_terms_days);
            compute_due_date(new.issue_date, new.terms_days, team_days)
        }
    };
    let subtotal: Decimal = new.lines.iter().map(|line| line.ex_vat).sum();
    let vat: Decimal = new.lines.iter().map(|line| line.vat_amount).sum();
    let total = subtotal + vat;
    let number = numbering::allocate(tx, DocumentType::Invoice)?;
    let now = tx.now();
    let invoice = TaxInvoice {
        id: Uuid::new_v4(),
        invoice_number: number,
        customer_id: new.customer_id,
        issue_date: new.issue_date,
        due_date: Some(due_date),
        subtotal_ex_vat: subtotal,
        vat_amount: vat,
        total_inc_vat: total,
        vat_rate: new.vat_rate,
        amount_paid: new
            .deposits
            .map_or(Decimal::ZERO, |deposits| deposits.amount),
        amount_credited: Decimal::ZERO,
        payment_status: SettlementStatus::Unpaid, // Worked out when it is stored.
        prices_include_vat: new.prices_include_vat,
        is_archive: false,
        on_account: new.on_account,
        note_printed: new.note_printed.clone(),
        note_internal: new.note_internal.clone(),
        sales_staff_id: new.sales_staff_id,
        source: new.source,
        archived_at: None,
        archived_by_id: None,
        created_at: now,
        updated_at: now,
    };
    let issued = tax_invoices::insert(tx, &invoice, &new.lines)?;

    let splits = new.lines.iter().map(|line| (line.sku_id, line.ex_vat));
    let sales = sales_accounts(tx, splits)?;
    let mut lines = vec![PostingLine::debit(CODE_AR, total)];
    lines.extend(
        sales
            .into_iter()
            .map(|(code, amount)| PostingLine::credit(code, amount)),
    );
    lines.push(PostingLine::credit(CODE_VAT, vat));
    let memo = format!("{} {}", new.memo, invoice.invoice_number);
    let lines = collapse(&lines);
    let posting = Posting::new(JournalDocumentType::Invoice, invoice.id, &memo, &lines);
    ledger::post(tx, &posting.on(new.issue_date))?;
    if let Some(deposits) = new.deposits
        && deposits.amount > Decimal::ZERO
    {
        apply_deposits(tx, &deposits, new.issue_date)?;
    }
    books_events::record(
        tx,
        BooksDocumentType::Invoice,
        invoice.id,
        BooksEventAction::Created,
        new.actor_user_id,
        new.event_note,
    )?;
    Ok(issued)
}

/// Moves deposits that were already collected from 2300 to receivables. Returns the journal's
/// ID. The caller adds the amount to the invoice's `amount_paid`.
pub fn apply_deposits(
    tx: &mut Tx<'_>,
    deposits: &Deposits<'_>,
    entry_date: NaiveDate,
) -> Result<Uuid> {
    let lines = [
        PostingLine::debit(CODE_DEPOSITS, deposits.amount),
        PostingLine::credit(CODE_AR, deposits.amount),
    ];
    let (id, memo) = (deposits.source_id, deposits.memo);
    let posting = Posting::new(JournalDocumentType::Payment, id, memo, &lines);
    ledger::post(tx, &posting.on(entry_date))
}

/// Each amount with the sales account of its SKU's category. An amount without a SKU (free
/// text, storefront delivery) goes to the general one.
pub(super) fn sales_accounts(
    tx: &mut Tx<'_>,
    splits: impl Iterator<Item = (Option<Uuid>, Decimal)>,
) -> Result<Vec<(String, Decimal)>> {
    let splits: Vec<(Option<Uuid>, Decimal)> = splits.collect();
    let ids: Vec<Uuid> = splits.iter().filter_map(|(sku_id, _)| *sku_id).collect();
    let team_id = tx.team_id()?;
    let known = if ids.is_empty() {
        Vec::new()
    } else {
        skus::list_by_ids(tx, team_id, &ids)?
    };
    let posting = category_accounts::posting(tx)?;
    Ok(splits
        .into_iter()
        .map(|(sku_id, amount)| {
            let sku = known.iter().find(|sku| Some(sku.id) == sku_id);
            let category = sku.and_then(|sku| sku.category.as_deref());
            (posting.sales_code(category).to_owned(), amount)
        })
        .collect())
}
