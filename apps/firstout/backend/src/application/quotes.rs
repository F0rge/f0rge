//! Quote pricing, lifecycle, conversion and customer copies.

use std::collections::HashMap;

use chrono::Days;
use uuid::Uuid;

use super::{
    numbering,
    sale_line_pricing::{PricingOptions, SaleLinePricing, authority_of},
    sales_staff, settings, skus,
    suspect_price::{self, StoredUnit},
};
use crate::{
    domain::{
        customers::{Customer, assert_customer_active},
        document_template::DocumentKind,
        error::{Error, Found, Result},
        items_label::items_label,
        numbering::DocumentType,
        page::{Page, PageParams},
        pricing::{
            customer_price_warning, format_pdf_discount, format_pdf_unit, pdf_unit_basis_note,
            pdf_unit_header, shows_prices_including_vat, two_decimals,
        },
        printed_document::{DocumentData, DocumentLine, DocumentParty},
        quotes::{
            Quote, QuoteChange, QuoteDraft, QuoteLine, QuoteLineInput, QuoteLineResponse,
            QuoteListItem, QuoteResponse, QuoteStatus,
        },
        sale_line_pricing::{SaleLineRequest, SalePricePreview, SavedLine, line_amounts},
        skus::Sku,
    },
    infrastructure::db::{Tx, customers, quotes as db, skus as sku_rows},
};

pub fn create(tx: &mut Tx<'_>, draft: QuoteDraft, user_id: Uuid) -> Result<QuoteResponse> {
    let id = stage_create(tx, draft, user_id)?;
    get(tx, id, Some(user_id))
}

pub fn stage_create(tx: &mut Tx<'_>, draft: QuoteDraft, user_id: Uuid) -> Result<Uuid> {
    let (quote, lines) = prepare_draft(tx, draft, user_id)?;
    stage_draft(tx, quote, lines)
}

/// Prices a draft before any document number is allocated. Used by the MCP draft tool.
pub fn prepare_draft(
    tx: &mut Tx<'_>,
    draft: QuoteDraft,
    user_id: Uuid,
) -> Result<(Quote, Vec<QuoteLine>)> {
    let customer = customer(tx, draft.customer_id)?;
    assert_customer_active(customer.is_archived)?;
    if let Some(id) = draft.sales_staff_id {
        sales_staff::check_sale_colleague(tx, Some(id))?;
    }
    let id = Uuid::new_v4();
    let (lines, price) = build_lines(tx, &customer, &draft.lines, user_id, None, true, id)?;
    let now = tx.now();
    let quote = Quote {
        id,
        quote_number: String::new(),
        customer_id: customer.id,
        status: QuoteStatus::Draft,
        subtotal_ex_vat: price.subtotal_ex_vat,
        vat_amount: price.vat_amount,
        total_inc_vat: price.total_inc_vat,
        vat_rate: price.vat_rate,
        notes: draft.notes,
        internal_note: draft.internal_note,
        valid_until: draft
            .valid_until
            .or_else(|| tx.today().checked_add_days(Days::new(14))),
        sales_staff_id: draft.sales_staff_id,
        prices_include_vat: shows_prices_including_vat(Some(&customer)),
        created_by_user_id: user_id,
        converted_invoice_id: None,
        created_at: now,
        updated_at: now,
    };
    Ok((quote, lines))
}

/// Allocates the number and stores a prepared draft in the caller's transaction.
pub fn stage_draft(tx: &mut Tx<'_>, mut quote: Quote, lines: Vec<QuoteLine>) -> Result<Uuid> {
    quote.quote_number = numbering::allocate(tx, DocumentType::Quote)?;
    let id = quote.id;
    db::insert(tx, quote)?;
    for line in lines {
        db::insert_line(tx, line)?;
    }
    Ok(id)
}

