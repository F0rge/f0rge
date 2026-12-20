//! Books invoices: issuing them by hand, what they owe, and their printed document.

use uuid::Uuid;

use super::{
    books_events,
    customer_credit::{self, CreditOverride},
    payments,
    sale_line_pricing::{PricingOptions, SaleLinePricing, authority_of},
    sales_staff, skus,
    suspect_price::{StoredUnit, line_warnings},
    tax_invoice_issue,
};
use crate::{
    domain::{
        accounts::CODE_BANK,
        books_events::{BooksDocumentType, BooksEventAction},
        customers::Customer,
        error::{Error, Found, Result},
        money::cents,
        page::{Page, PageParams},
        party_archive::assert_customer_active,
        payments::NewPayment,
        printed_document::DocumentData,
        sale_line_pricing::{SaleLineRequest, SalePricePreview},
        skus::Sku,
        tax_invoices::{
            InvoiceChange, InvoiceListItem, InvoiceRequest, InvoiceResponse, InvoiceSummary,
            NewInvoice, NewInvoiceLine, PaidAlready, RequestedLine, TaxInvoice, document,
            require_positive,
        },
        time::UtcTimestamp,
    },
    infrastructure::db::{
        Tx, customers, sales_staff as colleagues, skus as sku_rows, tax_invoices,
    },
};

const NOT_FOUND: &str = "Invoice not found";

pub fn list(tx: &mut Tx<'_>, params: &PageParams) -> Result<Page<InvoiceListItem>> {
    let page = tax_invoices::list_page(tx, params)?;
    Ok(Page {
        items: list_items(tx, page.items)?,
        total: page.total,
    })
}

/// In no particular order, and unlike `list` with imports.
pub fn list_by_ids(tx: &mut Tx<'_>, ids: &[Uuid]) -> Result<Vec<InvoiceListItem>> {
    let invoices = tax_invoices::list_by_ids(tx, ids)?;
    list_items(tx, invoices)
}

fn list_items(
    tx: &mut Tx<'_>,
    invoices: Vec<(TaxInvoice, String)>,
) -> Result<Vec<InvoiceListItem>> {
    let staff = invoices.iter().filter_map(|(row, _)| row.sales_staff_id);
    let names = tax_invoices::staff_names(tx, staff.collect())?;
    let today = tx.today();
    Ok(invoices
        .into_iter()
        .map(|(invoice, customer_name)| {
            let staff = invoice.sales_staff_id.and_then(|id| names.get(&id));
            InvoiceListItem::new(invoice, customer_name, staff.cloned(), today)
        })
        .collect())
}

pub fn summary(tx: &mut Tx<'_>) -> Result<InvoiceSummary> {
    let today = tx.today();
    let [owing, overdue, on_statement] = tax_invoices::totals(tx, today)?;
    let received = payments::summary(tx)?;
    Ok(InvoiceSummary {
        outstanding_zar: cents(owing.0.unwrap_or_default()),
        outstanding_count: owing.1,
        overdue_zar: cents(overdue.0.unwrap_or_default()),
        overdue_count: overdue.1,
        on_statement_zar: cents(on_statement.0.unwrap_or_default()),
        on_statement_count: on_statement.1,
        paid_this_month_zar: received.received_this_month_zar,
        paid_this_month_count: received.received_this_month_count,
    })
}

/// Locks an invoice for a change. An import refuses every change.
pub fn lock(tx: &mut Tx<'_>, id: Uuid) -> Result<TaxInvoice> {
    let invoice = tax_invoices::lock(tx, id)?.found(NOT_FOUND)?;
    invoice.require_operational()?;
    Ok(invoice)
}

/// `viewer_user_id` decides whether cost warnings name the cost; `None` sees none.
pub fn get(tx: &mut Tx<'_>, id: Uuid, viewer_user_id: Option<Uuid>) -> Result<InvoiceResponse> {
    let invoice = tax_invoices::by_id(tx, id)?.found(NOT_FOUND)?;
    let lines = tax_invoices::lines(tx, id)?;
    let customer = customer_of(tx, &invoice)?;
    let staff = match invoice.sales_staff_id {
        Some(id) => colleagues::by_id(tx, id)?.map(|colleague| colleague.name),
        None => None,
    };
    let units: Vec<StoredUnit> = lines
        .iter()
        .map(|line| StoredUnit {
            sku_id: line.sku_id,
            unit_ex_vat: line.unit_ex_vat,
            discount_percent: line.discount_percent,
        })
        .collect();
    let inclusive_rate = invoice.prices_include_vat.then_some(invoice.vat_rate);
    let warnings = line_warnings(tx, &units, viewer_user_id, inclusive_rate)?;
    let today = tx.today();
    Ok(InvoiceResponse::new(
        invoice,
        customer.name,
        staff,
        lines.into_iter().zip(warnings),
        today,
    ))
}

