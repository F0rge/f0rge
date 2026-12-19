//! Payments: recording money in and out, applying money on account, and voiding.
//!
//! Every change locks the invoice or bill first (`FOR UPDATE`), so two payments never see the
//! same balance. Documents are locked in the order of their IDs.

use chrono::{Datelike, Months, NaiveDate};
use rust_decimal::Decimal;
use uuid::Uuid;

use super::{
    books_events, books_periods::assert_date_postable, ledger, numbering, party_archive,
    tax_invoice_issue::apply_deposits, tax_invoices as invoice_cases,
};
use crate::{
    domain::{
        accounts::{CODE_AR, CODE_BANK, CODE_DEPOSITS},
        bills::Bill,
        books_events::{BooksDocumentType, BooksEventAction},
        error::{Error, Found, Result},
        journals::{Journal, JournalDocumentType, JournalScope, Posting, PostingLine},
        landed_cost::{convert_bill_to_zar, resolve_fx},
        money::cents,
        numbering::DocumentType,
        page::{Page, PageParams},
        payments::{
            NewPayment, Payment, PaymentAllocation, PaymentDirection, PaymentDocuments,
            PaymentFilter, PaymentOpenDocument, PaymentResponse, PaymentSummary, Settled, document,
            outgoing_lines, require_reducing,
        },
        pricing::two_decimals,
        printed_document::DocumentData,
        settlement::{assert_payment_cents, booked_portion, overpayment_message},
        suppliers::normalize_currency,
        tax_invoices::{Deposits, TaxInvoice},
        time::UtcTimestamp,
    },
    infrastructure::db::{
        Tx, accounts, bills, credit_notes, customers, journals, payments, suppliers, tax_invoices,
    },
};

const NOT_FOUND: &str = "Payment not found";

// Reading.

pub fn list(
    tx: &mut Tx<'_>,
    params: &PageParams,
    filter: PaymentFilter,
) -> Result<Page<PaymentResponse>> {
    let page = payments::list_page(tx, params, filter)?;
    Ok(Page {
        items: responses(tx, page.items)?,
        total: page.total,
    })
}

/// In no particular order.
pub fn list_by_ids(tx: &mut Tx<'_>, ids: &[Uuid]) -> Result<Vec<PaymentResponse>> {
    let found = payments::list_by_ids(tx, ids)?;
    responses(tx, found)
}

/// Payments as the API shows them, with the names of what they settle.
pub fn responses(tx: &mut Tx<'_>, payments: Vec<Payment>) -> Result<Vec<PaymentResponse>> {
    let documents = documents_of(tx, &payments)?;
    Ok(payments
        .into_iter()
        .map(|payment| PaymentResponse::new(payment, &documents))
        .collect())
}

pub fn get(tx: &mut Tx<'_>, id: Uuid) -> Result<PaymentResponse> {
    let payment = payments::by_id(tx, id)?.found(NOT_FOUND)?;
    let documents = documents_of(tx, std::slice::from_ref(&payment))?;
    Ok(PaymentResponse::new(payment, &documents))
}

fn documents_of(tx: &mut Tx<'_>, payments: &[Payment]) -> Result<PaymentDocuments> {
    let allocations = || payments.iter().flat_map(|payment| &payment.allocations);
    let own = payments.iter().filter_map(|payment| payment.invoice_id);
    let invoices: Vec<Uuid> = own
        .chain(allocations().filter_map(|row| row.invoice_id))
        .collect();
    let own = payments.iter().filter_map(|payment| payment.bill_id);
    let bills: Vec<Uuid> = own
        .chain(allocations().filter_map(|row| row.bill_id))
        .collect();
    let of_customers: Vec<Uuid> = payments.iter().filter_map(|row| row.customer_id).collect();
    let of_suppliers: Vec<Uuid> = payments.iter().filter_map(|row| row.supplier_id).collect();
    let team_id = tx.team_id()?;
    let mut parties = Vec::new();
    if !of_customers.is_empty() {
        let found = customers::list_by_ids(tx, team_id, &of_customers)?;
        parties.extend(found.into_iter().map(|row| (row.id, row.name)));
    }
    parties.extend(suppliers::names_by_ids(tx, &of_suppliers)?);
    Ok(PaymentDocuments {
        invoices: tax_invoices::paid(tx, &invoices)?,
        bills: bills::paid(tx, &bills)?,
        parties,
    })
}