pub fn update(
    tx: &mut Tx<'_>,
    id: Uuid,
    change: QuoteChange,
    user_id: Uuid,
) -> Result<QuoteResponse> {
    stage_update(tx, id, change, user_id)?;
    get(tx, id, Some(user_id))
}

pub fn stage_update(tx: &mut Tx<'_>, id: Uuid, change: QuoteChange, user_id: Uuid) -> Result<()> {
    skus::lock(tx, &[])?;
    let before = find(tx, id)?;
    let mut quote = before.clone();
    quote.require_open("edited")?;
    if let Some(note) = change.internal_note {
        quote.internal_note = note;
    }
    if let Some(valid_until) = change.valid_until {
        quote.valid_until = valid_until;
    }
    if let Some(staff) = change
        .sales_staff_id
        .filter(|staff| *staff != quote.sales_staff_id)
    {
        if let Some(id) = staff {
            sales_staff::check_sale_colleague(tx, Some(id))?;
        }
        quote.sales_staff_id = staff;
    }
    if let Some(notes) = change.notes {
        quote.notes = notes;
    }
    let previous = db::lines(tx, &[id])?;
    let new_customer = customer(tx, change.customer_id.unwrap_or(before.customer_id))?;
    if new_customer.id != before.customer_id {
        assert_customer_active(new_customer.is_archived)?;
        let ids: Vec<_> = previous.iter().map(|line| line.sku_id).collect();
        let locked = skus::lock(tx, &ids)?;
        if let Some(sku) = ids
            .iter()
            .find_map(|id| locked.iter().find(|sku| sku.id == *id && sku.is_archived))
        {
            return Err(Error::validation(format!(
                "Restore SKU {} before assigning this quote to another customer",
                sku.our_ref
            )));
        }
        quote.customer_id = new_customer.id;
    }
    if let Some(lines) = change.lines {
        let (lines, price) = build_lines(
            tx,
            &new_customer,
            &lines,
            user_id,
            Some((&before, &previous)),
            true,
            id,
        )?;
        db::replace_lines(tx, id, lines)?;
        quote.subtotal_ex_vat = price.subtotal_ex_vat;
        quote.vat_amount = price.vat_amount;
        quote.total_inc_vat = price.total_inc_vat;
    }
    let now = tx.now();
    db::save(tx, &before, &quote, now)?;
    Ok(())
}

pub fn preview(
    tx: &mut Tx<'_>,
    customer_id: Uuid,
    lines: &[QuoteLineInput],
    id: Option<Uuid>,
    user_id: Uuid,
) -> Result<SalePricePreview> {
    let customer = customer(tx, customer_id)?;
    let previous = id
        .map(|id| -> Result<_> { Ok((find(tx, id)?, db::lines(tx, &[id])?)) })
        .transpose()?;
    let previous = previous
        .as_ref()
        .map(|(quote, lines)| (quote, lines.as_slice()));
    let (_, price) = build_lines(tx, &customer, lines, user_id, previous, false, Uuid::nil())?;
    Ok(price)
}

