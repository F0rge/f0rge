//! Layby payments, saved kit holds and completion into a paid tax invoice.

use std::collections::HashMap;

use rust_decimal::Decimal;
use uuid::Uuid;

use super::{
    category_accounts, ledger, numbering, quotes, sale_kit_stock,
    sale_line_pricing::{PricingOptions, SaleLinePricing, authority_of},
    sales_orders::{held_components, post_cogs, record_line_cost},
    settings, skus, stock_movements, stocktakes, tax_invoice_issue,
};
use crate::{
    domain::{
        accounts::{CODE_BANK, CODE_DEPOSITS},
        cost_audit::UnitCostAuditSource,
        customers::{Customer, assert_customer_active},
        error::{Error, Found, Result},
        items_label::items_label,
        journals::{JournalDocumentType, Posting, PostingLine},
        laybys::{
            Layby, LaybyDraft, LaybyLine, LaybyLineResponse, LaybyListItem, LaybyPayment,
            LaybyPaymentResponse, LaybyResponse, LaybyStatus, LaybyTender,
        },
        locations::LocationType,
        numbering::DocumentType,
        page::{Page, PageParams},
        pricing::shows_prices_including_vat,
        sale_kit_stock::DocumentPickSource,
        sale_line_pricing::{SaleLineRequest, SalePricePreview, line_amounts},
        skus::Sku,
        stock_movements::{Place, Reason, StockCost},
        tax_invoices::{Deposits, NewInvoice, NewInvoiceLine},
        text_enum::TextEnum,
    },
    infrastructure::{
        db::{
            Tx, customers, laybys as db, location_stock, locations, sale_kit_stock as kit_rows,
            sales_orders as order_rows, skus as sku_rows,
        },
        pdf::laybys as pdf,
    },
};

pub fn preview(
    tx: &mut Tx<'_>,
    customer_id: Uuid,
    lines: &[(Uuid, i32)],
    user: Uuid,
) -> Result<SalePricePreview> {
    let customer = quotes::customer(tx, customer_id)?;
    assert_customer_active(customer.is_archived)?;
    price(tx, &customer, lines, user, false)
}

fn price(
    tx: &mut Tx<'_>,
    customer: &Customer,
    lines: &[(Uuid, i32)],
    user: Uuid,
    enforce: bool,
) -> Result<SalePricePreview> {
    let ids: Vec<_> = lines.iter().map(|(id, _)| *id).collect();
    let team = tx.team_id()?;
    let skus = if enforce {
        skus::lock(tx, &ids)?
    } else {
        sku_rows::list_by_ids(tx, team, &ids)?
    };
    let skus: HashMap<_, _> = skus.into_iter().map(|sku| (sku.id, sku)).collect();
    let requests = lines
        .iter()
        .map(|(sku, qty)| {
            let sku = skus.get(sku).found("SKU not found")?;
            sku.assert_sellable()?;
            Ok(SaleLineRequest::of(sku, *qty))
        })
        .collect::<Result<Vec<_>>>()?;
    let authority = authority_of(tx, Some(user))?;
    let pricing =
        SaleLinePricing::for_customer(tx, customer, authority, PricingOptions::default())?;
    if enforce {
        pricing.price(tx, &requests)
    } else {
        pricing.preview(tx, &requests)
    }
}

pub fn create(tx: &mut Tx<'_>, draft: LaybyDraft, user: Uuid) -> Result<LaybyResponse> {
    let id = stage_create(tx, draft, user)?;
    get(tx, id)
}