/// Invoices (money in) or bills (money out) that still owe something, oldest first.
pub fn open_documents(
    tx: &mut Tx<'_>,
    direction: PaymentDirection,
) -> Result<Vec<PaymentOpenDocument>> {
    let mut found = match direction {
        PaymentDirection::In => tax_invoices::open_documents(tx)?,
        PaymentDirection::Out => bills::open_documents(tx)?,
    };
    found.sort_by(|one, other| {
        (one.issue_date, &one.number).cmp(&(other.issue_date, &other.number))
    });
    Ok(found)
}

/// This month's totals and what no bank line explains yet, without voided payments.
pub fn summary(tx: &mut Tx<'_>) -> Result<PaymentSummary> {
    let today = tx.today();
    let start = today.with_day(1).unwrap_or(today);
    let end = start.checked_add_months(Months::new(1)).unwrap_or(start);
    let totals = payments::totals_by_direction(tx, start, end)?;
    let of = |wanted: PaymentDirection| {
        let found = totals.iter().find(|(direction, ..)| *direction == wanted);
        found.map_or((0, Decimal::ZERO), |(_, count, sum)| {
            (*count, sum.unwrap_or_default())
        })
    };
    let (received_count, received) = of(PaymentDirection::In);
    let (paid_count, paid) = of(PaymentDirection::Out);
    let (unreconciled_count, unreconciled) = payments::unreconciled(tx)?;
    Ok(PaymentSummary {
        received_this_month_zar: cents(received),
        received_this_month_count: received_count,
        paid_this_month_zar: cents(paid),
        paid_this_month_count: paid_count,
        unreconciled_count,
        unreconciled_net_zar: cents(unreconciled.unwrap_or_default()),
    })
}

/// Locks a payment for a change.
pub fn lock(tx: &mut Tx<'_>, id: Uuid) -> Result<Payment> {
    payments::lock(tx, id)?.found(NOT_FOUND)
}

// Recording.

/// Records a payment into or out of a bank or cash account, account 1100 unless another is
/// named.
pub fn create(
    tx: &mut Tx<'_>,
    new: &NewPayment,
    bank_account_id: Option<Uuid>,
    user_id: Option<Uuid>,
) -> Result<PaymentResponse> {
    let id = stage_create(tx, new, bank_account_id, user_id)?;
    get(tx, id)
}

pub fn stage_create(
    tx: &mut Tx<'_>,
    new: &NewPayment,
    bank_account_id: Option<Uuid>,
    user_id: Option<Uuid>,
) -> Result<Uuid> {
    let code = match bank_account_id {
        None => CODE_BANK.to_owned(),
        Some(id) => {
            let team_id = tx.team_id()?;
            accounts::lock_for_posting(tx, team_id, &[id])?
                .into_iter()
                .find(|account| account.is_bank && !account.is_archived)
                .ok_or_else(|| Error::validation("Choose an active bank or cash account."))?
                .code
        }
    };
    let payment = stage(tx, new, user_id, &code)?;
    Ok(payment.id)
}

/// Every check of `stage` for a payment of one document, without recording it. The bank lane
/// checks a whole batch this way before it stages any part. It takes the document's lock.
pub fn validate(tx: &mut Tx<'_>, new: &NewPayment) -> Result<()> {
    match new.direction {
        PaymentDirection::In => {
            prepare_in(tx, new)?;
        }
        PaymentDirection::Out => {
            prepare_out(tx, new)?;
        }
    }
    assert_date_postable(tx, new.paid_on)
}