fn build_lines(
    tx: &mut Tx<'_>,
    customer: &Customer,
    inputs: &[QuoteLineInput],
    user_id: Uuid,
    previous: Option<(&Quote, &[QuoteLine])>,
    enforce: bool,
    quote_id: Uuid,
) -> Result<(Vec<QuoteLine>, SalePricePreview)> {
    let ids: Vec<_> = inputs.iter().map(|line| line.sku_id).collect();
    let skus: HashMap<_, _> = skus::lock(tx, &ids)?
        .into_iter()
        .map(|sku| (sku.id, sku))
        .collect();
    let authority = authority_of(tx, Some(user_id))?;
    let keep_saved = previous.is_some_and(|(quote, _)| quote.customer_id == customer.id)
        || authority.can_override;
    let mut unmatched: Vec<_> = previous.into_iter().flat_map(|(_, lines)| lines).collect();
    let mut requests = Vec::with_capacity(inputs.len());
    for line in inputs {
        let sku = skus.get(&line.sku_id).found("SKU not found")?;
        let prior = unmatched
            .iter()
            .position(|row| row.sku_id == sku.id)
            .map(|pos| unmatched.remove(pos));
        match prior {
            None => sku.assert_sellable()?,
            Some(prior) if sku.is_archived && line.qty > prior.qty => {
                return Err(Error::validation(format!(
                    "Restore SKU {} before increasing an existing order quantity",
                    sku.our_ref
                )));
            }
            Some(_) => (),
        }
        requests.push(SaleLineRequest {
            discount_percent: line.discount_percent,
            unit_ex_vat: line.unit_ex_vat,
            saved: prior.filter(|_| keep_saved).map(|prior| SavedLine {
                quantity: prior.qty,
                unit_ex_vat: prior.unit_ex_vat,
                discount_percent: prior.discount_percent,
                price_warning: prior.price_warning.clone(),
            }),
            saved_quantity: prior.map(|prior| prior.qty),
            ..SaleLineRequest::of(sku, line.qty)
        });
    }
    let pricing = SaleLinePricing::for_customer(
        tx,
        customer,
        authority,
        PricingOptions {
            vat_rate: previous.map(|(quote, _)| quote.vat_rate),
            ..PricingOptions::default()
        },
    )?;
    let price = if enforce {
        pricing.price(tx, &requests)?
    } else {
        pricing.preview(tx, &requests)?
    };
    let now = tx.now();
    let lines = inputs
        .iter()
        .zip(&price.lines)
        .map(|(line, price)| QuoteLine {
            id: Uuid::new_v4(),
            quote_id,
            sku_id: line.sku_id,
            qty: line.qty,
            unit_ex_vat: price.unit_ex_vat,
            discount_percent: price.discount_percent,
            description: skus[&line.sku_id].name.clone(),
            notes: line.notes.clone(),
            price_warning: price.price_warning.clone(),
            created_at: now,
            updated_at: now,
        })
        .collect();
    Ok((lines, price))
}

pub fn mark_sent(tx: &mut Tx<'_>, id: Uuid, user_id: Uuid) -> Result<QuoteResponse> {
    let resent = stage_mark_sent(tx, id)?;
    read_marked_sent(tx, id, user_id, resent)
}

pub fn stage_mark_sent(tx: &mut Tx<'_>, id: Uuid) -> Result<Option<Quote>> {
    let quote = find(tx, id)?;
    require_draft_or_sent(&quote, "marked sent")?;
    if quote.status == QuoteStatus::Sent {
        return Ok(Some(quote));
    }
    let now = tx.now();
    db::set_status(tx, id, QuoteStatus::Sent, now)?;
    Ok(None)
}

pub fn read_marked_sent(
    tx: &mut Tx<'_>,
    id: Uuid,
    user_id: Uuid,
    resent: Option<Quote>,
) -> Result<QuoteResponse> {
    let current = find(tx, id)?;
    // On a no-op resend the Python request retains its original quote header.
    response(tx, resent.unwrap_or(current), Some(user_id))
}

pub fn cancel(tx: &mut Tx<'_>, id: Uuid, user_id: Uuid) -> Result<QuoteResponse> {
    stage_cancel(tx, id)?;
    get(tx, id, Some(user_id))
}

pub fn stage_cancel(tx: &mut Tx<'_>, id: Uuid) -> Result<()> {
    let quote = find(tx, id)?;
    require_draft_or_sent(&quote, "cancelled")?;
    let now = tx.now();
    Ok(db::set_status(tx, id, QuoteStatus::Cancelled, now)?)
}

pub fn delete(tx: &mut Tx<'_>, id: Uuid) -> Result<()> {
    let quote = find(tx, id)?;
    if quote.status != QuoteStatus::Cancelled {
        quote.require_open("deleted")?;
    }
    Ok(db::delete(tx, id)?)
}