pub fn stage_create(tx: &mut Tx<'_>, draft: LaybyDraft, user: Uuid) -> Result<Uuid> {
    let customer = quotes::customer(tx, draft.customer_id)?;
    assert_customer_active(customer.is_archived)?;
    let team = tx.team_id()?;
    let location = locations::by_id(tx, team, draft.location_id)?.found("Location not found")?;
    if location.is_archived {
        return Err(Error::conflict("Cannot create layby at archived location"));
    }
    if draft.hold_stock {
        if location.kind != LocationType::Showroom {
            return Err(Error::conflict(
                "Layby stock hold is only allowed at showroom locations",
            ));
        }
        stocktakes::assert_location_unlocked(tx, location.id)?;
    }
    let priced = price(tx, &customer, &draft.lines, user, true)?;
    if draft.deposit_amount > priced.total_inc_vat {
        return Err(Error::validation("Deposit cannot exceed layby total"));
    }
    let number = numbering::allocate(tx, DocumentType::Layby)?;
    let now = tx.now();
    let id = Uuid::new_v4();
    let layby = Layby {
        id,
        layby_number: number,
        customer_id: customer.id,
        location_id: location.id,
        invoice_id: None,
        due_date: draft.due_date,
        hold_stock: draft.hold_stock,
        status: LaybyStatus::Open,
        subtotal_ex_vat: priced.subtotal_ex_vat,
        vat_amount: priced.vat_amount,
        total_inc_vat: priced.total_inc_vat,
        amount_paid: Decimal::ZERO,
        notes: draft.notes,
        created_by_user_id: user,
        created_at: now,
        updated_at: now,
        vat_rate: priced.vat_rate,
    };
    db::insert(tx, layby.clone())?;
    post_deposit(tx, &layby, draft.deposit_amount, draft.tender)?;
    let note = format!("Layby {} hold", layby.layby_number);
    let reason = Reason::new(user, UnitCostAuditSource::Layby, &note);
    for ((sku_id, qty), price) in draft.lines.into_iter().zip(priced.lines) {
        let mut line = LaybyLine {
            id: Uuid::new_v4(),
            layby_id: id,
            sku_id,
            qty,
            unit_ex_vat: price.unit_ex_vat,
            created_at: now,
            updated_at: now,
            hold_unit_cost_zar: None,
            kit_hold: None,
        };
        if draft.hold_stock {
            let requirements = sale_kit_stock::requirements(tx, sku_id, qty)?;
            if requirements.is_empty() {
                let held = stock_movements::take_out(
                    tx,
                    Place::new(sku_id, location.id),
                    Decimal::from(qty),
                    &reason,
                )?;
                line.hold_unit_cost_zar = held.unit_cost_zar;
            } else {
                let taken = sale_kit_stock::take(tx, &requirements, location.id, &reason)?;
                line.kit_hold = Some(serde_json::to_value(taken).map_err(Error::internal)?);
            }
        }
        db::insert_line(tx, line)?;
    }
    let mut paid = layby.clone();
    paid.record_payment(draft.deposit_amount);
    db::save(tx, &layby, &paid, now)?;
    Ok(id)
}

pub fn add_payment(
    tx: &mut Tx<'_>,
    id: Uuid,
    amount: Decimal,
    tender: LaybyTender,
) -> Result<LaybyResponse> {
    let paid = stage_add_payment(tx, id, amount, tender)?;
    after_payment(tx, paid)
}

/// What the reply to a payment shows: the layby as this request saved it, with the payments
/// it read under the layby lock. The new payment appears on the next read, as in Python.
pub struct LaybyAfterPayment {
    layby: Layby,
    earlier_payments: Vec<LaybyPaymentResponse>,
}

/// The reply to a payment. Call it after the checkpoint.
pub fn after_payment(tx: &mut Tx<'_>, paid: LaybyAfterPayment) -> Result<LaybyResponse> {
    find(tx, paid.layby.id, false)?;
    Ok(LaybyResponse {
        payments: paid.earlier_payments,
        ..response(tx, paid.layby)?
    })
}

pub fn stage_add_payment(
    tx: &mut Tx<'_>,
    id: Uuid,
    amount: Decimal,
    tender: LaybyTender,
) -> Result<LaybyAfterPayment> {
    let before = find(tx, id, true)?;
    if !before.is_active() {
        return Err(Error::conflict("Layby is not active"));
    }
    let total = before.amount_paid + amount;
    if total > before.total_inc_vat {
        return Err(Error::validation("Payment would exceed layby total"));
    }
    let earlier_payments = payment_responses(tx, id)?;
    post_deposit(tx, &before, amount, tender)?;
    let mut layby = before.clone();
    layby.record_payment(total);
    layby.updated_at = tx.now();
    db::save(tx, &before, &layby, layby.updated_at)?;
    Ok(LaybyAfterPayment {
        layby,
        earlier_payments,
    })
}

fn post_deposit(
    tx: &mut Tx<'_>,
    layby: &Layby,
    amount: Decimal,
    tender: LaybyTender,
) -> Result<()> {
    let tender = tender.as_str();
    let id = Uuid::new_v4();
    let now = tx.now();
    let date = tx.today();
    db::insert_payment(
        tx,
        LaybyPayment {
            id,
            layby_id: layby.id,
            amount,
            tender: tender.into(),
            paid_on: date,
            created_at: now,
            updated_at: now,
        },
    )?;
    let memo = format!("Layby deposit {} ({tender})", layby.layby_number);
    let posting = [
        PostingLine::debit(CODE_BANK, amount),
        PostingLine::credit(CODE_DEPOSITS, amount),
    ];
    ledger::post(
        tx,
        &Posting::new(JournalDocumentType::Payment, id, &memo, &posting).on(date),
    )?;
    Ok(())
}