/// Records a payment with its journal, history and the document's new balance, as a part of
/// the caller's work. `bank_account_code` is where the money is. Returns it as stored.
///
/// On a refusal nothing may be kept: let it end your transaction or `unit_of_work`.
pub fn stage(
    tx: &mut Tx<'_>,
    new: &NewPayment,
    user_id: Option<Uuid>,
    bank_account_code: &str,
) -> Result<Payment> {
    if new.allocations.is_some() || new.party_id.is_some() {
        return stage_allocated(tx, new, user_id, bank_account_code);
    }
    match new.direction {
        PaymentDirection::In => stage_in(tx, new, user_id, bank_account_code),
        PaymentDirection::Out => stage_out(tx, new, user_id, bank_account_code),
    }
}

/// `stage` for money in for one invoice.
pub fn stage_in(
    tx: &mut Tx<'_>,
    new: &NewPayment,
    user_id: Option<Uuid>,
    bank_account_code: &str,
) -> Result<Payment> {
    let (amount, invoice) = prepare_in(tx, new)?;
    let lines = [
        PostingLine::debit(bank_account_code, amount),
        PostingLine::credit(CODE_AR, amount),
    ];
    let draft = Payment {
        invoice_id: Some(invoice.id),
        ..unnumbered(tx, new, bank_account_code, amount, "ZAR")
    };
    let payment = record(tx, draft, &lines, user_id)?;
    add_paid(tx, &invoice, amount)?;
    Ok(payment)
}

/// The amount in cents and the locked invoice.
fn prepare_in(tx: &mut Tx<'_>, new: &NewPayment) -> Result<(Decimal, TaxInvoice)> {
    let invoice_id = new
        .invoice_id
        .ok_or_else(|| Error::validation("invoice_id is required for payment in"))?;
    if new.bill_id.is_some() {
        return Err(Error::validation("bill_id must not be set for payment in"));
    }
    require_rand(&normalize_currency(Some(&new.currency)))?;
    let amount = assert_payment_cents(new.amount)?;
    Ok((amount, invoice_for(tx, invoice_id, amount)?))
}

fn require_rand(currency: &str) -> Result<()> {
    if currency != "ZAR" {
        return Err(Error::validation("Invoice payments must be in ZAR"));
    }
    Ok(())
}

/// Locks an invoice that still owes at least `amount`.
fn invoice_for(tx: &mut Tx<'_>, id: Uuid, amount: Decimal) -> Result<TaxInvoice> {
    let invoice = invoice_cases::lock(tx, id)?;
    let remaining = invoice_owing(tx, &invoice)?;
    if amount > remaining {
        let message = overpayment_message(remaining, "ZAR", &invoice.invoice_number);
        return Err(Error::validation(message));
    }
    Ok(invoice)
}

/// What is left to collect. Refuses an invoice that payments and credit notes cover.
pub fn invoice_owing(tx: &mut Tx<'_>, invoice: &TaxInvoice) -> Result<Decimal> {
    let remaining = invoice.balance();
    if remaining > Decimal::ZERO {
        return Ok(remaining);
    }
    if !invoice.is_fully_credited() {
        return Err(Error::validation("Invoice is already fully paid"));
    }
    let note = credit_notes::number_for_invoice(tx, invoice.id)?;
    Err(Error::validation(format!(
        "{} has nothing left to pay: it was credited by {}.",
        invoice.invoice_number,
        note.as_deref().unwrap_or("None")
    )))
}

fn add_paid(tx: &mut Tx<'_>, invoice: &TaxInvoice, amount: Decimal) -> Result<()> {
    let paid = TaxInvoice {
        amount_paid: cents(invoice.amount_paid + amount),
        ..invoice.clone()
    };
    let now = tx.now();
    tax_invoices::save(tx, invoice, &paid, now)?;
    Ok(())
}

/// Money out for one bill, with what it takes off the books.
struct Outgoing {
    bill: Bill,
    amount: Decimal,
    currency: String,
    fx_to_zar: Decimal,
    settlement_zar: Decimal,
    cleared_zar: Decimal,
}