pub fn require_draft_or_sent(quote: &Quote, verb: &str) -> Result<()> {
    if !matches!(quote.status, QuoteStatus::Draft | QuoteStatus::Sent) {
        return Err(Error::conflict(format!("Quote cannot be {verb}")));
    }
    Ok(())
}

pub(super) fn find(tx: &mut Tx<'_>, id: Uuid) -> Result<Quote> {
    db::by_id(tx, id)?.found("Quote not found")
}

/// The open quote a till sale converts, locked until that sale commits.
pub fn lock_for_conversion(tx: &mut Tx<'_>, id: Uuid) -> Result<Quote> {
    let team = tx.team_id()?;
    let quote = db::by_id_for_team(tx, id, team, true)?.found("Quote not found")?;
    quote.require_open("sold")?;
    Ok(quote)
}

/// The open quote and saved lines the till may price together.
pub fn sellable_quote(tx: &mut Tx<'_>, id: Uuid) -> Result<Option<(Quote, Vec<QuoteLine>)>> {
    let team = tx.team_id()?;
    let Some(quote) =
        db::by_id_for_team(tx, id, team, false)?.filter(|quote| quote.status.is_open())
    else {
        return Ok(None);
    };
    Ok(Some((quote, db::lines(tx, &[id])?)))
}

/// Links the quoted draft to the invoice issued in the same till transaction.
pub fn mark_converted(tx: &mut Tx<'_>, quote: Uuid, invoice: Uuid) -> Result<()> {
    let now = tx.now();
    Ok(db::mark_converted(tx, quote, invoice, now)?)
}

pub(super) fn customer(tx: &mut Tx<'_>, id: Uuid) -> Result<Customer> {
    let team = tx.team_id()?;
    customers::by_id(tx, team, id)?.found("Customer not found")
}

fn line_skus(tx: &mut Tx<'_>, lines: &[QuoteLine]) -> Result<HashMap<Uuid, Sku>> {
    let team = tx.team_id()?;
    let ids: Vec<_> = lines.iter().map(|line| line.sku_id).collect();
    Ok(sku_rows::list_by_ids(tx, team, &ids)?
        .into_iter()
        .map(|sku| (sku.id, sku))
        .collect())
}

pub fn list(
    tx: &mut Tx<'_>,
    params: &PageParams,
    status: Option<QuoteStatus>,
) -> Result<Page<QuoteListItem>> {
    let (quotes, total) = db::page(tx, params, status)?;
    Ok(Page {
        items: items(tx, quotes)?,
        total,
    })
}

pub fn list_by_ids(tx: &mut Tx<'_>, ids: &[Uuid]) -> Result<Vec<QuoteListItem>> {
    let quotes = db::by_ids(tx, ids)?;
    items(tx, quotes)
}