fn customer_of(tx: &mut Tx<'_>, invoice: &TaxInvoice) -> Result<Customer> {
    let team_id = tx.team_id()?;
    customers::by_id(tx, team_id, invoice.customer_id)?.found("Customer not found")
}

/// Hides an invoice from the active list, or shows it again. It stays in the books, VAT and
/// reports.
pub fn set_archived(
    tx: &mut Tx<'_>,
    id: Uuid,
    archived: bool,
    user_id: Uuid,
) -> Result<InvoiceResponse> {
    stage_set_archived(tx, id, archived, user_id)?;
    get(tx, id, Some(user_id))
}

pub fn stage_set_archived(tx: &mut Tx<'_>, id: Uuid, archived: bool, user_id: Uuid) -> Result<()> {
    let before = lock(tx, id)?;
    if before.archived_at.is_some() == archived {
        return Err(Error::validation(if archived {
            "This invoice is already archived"
        } else {
            "This invoice is not archived"
        }));
    }
    let now = tx.now();
    let invoice = TaxInvoice {
        archived_at: archived.then(|| UtcTimestamp(now.and_utc())),
        archived_by_id: archived.then_some(user_id),
        ..before.clone()
    };
    tax_invoices::save(tx, &before, &invoice, now)?;
    Ok(())
}

/// What staff may still change: the internal note and the colleague who made the sale. A
/// change of colleague moves commission, so the history names both.
pub fn update(tx: &mut Tx<'_>, id: Uuid, change: InvoiceChange, user_id: Uuid) -> Result<()> {
    let before = lock(tx, id)?;
    let mut invoice = before.clone();
    if let Some(note) = change.note_internal {
        invoice.note_internal = note;
    }
    if let Some(staff_id) = change.sales_staff_id {
        if let Some(staff_id) = staff_id {
            sales_staff::assert_assignable(tx, staff_id)?;
        }
        if staff_id != before.sales_staff_id {
            let old = staff_name(tx, before.sales_staff_id)?;
            let new = staff_name(tx, staff_id)?;
            books_events::record(
                tx,
                BooksDocumentType::Invoice,
                id,
                BooksEventAction::Updated,
                Some(user_id),
                Some(&format!("Sales colleague: {old} → {new}")),
            )?;
        }
        invoice.sales_staff_id = staff_id;
    }
    let now = tx.now();
    tax_invoices::save(tx, &before, &invoice, now)?;
    Ok(())
}

fn staff_name(tx: &mut Tx<'_>, id: Option<Uuid>) -> Result<String> {
    let colleague = match id {
        Some(id) => colleagues::by_id(tx, id)?,
        None => None,
    };
    Ok(colleague.map_or_else(|| "none".into(), |colleague| colleague.name))
}

/// The prices and totals exactly as issuing the invoice would store them.
pub fn preview(
    tx: &mut Tx<'_>,
    customer_id: Uuid,
    lines: &[RequestedLine],
    user_id: Uuid,
) -> Result<SalePricePreview> {
    let customer = active_customer(tx, customer_id)?;
    let team_id = tx.team_id()?;
    let skus = sku_rows::list_by_ids(tx, team_id, &sku_ids(lines))?;
    price(tx, &customer, lines, &skus, Some(user_id), false)
}

fn sku_ids(lines: &[RequestedLine]) -> Vec<Uuid> {
    lines.iter().filter_map(|line| line.sku_id).collect()
}

fn active_customer(tx: &mut Tx<'_>, id: Uuid) -> Result<Customer> {
    let team_id = tx.team_id()?;
    let customer = customers::by_id(tx, team_id, id)?.found("Customer not found")?;
    assert_customer_active(customer.is_archived)?;
    Ok(customer)
}

/// A back-office invoice: it names a colleague as a till sale does, and is on account unless
/// it is already paid.
pub fn stage_create_manual(
    tx: &mut Tx<'_>,
    request: &InvoiceRequest,
    paid: Option<PaidAlready>,
    user_id: Uuid,
) -> Result<Uuid> {
    sales_staff::check_sale_colleague(tx, request.sales_staff_id)?;
    let on_account = paid.is_none();
    stage_with_payment(tx, request, Some(user_id), on_account, paid)
}

/// Prices, issues and, when it is already paid, settles an invoice. `user_id` is `None` for
/// work no colleague asked for: that may lower no price.
pub fn create(
    tx: &mut Tx<'_>,
    request: &InvoiceRequest,
    user_id: Option<Uuid>,
    on_account: bool,
    paid: Option<PaidAlready>,
) -> Result<InvoiceResponse> {
    let id = stage_with_payment(tx, request, user_id, on_account, paid)?;
    get(tx, id, user_id)
}