fn stage_out(
    tx: &mut Tx<'_>,
    new: &NewPayment,
    user_id: Option<Uuid>,
    bank_account_code: &str,
) -> Result<Payment> {
    let out = prepare_out(tx, new)?;
    let lines = outgoing_lines(bank_account_code, out.settlement_zar, &[out.cleared_zar]);
    let draft = Payment {
        bill_id: Some(out.bill.id),
        fx_to_zar: out.fx_to_zar,
        amount_zar: out.settlement_zar,
        fx_gain_loss_zar: out.cleared_zar - out.settlement_zar,
        ..unnumbered(tx, new, bank_account_code, out.amount, &out.currency)
    };
    let payment = record(tx, draft, &lines, user_id)?;
    settle_bill(tx, &out.bill, out.amount, out.cleared_zar)?;
    Ok(payment)
}

fn prepare_out(tx: &mut Tx<'_>, new: &NewPayment) -> Result<Outgoing> {
    let bill_id = new
        .bill_id
        .ok_or_else(|| Error::validation("bill_id is required for payment out"))?;
    if new.invoice_id.is_some() {
        return Err(Error::validation(
            "invoice_id must not be set for payment out",
        ));
    }
    let currency = normalize_currency(Some(&new.currency));
    let amount = assert_payment_cents(new.amount)?;
    let (bill, cleared_zar) = bill_for(tx, bill_id, amount, &currency)?;
    let fx_to_zar = resolve_fx(&currency, new.fx_to_zar)?;
    let settlement_zar = cents(convert_bill_to_zar(amount, &currency, fx_to_zar));
    require_reducing(settlement_zar)?;
    Ok(Outgoing {
        bill,
        amount,
        currency,
        fx_to_zar,
        settlement_zar,
        cleared_zar,
    })
}

/// Locks a bill that still owes at least `amount`, and works out the booked rand it clears.
fn bill_for(tx: &mut Tx<'_>, id: Uuid, amount: Decimal, currency: &str) -> Result<(Bill, Decimal)> {
    let bill = bills::lock(tx, id)?.found("Bill not found")?;
    bill.require_operational()?;
    if !bill.is_approved() {
        return Err(Error::validation(
            "Approve this bill before recording a payment against it.",
        ));
    }
    if bill.archived_at.is_some() {
        return Err(Error::validation(
            "Restore this bill before recording a payment against it.",
        ));
    }
    if currency != bill.currency {
        return Err(Error::validation(
            "Payment currency must match bill currency",
        ));
    }
    let remaining = cents(bill.amount_foreign - bill.amount_paid_foreign);
    if remaining <= Decimal::ZERO {
        return Err(Error::validation("Bill is already fully paid"));
    }
    if amount > remaining {
        let message = overpayment_message(remaining, currency, &bill.bill_number);
        return Err(Error::validation(message));
    }
    let cleared_zar = require_reducing(booked_portion(amount, &bill.booked()))?;
    Ok((bill, cleared_zar))
}

/// Takes a payment off what is owed on a bill, or puts it back with negative amounts.
fn settle_bill(
    tx: &mut Tx<'_>,
    before: &Bill,
    amount: Decimal,
    cleared_zar: Decimal,
) -> Result<()> {
    let mut bill = before.clone();
    bill.settle(amount, cleared_zar);
    let now = tx.now();
    Ok(bills::save(tx, before, &bill, now)?)
}

/// The payment without its number, in rand unless the caller says otherwise.
fn unnumbered(
    tx: &Tx<'_>,
    new: &NewPayment,
    bank_account_code: &str,
    amount: Decimal,
    currency: &str,
) -> Payment {
    let now = tx.now();
    Payment {
        id: Uuid::new_v4(),
        payment_number: String::new(),
        direction: new.direction,
        invoice_id: None,
        bill_id: None,
        customer_id: None,
        supplier_id: None,
        bank_account_code: Some(bank_account_code.to_owned()),
        amount,
        currency: currency.to_owned(),
        fx_to_zar: Decimal::ONE,
        amount_zar: amount,
        fx_gain_loss_zar: Decimal::ZERO,
        paid_on: new.paid_on,
        tender: new.tender,
        reference: new.reference.clone(),
        is_reconciled: false,
        reconciled_at: None,
        voided_at: None,
        voided_by_id: None,
        void_reason: None,
        created_at: now,
        updated_at: now,
        allocations: Vec::new(),
    }
}