fn items(tx: &mut Tx<'_>, quotes: Vec<Quote>) -> Result<Vec<QuoteListItem>> {
    let quote_ids: Vec<_> = quotes.iter().map(|quote| quote.id).collect();
    let team = tx.team_id()?;
    let customer_ids: Vec<_> = quotes.iter().map(|quote| quote.customer_id).collect();
    let names = db::customer_names(tx, team, &customer_ids)?;
    let staff: HashMap<_, _> = db::staff_names(
        tx,
        &quotes
            .iter()
            .filter_map(|quote| quote.sales_staff_id)
            .collect::<Vec<_>>(),
    )?
    .into_iter()
    .collect();
    let invoices: HashMap<_, _> = db::invoice_numbers(
        tx,
        &quotes
            .iter()
            .filter_map(|quote| quote.converted_invoice_id)
            .collect::<Vec<_>>(),
    )?
    .into_iter()
    .collect();
    let orders = linked_orders(tx, &quotes)?;
    let lines = db::lines(tx, &quote_ids)?;
    let skus = line_skus(tx, &lines)?;
    let mut by_quote: HashMap<Uuid, Vec<QuoteLine>> = HashMap::new();
    for line in lines {
        by_quote.entry(line.quote_id).or_default().push(line);
    }
    let today = tx.today();
    quotes
        .into_iter()
        .map(|quote| {
            let lines = by_quote.remove(&quote.id).unwrap_or_default();
            let order = orders.get(&quote.id);
            let state = quote.state(today).to_owned();
            Ok(QuoteListItem {
                id: quote.id,
                quote_number: quote.quote_number,
                customer_id: quote.customer_id,
                customer_name: names
                    .get(&quote.customer_id)
                    .cloned()
                    .found("Customer not found")?,
                status: quote.status,
                subtotal_ex_vat: quote.subtotal_ex_vat,
                vat_amount: quote.vat_amount,
                total_inc_vat: quote.total_inc_vat,
                notes: quote.notes,
                sales_staff_id: quote.sales_staff_id,
                sales_staff_name: quote.sales_staff_id.and_then(|id| staff.get(&id).cloned()),
                valid_until: quote.valid_until,
                issue_date: quote.created_at.shop_date(),
                converted_invoice_id: quote.converted_invoice_id,
                converted_invoice_number: quote
                    .converted_invoice_id
                    .and_then(|id| invoices.get(&id).cloned()),
                sales_order_id: order.map(|(id, _)| *id),
                so_number: order.map(|(_, number)| number.clone()),
                is_converted: quote.status.is_converted(),
                state,
                item_count: lines.iter().map(|line| i64::from(line.qty)).sum(),
                items_label: items_label(lines.iter().filter_map(|line| {
                    skus.get(&line.sku_id)
                        .map(|sku| (sku.our_ref.as_str(), line.description.as_str()))
                })),
                created_at: quote.created_at,
                updated_at: quote.updated_at,
            })
        })
        .collect()
}

fn linked_orders(tx: &mut Tx<'_>, quotes: &[Quote]) -> Result<HashMap<Uuid, (Uuid, String)>> {
    let ids: Vec<_> = quotes
        .iter()
        .filter(|quote| quote.status == QuoteStatus::Accepted)
        .map(|quote| quote.id)
        .collect();
    Ok(db::linked_orders(tx, &ids)?
        .into_iter()
        .map(|(quote, id, number)| (quote, (id, number)))
        .collect())
}

pub fn get(tx: &mut Tx<'_>, id: Uuid, user_id: Option<Uuid>) -> Result<QuoteResponse> {
    let quote = find(tx, id)?;
    response(tx, quote, user_id)
}

fn response(tx: &mut Tx<'_>, quote: Quote, user_id: Option<Uuid>) -> Result<QuoteResponse> {
    let id = quote.id;
    let customer = customer(tx, quote.customer_id)?;
    let lines = db::lines(tx, &[id])?;
    let skus = line_skus(tx, &lines)?;
    let order = linked_orders(tx, std::slice::from_ref(&quote))?.remove(&id);
    let invoices = db::invoice_numbers(
        tx,
        &quote.converted_invoice_id.into_iter().collect::<Vec<_>>(),
    )?;
    let stored: Vec<_> = lines
        .iter()
        .map(|line| StoredUnit {
            sku_id: Some(line.sku_id),
            unit_ex_vat: line.unit_ex_vat,
            discount_percent: Some(line.discount_percent),
        })
        .collect();
    let warnings = suspect_price::line_warnings(
        tx,
        &stored,
        user_id,
        quote.prices_include_vat.then_some(quote.vat_rate),
    )?;
    let lines = lines
        .into_iter()
        .zip(warnings)
        .map(|(line, warning)| {
            let sku = skus.get(&line.sku_id).found("SKU not found")?;
            Ok(QuoteLineResponse {
                id: line.id,
                sku_id: line.sku_id,
                our_ref: sku.our_ref.clone(),
                name: sku.name.clone(),
                qty: line.qty,
                unit_ex_vat: line.unit_ex_vat,
                discount_percent: line.discount_percent,
                description: line.description,
                notes: line.notes,
                price_warning: line.price_warning,
                suspect_price_warning: warning,
            })
        })
        .collect::<Result<_>>()?;
    Ok(QuoteResponse {
        id,
        quote_number: quote.quote_number,
        customer_id: customer.id,
        customer_name: customer.name,
        status: quote.status,
        subtotal_ex_vat: quote.subtotal_ex_vat,
        vat_amount: quote.vat_amount,
        total_inc_vat: quote.total_inc_vat,
        vat_rate: quote.vat_rate,
        notes: quote.notes,
        internal_note: quote.internal_note,
        sales_staff_id: quote.sales_staff_id,
        valid_until: quote.valid_until,
        issue_date: quote.created_at.shop_date(),
        converted_invoice_id: quote.converted_invoice_id,
        converted_invoice_number: invoices.into_iter().next().map(|(_, number)| number),
        sales_order_id: order.as_ref().map(|(id, _)| *id),
        so_number: order.map(|(_, number)| number),
        prices_include_vat: quote.prices_include_vat,
        lines,
        created_at: quote.created_at,
        updated_at: quote.updated_at,
    })
}