pub fn complete(tx: &mut Tx<'_>, id: Uuid, user: Uuid) -> Result<LaybyResponse> {
    stage_complete(tx, id, user)?;
    get(tx, id)
}

pub fn stage_complete(tx: &mut Tx<'_>, id: Uuid, user: Uuid) -> Result<()> {
    let layby = find(tx, id, true)?;
    if layby.status != LaybyStatus::Ready {
        return Err(Error::conflict("Layby is not ready to complete"));
    }
    let lines = db::lines(tx, &[id])?;
    let mut kit_lines = HashMap::new();
    if !layby.hold_stock {
        for line in &lines {
            kit_lines
                .entry(line.sku_id)
                .or_insert((line.sku_id, 0_i64))
                .1 += i64::from(line.qty);
        }
    }
    let picked =
        sale_kit_stock::document_picks_for_totals(tx, DocumentPickSource::Layby, id, &kit_lines)?;
    if kit_lines.keys().any(|id| !picked.contains_key(id)) {
        stocktakes::assert_location_unlocked(tx, layby.location_id)?;
    }
    let skus = line_skus(tx, &lines)?;
    let billed = lines
        .iter()
        .map(|line| -> Result<_> {
            let sku = skus.get(&line.sku_id).found("SKU not found")?;
            let amount = line_amounts(line.unit_ex_vat, line.qty, None, layby.vat_rate);
            Ok(NewInvoiceLine {
                description: sku.name.clone(),
                qty: line.qty,
                unit_ex_vat: line.unit_ex_vat,
                discount_percent: None,
                ex_vat: amount.ex_vat,
                inc_vat: amount.inc_vat,
                vat_amount: amount.vat,
                sku_id: Some(line.sku_id),
                price_warning: None,
                till_no_stock_required: false,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let total = billed.iter().map(|line| line.inc_vat).sum();
    let customer = quotes::customer(tx, layby.customer_id)?;
    let date = tx.today();
    let memo = format!("Apply layby deposits {}", layby.layby_number);
    let (invoice, invoice_lines) = tax_invoice_issue::issue(
        tx,
        &NewInvoice {
            prices_include_vat: shows_prices_including_vat(Some(&customer)),
            deposits: Some(Deposits {
                source_id: id,
                memo: &memo,
                amount: total,
            }),
            ..NewInvoice::new(
                &customer,
                date,
                billed,
                layby.vat_rate,
                "Layby tax invoice",
                Some(user),
            )
        },
    )?;
    let category = category_accounts::posting(tx)?;
    let note = format!("Layby {} complete", layby.layby_number);
    let reason = Reason::new(user, UnitCostAuditSource::Layby, &note);
    let mut cogs = Vec::new();
    for (line, billed) in lines.into_iter().zip(invoice_lines) {
        let code = category.cogs_code(
            skus.get(&line.sku_id)
                .and_then(|sku| sku.category.as_deref()),
        );
        let mut components = held_components(line.kit_hold.as_ref())?;
        let plan = picked.get(&line.sku_id);
        if !layby.hold_stock {
            let needed = match plan {
                Some(plan) => plan.requirements_for(line.qty)?,
                None => sale_kit_stock::requirements(tx, line.sku_id, line.qty)?,
            };
            if !needed.is_empty() {
                let location = plan.map_or(layby.location_id, |plan| plan.location_id);
                components = Some(sale_kit_stock::take(tx, &needed, location, &reason)?);
            }
        }
        let pick = plan.map(|plan| plan.pick_id);
        if let Some(pick) = pick {
            let now = tx.now();
            kit_rows::link_invoice(tx, pick, invoice.id, now)?;
        }
        let cost = if let Some(components) = components {
            sale_kit_stock::invoice_fulfillment(tx, billed.id, components, code, pick)?
        } else {
            let sold = if layby.hold_stock {
                held_cost(tx, &layby, &line)?
            } else {
                stock_movements::take_out(
                    tx,
                    Place::new(line.sku_id, layby.location_id),
                    Decimal::from(line.qty),
                    &reason,
                )?
            };
            record_line_cost(tx, billed.id, sold)?
        };
        cogs.push(PostingLine::debit(code, cost));
    }
    post_cogs(
        tx,
        invoice.id,
        &format!("COGS for layby {}", layby.layby_number),
        cogs,
        date,
    )?;
    let next = Layby {
        status: LaybyStatus::Completed,
        invoice_id: Some(invoice.id),
        ..layby.clone()
    };
    let now = tx.now();
    db::save(tx, &layby, &next, now)?;
    Ok(())
}

pub fn cancel(tx: &mut Tx<'_>, id: Uuid, user: Uuid) -> Result<LaybyResponse> {
    stage_cancel(tx, id, user)?;
    get(tx, id)
}

pub fn stage_cancel(tx: &mut Tx<'_>, id: Uuid, user: Uuid) -> Result<()> {
    let before = find(tx, id, true)?;
    if !before.is_active() {
        return Err(Error::conflict("Layby cannot be cancelled"));
    }
    if before.hold_stock {
        stocktakes::assert_location_unlocked(tx, before.location_id)?;
        let note = format!("Layby {} cancel restock", before.layby_number);
        let reason = Reason::new(user, UnitCostAuditSource::Layby, &note);
        for line in db::lines(tx, &[id])? {
            if let Some(components) = held_components(line.kit_hold.as_ref())? {
                sale_kit_stock::release(tx, &components, &reason)?;
            } else {
                let cost = held_cost(tx, &before, &line)?
                    .unit_cost_zar
                    .ok_or_else(|| Error::validation("unit cost required"))?;
                stock_movements::put_in(
                    tx,
                    Place::new(line.sku_id, before.location_id),
                    Decimal::from(line.qty),
                    Some(cost),
                    &reason,
                )?;
            }
        }
    }
    if before.amount_paid > Decimal::ZERO {
        let payment_id = db::payments(tx, &[id])?
            .last()
            .map_or(id, |payment| payment.id);
        let memo = format!("Refund layby deposits {}", before.layby_number);
        let posting = [
            PostingLine::debit(CODE_DEPOSITS, before.amount_paid),
            PostingLine::credit(CODE_BANK, before.amount_paid),
        ];
        ledger::post(
            tx,
            &Posting::new(JournalDocumentType::Payment, payment_id, &memo, &posting),
        )?;
    }
    let next = Layby {
        status: LaybyStatus::Cancelled,
        ..before.clone()
    };
    let now = tx.now();
    db::save(tx, &before, &next, now)?;
    Ok(())
}

fn held_cost(tx: &mut Tx<'_>, layby: &Layby, line: &LaybyLine) -> Result<StockCost> {
    let mut cost = line.hold_unit_cost_zar;
    if cost.is_none() {
        cost = location_stock::by_sku_and_location(tx, line.sku_id, layby.location_id)?
            .and_then(|stock| stock.unit_cost_zar);
    }
    Ok(StockCost {
        qty: Decimal::from(line.qty),
        unit_cost_zar: cost,
    })
}

fn find(tx: &mut Tx<'_>, id: Uuid, lock: bool) -> Result<Layby> {
    db::by_id(tx, id, lock)?.found("Layby not found")
}

fn line_skus(tx: &mut Tx<'_>, lines: &[LaybyLine]) -> Result<HashMap<Uuid, Sku>> {
    let ids: Vec<_> = lines.iter().map(|line| line.sku_id).collect();
    let team = tx.team_id()?;
    Ok(sku_rows::list_by_ids(tx, team, &ids)?
        .into_iter()
        .map(|sku| (sku.id, sku))
        .collect())
}

pub fn list(
    tx: &mut Tx<'_>,
    params: &PageParams,
    status: Option<LaybyStatus>,
) -> Result<Page<LaybyListItem>> {
    let (rows, total) = db::page(tx, params, status)?;
    Ok(Page {
        items: list_items(tx, rows)?,
        total,
    })
}

pub fn list_by_ids(tx: &mut Tx<'_>, ids: &[Uuid]) -> Result<Vec<LaybyListItem>> {
    let rows = db::by_ids(tx, ids)?;
    list_items(tx, rows)
}

fn list_items(tx: &mut Tx<'_>, rows: Vec<Layby>) -> Result<Vec<LaybyListItem>> {
    let ids: Vec<_> = rows.iter().map(|row| row.id).collect();
    let lines = db::lines(tx, &ids)?;
    let skus = line_skus(tx, &lines)?;
    let team = tx.team_id()?;
    let customer_ids: Vec<_> = rows.iter().map(|row| row.customer_id).collect();
    let location_ids: Vec<_> = rows.iter().map(|row| row.location_id).collect();
    let customers: HashMap<_, _> = customers::list_by_ids(tx, team, &customer_ids)?
        .into_iter()
        .map(|customer| (customer.id, customer))
        .collect();
    let locations = order_rows::location_names(tx, team, &location_ids)?;
    let mut by_layby: HashMap<_, Vec<_>> = HashMap::new();
    for line in lines {
        by_layby.entry(line.layby_id).or_default().push(line);
    }
    rows.into_iter()
        .map(|layby| {
            let customer = customers
                .get(&layby.customer_id)
                .found("Customer not found")?;
            let location = locations
                .get(&layby.location_id)
                .found("Location not found")?;
            let lines = by_layby.remove(&layby.id).unwrap_or_default();
            Ok(LaybyListItem {
                id: layby.id,
                layby_number: layby.layby_number,
                customer_id: customer.id,
                customer_name: customer.name.clone(),
                customer_email: customer.email.clone(),
                location_id: layby.location_id,
                location_name: location.clone(),
                invoice_id: layby.invoice_id,
                due_date: layby.due_date,
                hold_stock: layby.hold_stock,
                status: layby.status,
                subtotal_ex_vat: layby.subtotal_ex_vat,
                vat_amount: layby.vat_amount,
                total_inc_vat: layby.total_inc_vat,
                amount_paid: layby.amount_paid,
                balance: layby.total_inc_vat - layby.amount_paid,
                notes: layby.notes,
                items_label: items_label(lines.iter().filter_map(|line| {
                    skus.get(&line.sku_id)
                        .map(|sku| (sku.our_ref.as_str(), sku.name.as_str()))
                })),
                created_at: layby.created_at,
                updated_at: layby.updated_at,
            })
        })
        .collect()
}

pub fn get(tx: &mut Tx<'_>, id: Uuid) -> Result<LaybyResponse> {
    let layby = find(tx, id, false)?;
    response(tx, layby)
}

fn response(tx: &mut Tx<'_>, layby: Layby) -> Result<LaybyResponse> {
    let id = layby.id;
    let customer = quotes::customer(tx, layby.customer_id)?;
    let team = tx.team_id()?;
    let location = locations::by_id(tx, team, layby.location_id)?.found("Location not found")?;
    let lines = db::lines(tx, &[id])?;
    let skus = line_skus(tx, &lines)?;
    let lines = lines
        .into_iter()
        .map(|line| {
            let sku = skus.get(&line.sku_id).found("SKU not found")?;
            Ok(LaybyLineResponse {
                id: line.id,
                sku_id: sku.id,
                our_ref: sku.our_ref.clone(),
                name: sku.name.clone(),
                qty: line.qty,
                unit_ex_vat: line.unit_ex_vat,
            })
        })
        .collect::<Result<_>>()?;
    let payments = payment_responses(tx, id)?;
    Ok(LaybyResponse {
        id,
        layby_number: layby.layby_number,
        customer_id: customer.id,
        customer_name: customer.name,
        customer_email: customer.email,
        location_id: location.id,
        location_name: location.name,
        invoice_id: layby.invoice_id,
        due_date: layby.due_date,
        hold_stock: layby.hold_stock,
        status: layby.status,
        subtotal_ex_vat: layby.subtotal_ex_vat,
        vat_amount: layby.vat_amount,
        total_inc_vat: layby.total_inc_vat,
        vat_rate: layby.vat_rate,
        amount_paid: layby.amount_paid,
        balance: layby.total_inc_vat - layby.amount_paid,
        notes: layby.notes,
        lines,
        payments,
        created_at: layby.created_at,
        updated_at: layby.updated_at,
    })
}

fn payment_responses(tx: &mut Tx<'_>, id: Uuid) -> Result<Vec<LaybyPaymentResponse>> {
    Ok(db::payments(tx, &[id])?
        .into_iter()
        .map(|payment| LaybyPaymentResponse {
            id: payment.id,
            amount: payment.amount,
            tender: payment.tender,
            paid_on: payment.paid_on,
        })
        .collect())
}

pub fn build_pdf(tx: &mut Tx<'_>, id: Uuid) -> Result<(Vec<u8>, String)> {
    let layby = get(tx, id)?;
    let seller = settings::seller_details(tx)?;
    let bytes = pdf::build(&layby, &seller);
    if bytes.is_empty() {
        return Err(Error::internal("could not encode layby PDF"));
    }
    Ok((bytes, format!("{}.pdf", layby.layby_number)))
}