/// Numbers, stores and posts a payment, and starts its history.
fn record(
    tx: &mut Tx<'_>,
    mut payment: Payment,
    lines: &[PostingLine],
    user_id: Option<Uuid>,
) -> Result<Payment> {
    payment.payment_number = numbering::allocate(tx, DocumentType::Payment)?;
    let stored = payments::insert(tx, &payment)?;
    let movement = match payment.direction {
        PaymentDirection::In => "received",
        PaymentDirection::Out => "sent",
    };
    let memo = format!("Payment {} {movement}", payment.payment_number);
    let posting = Posting::new(JournalDocumentType::Payment, payment.id, &memo, lines);
    ledger::post(tx, &posting.on(payment.paid_on))?;
    log(tx, payment.id, BooksEventAction::Created, user_id, None)?;
    Ok(stored)
}

fn log(
    tx: &mut Tx<'_>,
    payment_id: Uuid,
    action: BooksEventAction,
    user_id: Option<Uuid>,
    note: Option<&str>,
) -> Result<()> {
    let document = BooksDocumentType::Payment;
    books_events::record(tx, document, payment_id, action, user_id, note)
}

/// A payment of a customer or supplier, divided over several of their documents. What a
/// customer pays beyond that stays on account; money out must be divided in full.
fn stage_allocated(
    tx: &mut Tx<'_>,
    new: &NewPayment,
    user_id: Option<Uuid>,
    bank_account_code: &str,
) -> Result<Payment> {
    let party_id = new
        .party_id
        .filter(|_| new.invoice_id.is_none() && new.bill_id.is_none())
        .ok_or_else(|| {
            Error::validation("Choose a party and use allocations to select documents.")
        })?;
    let amount = assert_payment_cents(new.amount)?;
    let portions = new
        .allocations
        .iter()
        .flatten()
        .map(|(id, amount)| Ok((*id, assert_payment_cents(*amount)?)))
        .collect::<Result<Vec<(Uuid, Decimal)>>>()?;
    // Reconciliation batches lock their documents in this order too.
    let mut in_order = portions.clone();
    in_order.sort_unstable();
    if in_order.windows(2).any(|pair| pair[0].0 == pair[1].0) {
        return Err(Error::validation("Allocate each document only once."));
    }
    let allocated: Decimal = portions.iter().map(|(_, amount)| amount).sum();
    if allocated > amount {
        return Err(Error::validation("Allocations exceed the payment amount."));
    }
    let currency = normalize_currency(Some(&new.currency));
    match new.direction {
        PaymentDirection::In => {
            require_rand(&currency)?;
            party_archive::require_active_customer(tx, party_id)?;
        }
        PaymentDirection::Out => {
            if allocated != amount {
                return Err(Error::validation("Allocate the full amount to bills."));
            }
            party_archive::require_active_supplier(tx, party_id)?;
        }
    }
    let fx_to_zar = resolve_fx(&currency, new.fx_to_zar)?;
    let amount_zar = cents(convert_bill_to_zar(amount, &currency, fx_to_zar));
    require_reducing(amount_zar)?;
    let mut draft = Payment {
        fx_to_zar,
        amount_zar,
        ..unnumbered(tx, new, bank_account_code, amount, &currency)
    };
    let lines = match new.direction {
        PaymentDirection::In => {
            draft.customer_id = Some(party_id);
            draft.allocations = allocate_to_invoices(tx, party_id, &in_order)?;
            let mut lines = vec![PostingLine::debit(bank_account_code, amount)];
            let cleared = portions.iter();
            lines.extend(cleared.map(|(_, portion)| PostingLine::credit(CODE_AR, *portion)));
            if allocated < amount {
                lines.push(PostingLine::credit(CODE_DEPOSITS, amount - allocated));
            }
            lines
        }
        PaymentDirection::Out => {
            draft.supplier_id = Some(party_id);
            draft.allocations = allocate_to_bills(tx, party_id, &in_order, &currency, fx_to_zar)?;
            let booked: Vec<Decimal> = draft
                .allocations
                .iter()
                .map(|row| row.cleared_zar)
                .collect();
            draft.fx_gain_loss_zar = booked.iter().sum::<Decimal>() - amount_zar;
            outgoing_lines(bank_account_code, amount_zar, &booked)
        }
    };
    record(tx, draft, &lines, user_id)
}