pub fn document_data(tx: &mut Tx<'_>, id: Uuid) -> Result<DocumentData> {
    let quote = find(tx, id)?;
    let customer = customer(tx, quote.customer_id)?;
    let lines = db::lines(tx, &[id])?;
    let skus = line_skus(tx, &lines)?;
    let lines = lines
        .into_iter()
        .map(|line| {
            let amounts = line_amounts(
                line.unit_ex_vat,
                line.qty,
                Some(line.discount_percent),
                quote.vat_rate,
            );
            let sku = skus.get(&line.sku_id);
            let mut description = line.description;
            if let Some(warning) = line.price_warning.as_deref().and_then(|warning| {
                customer_price_warning(warning, sku.map(|sku| sku.our_ref.as_str()))
            }) {
                description.push_str(&format!(" — {warning}"));
            }
            DocumentLine {
                description,
                qty: line.qty.to_string(),
                unit: format_pdf_unit(line.unit_ex_vat, quote.prices_include_vat, quote.vat_rate),
                ex_vat: two_decimals(amounts.ex_vat),
                vat: two_decimals(amounts.vat),
                inc_vat: two_decimals(amounts.inc_vat),
                discount: format_pdf_discount(Some(line.discount_percent)),
                sku_ref: sku.map(|sku| sku.our_ref.clone()),
            }
        })
        .collect();
    let data = DocumentData::new(
        DocumentKind::Quote,
        quote.quote_number,
        quote.created_at.shop_date().to_string(),
        DocumentParty {
            label: "Prepared for".into(),
            name: customer.name,
            address: customer.billing_address,
            vat_number: customer.vat_number,
        },
        two_decimals(quote.total_inc_vat),
    );
    Ok(DocumentData {
        details: quote
            .valid_until
            .into_iter()
            .map(|date| ("Valid until".into(), date.to_string()))
            .collect(),
        served_by: sales_staff::served_by(tx, quote.sales_staff_id)?,
        lines,
        subtotal_ex_vat: Some(two_decimals(quote.subtotal_ex_vat)),
        vat_amount: Some(two_decimals(quote.vat_amount)),
        vat_rate: Some(quote.vat_rate),
        unit_basis_note: Some(pdf_unit_basis_note(quote.prices_include_vat).into()),
        unit_header: pdf_unit_header(quote.prices_include_vat).into(),
        note: quote.notes,
        payment_reference: true,
        ..data
    })
}

pub fn pdf(tx: &mut Tx<'_>, id: Uuid) -> Result<Vec<u8>> {
    let data = document_data(tx, id)?;
    settings::print_document(tx, &data, None)
}