fn stage_with_payment(
    tx: &mut Tx<'_>,
    request: &InvoiceRequest,
    user_id: Option<Uuid>,
    on_account: bool,
    paid: Option<PaidAlready>,
) -> Result<Uuid> {
    let invoice = stage(tx, request, user_id, on_account)?;
    if let Some(paid) = paid {
        let payment = NewPayment {
            tender: Some(paid.tender.into()),
            reference: paid.reference,
            ..NewPayment::for_invoice(invoice.id, invoice.total_inc_vat, paid.paid_on)
        };
        payments::stage_in(tx, &payment, user_id, CODE_BANK)?;
    }
    Ok(invoice.id)
}

/// Issues an unpaid invoice as a part of the caller's work, such as a repeating invoice.
pub fn stage_create(
    tx: &mut Tx<'_>,
    request: &InvoiceRequest,
    user_id: Option<Uuid>,
) -> Result<TaxInvoice> {
    stage(tx, request, user_id, false)
}

fn stage(
    tx: &mut Tx<'_>,
    request: &InvoiceRequest,
    user_id: Option<Uuid>,
    on_account: bool,
) -> Result<TaxInvoice> {
    let skus = skus::lock(tx, &sku_ids(&request.lines))?;
    let customer = active_customer(tx, request.customer_id)?;
    let priced = price(tx, &customer, &request.lines, &skus, user_id, true)?;
    require_positive(priced.subtotal_ex_vat)?;
    let credit = CreditOverride {
        wanted: request.credit_override,
        reason: request.credit_override_reason.as_deref(),
        user_id,
    };
    let note = customer_credit::assert_allowed(tx, &customer, priced.total_inc_vat, credit)?;
    let lines = request
        .lines
        .iter()
        .zip(priced.lines)
        .map(|(line, price)| {
            Ok(NewInvoiceLine {
                description: line.description.clone(),
                // Python finds out when it writes the line, and fails the same way.
                qty: i32::try_from(line.qty).map_err(Error::internal)?,
                unit_ex_vat: price.unit_ex_vat,
                discount_percent: Some(price.discount_percent),
                ex_vat: price.ex_vat,
                inc_vat: price.inc_vat,
                vat_amount: price.vat_amount,
                sku_id: line.sku_id,
                price_warning: price.price_warning,
                till_no_stock_required: false,
            })
        })
        .collect::<Result<_>>()?;
    let (issue_date, rate) = (request.issue_date, priced.vat_rate);
    let new = NewInvoice {
        due_date: request.due_date,
        sales_staff_id: request.sales_staff_id,
        on_account,
        note_printed: request.note_printed.clone(),
        note_internal: request.note_internal.clone(),
        event_note: note.as_deref(),
        ..NewInvoice::new(&customer, issue_date, lines, rate, "Tax invoice", user_id)
    };
    Ok(tax_invoice_issue::issue(tx, &new)?.0)
}

/// Every line goes through the one price rule; a free-text line charges its own unit.
fn price(
    tx: &mut Tx<'_>,
    customer: &Customer,
    lines: &[RequestedLine],
    skus: &[Sku],
    user_id: Option<Uuid>,
    enforce: bool,
) -> Result<SalePricePreview> {
    let requests = lines
        .iter()
        .map(|line| {
            let sku = match line.sku_id {
                Some(id) => {
                    let sku = skus.iter().find(|sku| sku.id == id);
                    let sku = sku.found("SKU not found")?;
                    sku.assert_sellable()?;
                    Some(sku)
                }
                None => None,
            };
            Ok(SaleLineRequest {
                sku,
                quantity: line.qty,
                discount_percent: line.discount_percent,
                unit_ex_vat: line.unit_ex_vat,
                saved: None,
                saved_quantity: None,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let authority = authority_of(tx, user_id)?;
    let options = PricingOptions {
        enforce_required_list: true,
        vat_rate: None,
    };
    let pricing = SaleLinePricing::for_customer(tx, customer, authority, options)?;
    if enforce {
        pricing.price(tx, &requests)
    } else {
        pricing.preview(tx, &requests)
    }
}

/// What the printed invoice says.
pub fn document_data(tx: &mut Tx<'_>, id: Uuid) -> Result<DocumentData> {
    let invoice = tax_invoices::by_id(tx, id)?.found(NOT_FOUND)?;
    invoice.require_operational()?;
    let lines = tax_invoices::lines(tx, id)?;
    let ids: Vec<Uuid> = lines.iter().filter_map(|line| line.sku_id).collect();
    let team_id = tx.team_id()?;
    let skus = sku_rows::list_by_ids(tx, team_id, &ids)?;
    let customer = customer_of(tx, &invoice)?;
    let served_by = sales_staff::served_by(tx, invoice.sales_staff_id)?;
    document(&invoice, &lines, &customer, &skus, served_by)
}