fn allocate_to_invoices(
    tx: &mut Tx<'_>,
    customer_id: Uuid,
    portions: &[(Uuid, Decimal)],
) -> Result<Vec<PaymentAllocation>> {
    let mut rows = Vec::with_capacity(portions.len());
    for (id, portion) in portions {
        let invoice = invoice_for(tx, *id, *portion)?;
        if invoice.customer_id != customer_id {
            return Err(Error::validation(
                "Choose invoices for the selected customer.",
            ));
        }
        add_paid(tx, &invoice, *portion)?;
        rows.push(invoice_allocation(invoice.id, *portion, None));
    }
    Ok(rows)
}

fn invoice_allocation(
    invoice_id: Uuid,
    amount: Decimal,
    applied_on: Option<NaiveDate>,
) -> PaymentAllocation {
    PaymentAllocation {
        id: Uuid::new_v4(),
        invoice_id: Some(invoice_id),
        bill_id: None,
        amount,
        amount_zar: amount,
        cleared_zar: amount,
        applied_on,
        reversed_at: None,
    }
}

fn allocate_to_bills(
    tx: &mut Tx<'_>,
    supplier_id: Uuid,
    portions: &[(Uuid, Decimal)],
    currency: &str,
    fx_to_zar: Decimal,
) -> Result<Vec<PaymentAllocation>> {
    let mut rows = Vec::with_capacity(portions.len());
    let (mut so_far, mut so_far_zar) = (Decimal::ZERO, Decimal::ZERO);
    for (id, portion) in portions {
        let (bill, cleared_zar) = bill_for(tx, *id, *portion, currency)?;
        if bill.supplier_id != supplier_id {
            return Err(Error::validation("Choose bills for the selected supplier."));
        }
        settle_bill(tx, &bill, *portion, cleared_zar)?;
        // The bank movement is rounded once, so the portions must add up to it.
        so_far += portion;
        let converted = cents(convert_bill_to_zar(so_far, currency, fx_to_zar));
        rows.push(PaymentAllocation {
            id: Uuid::new_v4(),
            invoice_id: None,
            bill_id: Some(bill.id),
            amount: *portion,
            amount_zar: converted - so_far_zar,
            cleared_zar,
            applied_on: None,
            reversed_at: None,
        });
        so_far_zar = converted;
    }
    Ok(rows)
}

// Money on account.

/// Uses money a customer left on account for one of their invoices.
pub fn apply_on_account(
    tx: &mut Tx<'_>,
    payment_id: Uuid,
    invoice_id: Uuid,
    amount: Decimal,
    applied_on: NaiveDate,
    user_id: Uuid,
) -> Result<()> {
    let payment = lock(tx, payment_id)?;
    let amount = assert_payment_cents(amount)?;
    if amount > payment.amount_on_account() {
        return Err(Error::validation(
            "This payment does not have that much money on account.",
        ));
    }
    if applied_on < payment.paid_on {
        return Err(Error::validation(
            "The application date cannot be before the payment date.",
        ));
    }
    let invoice = invoice_for(tx, invoice_id, amount)?;
    if Some(invoice.customer_id) != payment.customer_id {
        return Err(Error::validation(
            "Choose an invoice for the selected customer.",
        ));
    }
    if applied_on < invoice.issue_date {
        return Err(Error::validation(
            "The application date cannot be before the invoice date.",
        ));
    }
    let allocation = invoice_allocation(invoice.id, amount, Some(applied_on));
    payments::insert_allocation(tx, payment.id, &allocation)?;
    let number = &invoice.invoice_number;
    let deposits = Deposits {
        source_id: allocation.id,
        memo: &format!("{} applied to {number}", payment.payment_number),
        amount,
    };
    apply_deposits(tx, &deposits, applied_on)?;
    add_paid(tx, &invoice, amount)?;
    let note = format!("Applied R {} to {number}", two_decimals(amount));
    let action = BooksEventAction::Updated;
    log(tx, payment.id, action, Some(user_id), Some(&note))?;
    Ok(())
}

/// Puts applied money back on account.
pub fn reverse_application(
    tx: &mut Tx<'_>,
    payment_id: Uuid,
    allocation_id: Uuid,
    user_id: Uuid,
) -> Result<()> {
    let payment = lock(tx, payment_id)?;
    let allocation = payment
        .allocations
        .iter()
        .find(|row| row.id == allocation_id && row.is_active_application());
    let (allocation, invoice_id) = allocation
        .and_then(|row| Some((row, row.invoice_id?)))
        .ok_or_else(|| Error::validation("There is no active application to undo."))?;
    let invoice = tax_invoices::lock(tx, invoice_id)?.found("Invoice not found")?;
    let scope = ledger::journal_scope(tx);
    let entries = posted(tx, allocation.id, scope)?;
    if entries.is_empty() {
        return Err(Error::not_found("Application journal not found"));
    }
    let number = &invoice.invoice_number;
    let memo = format!("Undo {} application to {number}", payment.payment_number);
    for entry in &entries {
        assert_date_postable(tx, entry.entry_date)?;
        reverse(tx, entry, &memo, allocation.id)?;
    }
    add_paid(tx, &invoice, -allocation.amount)?;
    let now = UtcTimestamp(tx.now().and_utc());
    payments::set_allocation_reversed(tx, allocation.id, now)?;
    let note = format!("Undid application to {number}");
    let action = BooksEventAction::Updated;
    log(tx, payment.id, action, Some(user_id), Some(&note))?;
    Ok(())
}

fn posted(tx: &mut Tx<'_>, document_id: Uuid, scope: JournalScope) -> Result<Vec<Journal>> {
    let kind = JournalDocumentType::Payment;
    Ok(journals::list_posted_for_document(
        tx,
        kind,
        document_id,
        scope,
    )?)
}

fn reverse(tx: &mut Tx<'_>, entry: &Journal, memo: &str, document_id: Uuid) -> Result<()> {
    let document = (JournalDocumentType::Payment, document_id);
    ledger::reverse(tx, entry, memo, Some(document)).map(|_| ())
}

// Voiding.

/// Keeps the payment on record, reverses its journal and opens the balance again.
pub fn void(tx: &mut Tx<'_>, id: Uuid, reason: &str, user_id: Option<Uuid>) -> Result<()> {
    let payment = lock(tx, id)?;
    if payment.voided_at.is_some() {
        return Err(Error::validation("This payment is already voided"));
    }
    if payment.is_reconciled {
        return Err(Error::validation("A reconciled payment cannot be voided"));
    }
    stage_void(tx, &payment, reason, user_id)
}

/// Voids a payment from `lock`, as a part of the caller's work. Whether it may be voided is
/// for the caller to check.
pub fn stage_void(
    tx: &mut Tx<'_>,
    payment: &Payment,
    reason: &str,
    user_id: Option<Uuid>,
) -> Result<()> {
    if payment
        .allocations
        .iter()
        .any(PaymentAllocation::is_active_application)
    {
        return Err(Error::validation(
            "Undo the money on account applications before voiding this payment.",
        ));
    }
    // Rows of one payment name different documents, so this order is the order of the locks.
    let mut allocations: Vec<&PaymentAllocation> = payment
        .allocations
        .iter()
        .filter(|row| row.reversed_at.is_none())
        .collect();
    allocations.sort_by_key(|row| row.invoice_id.or(row.bill_id));
    let mut paid_invoices = Vec::new();
    let mut paid_bills = Vec::new();
    for row in allocations {
        if let Some(id) = row.invoice_id {
            paid_invoices.push((lock_invoice(tx, id)?, row.amount));
        } else if let Some(id) = row.bill_id {
            paid_bills.push((lock_bill(tx, id)?, row.amount, row.cleared_zar));
        }
    }
    if let Some(id) = payment.invoice_id {
        let invoice = lock_invoice(tx, id)?;
        invoice.require_operational()?;
        paid_invoices.push((invoice, payment.amount));
    } else if let Some(id) = payment.bill_id {
        let bill = lock_bill(tx, id)?;
        bill.require_operational()?;
        // What the payment cleared: the rand paid and the exchange difference.
        let cleared_zar = payment.amount_zar + payment.fx_gain_loss_zar;
        paid_bills.push((bill, payment.amount, cleared_zar));
    }
    let entries = posted(tx, payment.id, JournalScope::All)?;
    for entry in &entries {
        assert_date_postable(tx, entry.entry_date)?;
    }
    let memo = format!("Void of payment {}", payment.payment_number);
    for entry in &entries {
        reverse(tx, entry, &memo, payment.id)?;
    }
    for (invoice, amount) in paid_invoices {
        add_paid(tx, &invoice, -amount)?;
    }
    for (bill, amount, cleared_zar) in paid_bills {
        settle_bill(tx, &bill, -amount, -cleared_zar)?;
    }
    let now = tx.now();
    let voided = Payment {
        voided_at: Some(UtcTimestamp(now.and_utc())),
        voided_by_id: user_id,
        void_reason: Some(reason.to_owned()),
        ..payment.clone()
    };
    payments::save(tx, payment, &voided, now)?;
    let action = BooksEventAction::Voided;
    log(tx, payment.id, action, user_id, Some(reason))
}

fn lock_invoice(tx: &mut Tx<'_>, id: Uuid) -> Result<TaxInvoice> {
    tax_invoices::lock(tx, id)?.found("Invoice not found")
}

fn lock_bill(tx: &mut Tx<'_>, id: Uuid) -> Result<Bill> {
    bills::lock(tx, id)?.found("Bill not found")
}

// Printing.

/// What the printed receipt says.
pub fn document_data(tx: &mut Tx<'_>, id: Uuid) -> Result<DocumentData> {
    let payment = payments::by_id(tx, id)?.found(NOT_FOUND)?;
    let documents = documents_of(tx, std::slice::from_ref(&payment))?;
    let team_id = tx.team_id()?;
    let invoice = match payment.invoice_id {
        Some(id) => Some(tax_invoices::by_id(tx, id)?.found("Invoice not found")?),
        None => None,
    };
    let bill = match payment.bill_id {
        Some(id) => Some(bills::by_id(tx, id)?.found("Bill not found")?),
        None => None,
    };
    let customer_id = match &invoice {
        Some(invoice) => Some(invoice.customer_id),
        None => payment.customer_id,
    };
    let supplier_id = bill.as_ref().map(|bill| bill.supplier_id);
    let party = if let Some(id) = customer_id {
        let customer = customers::by_id(tx, team_id, id)?.found("Customer not found")?;
        (customer.name, customer.billing_address)
    } else if let Some(id) = supplier_id.or(payment.supplier_id) {
        let supplier = suppliers::by_id(tx, team_id, id)?.found("Supplier not found")?;
        (supplier.name, None)
    } else {
        ("-".into(), None)
    };
    let of_invoice = invoice.as_ref().map(Settled::Invoice);
    let of_bill = || {
        bill.as_ref().map(|bill| Settled::Bill {
            number: bill.display_number().to_owned(),
            currency: &bill.currency,
            amount_foreign: bill.amount_foreign,
            amount_paid_foreign: bill.amount_paid_foreign,
        })
    };
    let settled = of_invoice.or_else(of_bill);
    Ok(document(&payment, &documents, settled, party))
}
