//! Checkout, including the invoice, payment, stock, reservations and post-commit delivery.

use std::collections::{HashMap, HashSet};

use rust_decimal::Decimal;
use serde_json::json;
use uuid::Uuid;

use super::{
    books_events, category_accounts,
    customer_credit::{self, CreditOverride},
    ledger, numbering, picks, quotes, sale_kit_stock,
    sale_line_pricing::{PricingOptions, SaleLinePricing, authority_of},
    sales_orders, sales_staff, skus, stock_movements, stocktakes, tax_invoice_issue, tax_invoices,
    team_settings, till_basket, till_invoice_pick,
};
use crate::{
    domain::{
        accounts::{CODE_AR, CODE_BANK},
        books_events::{BooksDocumentType, BooksEventAction},
        cost_audit::UnitCostAuditSource,
        customers::Customer,
        error::{Error, Found, Result},
        journals::{JournalDocumentType, Posting, PostingLine},
        locations::{Location, LocationType},
        numbering::DocumentType,
        party_archive::assert_customer_active,
        payments::{Payment, PaymentDirection, PaymentTender},
        picks::{COMMITMENT_STATUSES, PickRecord, PickSourceType},
        quantity::{Quantity, whole_available_quantity},
        sale_kit_stock::StockWithdrawal,
        sale_line_pricing::{SaleLineRequest, SalePricePreview},
        skus::Sku,
        stock_movements::{Place, Reason},
        tax_invoices::{
            InvoiceLine, InvoiceSource, KitComponentWithdrawal, NewInvoice, NewInvoiceLine,
            TaxInvoice,
        },
        team_settings::DEFAULT_VAT_RATE,
        text_enum::TextEnum,
        till::{KitBlock, TillPrice, TillSale, TillSaleLocationStock, TillSaleResponse},
        till_basket::Cart,
        time::{UtcTimestamp, shop_date},
    },
    infrastructure::db::{
        Tx, customers, directory, location_stock, locations, payments, picks as pick_rows,
        sale_kit_stock as kit_rows, skus as sku_rows, tax_invoices as invoices, till as db,
    },
};

pub fn preview(tx: &mut Tx<'_>, request: &TillPrice) -> Result<SalePricePreview> {
    let customer = active_customer(tx, request.customer_id)?;
    let team = tx.team_id()?;
    let ids: Vec<_> = request.lines.iter().map(|line| line.sku_id).collect();
    let skus = sku_rows::list_by_ids(tx, team, &ids)?;
    let actor = tx.user_id()?;
    Ok(price(tx, request, &customer, skus, false, None, Some(actor))?.1)
}

fn active_customer(tx: &mut Tx<'_>, id: Option<Uuid>) -> Result<Customer> {
    let team = tx.team_id()?;
    let customer = match id {
        Some(id) => customers::by_id(tx, team, id)?.found("Customer not found")?,
        None => db::walk_in_customer(tx, team)?.found("Walk-in customer not seeded")?,
    };
    assert_customer_active(customer.is_archived)?;
    Ok(customer)
}

fn price(
    tx: &mut Tx<'_>,
    request: &TillPrice,
    customer: &Customer,
    skus: Vec<Sku>,
    enforce: bool,
    rate: Option<Decimal>,
    actor: Option<Uuid>,
) -> Result<(Vec<Sku>, SalePricePreview)> {
    let by_id: HashMap<_, _> = skus.into_iter().map(|sku| (sku.id, sku)).collect();
    let mut skus = Vec::with_capacity(request.lines.len());
    for line in &request.lines {
        let sku = by_id.get(&line.sku_id).found("SKU not found")?;
        if !sku.is_sellable {
            sku.assert_sellable()?;
        }
        skus.push(sku.clone());
    }
    let authority = authority_of(tx, actor)?;
    let pricing = SaleLinePricing::for_customer(
        tx,
        customer,
        authority,
        PricingOptions {
            enforce_required_list: true,
            vat_rate: rate,
        },
    )?;
    let mut kept = kept_quantities(tx, request, customer.id)?;
    let requests: Vec<_> = skus
        .iter()
        .zip(&request.lines)
        .map(|(sku, line)| {
            let saved_quantity = kept.get_mut(&sku.id).and_then(|quantities| {
                let at = quantities.iter().position(|qty| *qty == line.qty)?;
                Some(quantities.remove(at))
            });
            SaleLineRequest {
                discount_percent: line.discount_percent,
                saved_quantity,
                ..SaleLineRequest::of(sku, line.qty)
            }
        })
        .collect();
    let preview = if enforce {
        pricing.price(tx, &requests)?
    } else {
        pricing.preview(tx, &requests)?
    };
    Ok((skus, preview))
}

fn kept_quantities(
    tx: &mut Tx<'_>,
    request: &TillPrice,
    customer: Uuid,
) -> Result<HashMap<Uuid, Vec<i32>>> {
    let mut kept = HashMap::<_, Vec<_>>::new();
    if let Some(id) = request.basket_id {
        for (sku, qty) in till_basket::owned(tx, id, false)?
            .contents
            .kept_quantities()
        {
            kept.entry(sku).or_default().push(qty);
        }
    }
    if let Some(id) = request.quote_id
        && let Some((quote, lines)) = quotes::sellable_quote(tx, id)?
        && quote.customer_id == customer
    {
        for line in lines {
            kept.entry(line.sku_id).or_default().push(line.qty);
        }
    }
    Ok(kept)
}

struct PostedSale {
    invoice_id: Uuid,
    payment: Option<Payment>,
    pick_id: Option<Uuid>,
    linked_picks: Vec<Uuid>,
    quote_number: Option<String>,
    location: Location,
    first_sku: Uuid,
}

pub fn create(tx: &mut Tx<'_>, request: TillSale) -> Result<TillSaleResponse> {
    let actor = tx.user_id()?;
    create_as(tx, request, Some(actor))
}

/// The playground's stock movements use its verified home operator, while the
/// resulting books events record that startup filed the sale.
pub(super) fn create_playground_sale(
    tx: &mut Tx<'_>,
    request: TillSale,
) -> Result<TillSaleResponse> {
    if !tx.config().seed_playground || tx.staff()?.team_slug != crate::domain::users::HOME_TEAM_SLUG
    {
        return Err(Error::forbidden(
            "Playground sale requires the active home seed",
        ));
    }
    create_as(tx, request, None)
}

fn create_as(
    tx: &mut Tx<'_>,
    request: TillSale,
    filing_actor: Option<Uuid>,
) -> Result<TillSaleResponse> {
    let started = till_basket::now(tx);

    // Fulfilment can create settings with a first-use checkpoint. Prepare them before the
    // transaction takes sale locks or writes its invoice, payment, movements, or reservations.
    let first_use = team_settings::find(tx)?.is_none();
    if first_use {
        let team = tx.team_id()?;
        // Simultaneous first checkouts must not try to insert the same settings row.
        directory::lock_team(tx, team)?;
        team_settings::get_or_create(tx)?;
        // A concurrent checkout may have created it while we waited. Release the team
        // lock here in that case too, before taking any sale locks.
        tx.checkpoint()?;
    }
    let result = tx.unit_of_work(|tx| post_sale(tx, &request, started, first_use, filing_actor));
    let sale = till_basket::after_rollback(tx, result)?;

    // An error creating a delivery cannot un-sell the invoice.
    tx.checkpoint()?;
    if let Some(actor) = filing_actor {
        for pick in &sale.linked_picks {
            picks::ensure_delivery(tx, *pick, actor)?;
            tx.checkpoint()?;
        }
    }
    let mut invoice = tax_invoices::get(tx, sale.invoice_id, filing_actor)?;
    // The Python receipt builds its own InvoiceLineResponse and leaves this field at its
    // default. The stored invoice and its ordinary read route retain the actual snapshot.
    for line in &mut invoice.lines {
        line.exclude_from_commission = false;
    }
    let on_hand = showroom_on_hand(tx, sale.first_sku, sale.location.id)?;
    Ok(TillSaleResponse {
        invoice_id: invoice.id,
        pick_id: sale.pick_id,
        invoice_number: invoice.invoice_number,
        payment_id: sale.payment.as_ref().map(|row| row.id),
        payment_number: sale.payment.map(|row| row.payment_number),
        tender: request.tender,
        issue_date: invoice.issue_date,
        due_date: invoice.due_date,
        on_account: invoice.on_account,
        quote_number: sale.quote_number,
        subtotal_ex_vat: invoice.subtotal_ex_vat,
        vat_amount: invoice.vat_amount,
        total_inc_vat: invoice.total_inc_vat,
        vat_rate: invoice.vat_rate,
        prices_include_vat: invoice.prices_include_vat,
        lines: invoice.lines,
        location: TillSaleLocationStock {
            location_id: sale.location.id,
            location_name: sale.location.name,
            on_hand: Quantity(on_hand),
        },
    })
}

fn post_sale(
    tx: &mut Tx<'_>,
    data: &TillSale,
    started: UtcTimestamp,
    first_use: bool,
    filing_actor: Option<Uuid>,
) -> Result<PostedSale> {
    let (team, actor) = (tx.team_id()?, tx.user_id()?);
    stocktakes::assert_location_unlocked(tx, data.location_id)?;
    let location = locations::by_id(tx, team, data.location_id)?.found("Location not found")?;
    if location.is_archived {
        return Err(Error::conflict("Cannot sell from archived location"));
    }
    if location.kind != LocationType::Showroom {
        return Err(Error::conflict(
            "Till sales are only allowed at showroom locations",
        ));
    }
    sales_staff::check_sale_colleague(tx, data.sales_staff_id)?;
    let quote = data
        .price
        .quote_id
        .map(|id| quotes::lock_for_conversion(tx, id))
        .transpose()?;
    let mut basket = data
        .price
        .basket_id
        .map(|id| till_basket::lock_live(tx, id, location.id, started))
        .transpose()?;
    if let Some(basket) = &basket {
        basket.assert_matches(data.price.lines.iter().copied(), data.basket_version)?;
        till_basket::prune(tx, started)?;
    }

    let customer = active_customer(tx, data.price.customer_id)?;
    let on_account = data.tender.payment().is_none();
    let credit_checked = !on_account && !customer.is_walk_in();
    let override_note = if credit_checked {
        let note = customer_credit::authorize_override(
            tx,
            CreditOverride {
                wanted: data.credit_override,
                reason: data.credit_override_reason.as_deref(),
                user_id: filing_actor,
            },
        )?;
        customer_credit::assert_not_held(&customer, data.credit_override)?;
        note
    } else {
        None
    };
    let date = shop_date(started.0);
    if data.due_date.is_some_and(|due| due < date) {
        return Err(Error::validation(
            "Due date cannot be before the issue date",
        ));
    }

    let ids: Vec<_> = data.price.lines.iter().map(|line| line.sku_id).collect();
    let locked_skus = skus::lock(tx, &ids)?;
    // Keep the default's legacy scale if a cashier previewed the price before first use.
    // A genuinely changed rate still requires a new preview.
    let rate = if first_use && team_settings::current_vat_rate(tx)? == DEFAULT_VAT_RATE {
        Some(DEFAULT_VAT_RATE)
    } else {
        None
    };
    let (skus, preview) = price(
        tx,
        &data.price,
        &customer,
        locked_skus,
        true,
        rate,
        filing_actor,
    )?;
    if data
        .price_revision
        .as_ref()
        .is_some_and(|revision| *revision != preview.price_revision)
    {
        return Err(Error::coded_conflict(
            "till_price_conflict",
            "Prices changed. Review the new total before completing the sale.",
        ));
    }
    let quantities = preview
        .lines
        .iter()
        .map(|line| i32::try_from(line.qty).map_err(Error::internal))
        .collect::<Result<Vec<_>>>()?;
    let plan = plan_stock(
        tx,
        &location,
        &skus,
        &quantities,
        &data.pick_ids,
        basket.is_some(),
        customer.id,
    )?;

    if preview.subtotal_ex_vat <= Decimal::ZERO {
        return Err(Error::validation("Sale total must be positive"));
    }
    if credit_checked {
        customer_credit::assert_within_limit(
            tx,
            &customer,
            preview.total_inc_vat,
            data.credit_override,
        )?;
    }
    let lines = skus
        .iter()
        .zip(&preview.lines)
        .zip(&quantities)
        .map(|((sku, line), &qty)| NewInvoiceLine {
            description: sku.name.clone(),
            qty,
            unit_ex_vat: line.unit_ex_vat,
            discount_percent: Some(line.discount_percent),
            ex_vat: line.ex_vat,
            inc_vat: line.inc_vat,
            vat_amount: line.vat_amount,
            sku_id: Some(sku.id),
            price_warning: line.price_warning.clone(),
            till_no_stock_required: plan.services.contains(&sku.id),
        })
        .collect();
    let (invoice, invoice_lines) = tax_invoice_issue::issue(
        tx,
        &NewInvoice {
            due_date: data.due_date,
            prices_include_vat: preview.prices_include_vat,
            sales_staff_id: data.sales_staff_id,
            on_account,
            note_printed: data.note_printed.clone(),
            note_internal: data.note_internal.clone(),
            source: InvoiceSource::Till,
            event_note: override_note.as_deref(),
            ..NewInvoice::new(
                &customer,
                date,
                lines,
                preview.vat_rate,
                "Till tax invoice",
                filing_actor,
            )
        },
    )?;
    let payment = data
        .tender
        .payment()
        .map(|tender| post_payment(tx, &invoice, tender))
        .transpose()?;
    deduct_stock(tx, actor, &invoice, &invoice_lines, &skus, &plan.lines)?;

    let now = tx.now();
    for &pick in &plan.linked_picks {
        kit_rows::link_invoice(tx, pick, invoice.id, now)?;
    }
    if let Some(quote) = &quote {
        quotes::mark_converted(tx, quote.id, invoice.id)?;
    }
    if payment.is_some() {
        let after = TaxInvoice {
            amount_paid: invoice.total_inc_vat,
            ..invoice.clone()
        };
        invoices::save(tx, &invoice, &after, now)?;
    }
    if let Some(basket) = &mut basket {
        till_basket::set_contents(tx, basket, Cart::default(), None)?;
    }
    let pick_id = if plan.remainders.is_empty() {
        None
    } else {
        till_invoice_pick::reserve(tx, invoice.id, location.id, &plan.remainders)?;
        Some(picks::stage_till_invoice_pick(
            tx,
            invoice.id,
            customer.id,
            plan.remainders,
        )?)
    };
    if let Some(payment) = &payment {
        books_events::record(
            tx,
            BooksDocumentType::Payment,
            payment.id,
            BooksEventAction::Created,
            filing_actor,
            None,
        )?;
    }
    let first_sku = ids
        .first()
        .copied()
        .ok_or_else(|| Error::validation("Sale total must be positive"))?;
    Ok(PostedSale {
        invoice_id: invoice.id,
        payment,
        pick_id,
        linked_picks: plan.linked_picks,
        quote_number: quote.map(|quote| quote.quote_number),
        location,
        first_sku,
    })
}

fn post_payment(tx: &mut Tx<'_>, invoice: &TaxInvoice, tender: PaymentTender) -> Result<Payment> {
    let number = numbering::allocate(tx, DocumentType::Payment)?;
    let now = tx.now();
    let total = invoice.total_inc_vat;
    let payment = payments::insert(
        tx,
        &Payment {
            id: Uuid::new_v4(),
            payment_number: number,
            direction: PaymentDirection::In,
            invoice_id: Some(invoice.id),
            bill_id: None,
            customer_id: None,
            supplier_id: None,
            bank_account_code: Some(CODE_BANK.to_owned()),
            amount: total,
            currency: "ZAR".into(),
            fx_to_zar: Decimal::ONE,
            amount_zar: total,
            fx_gain_loss_zar: Decimal::ZERO,
            paid_on: invoice.issue_date,
            tender: Some(tender),
            reference: None,
            is_reconciled: false,
            reconciled_at: None,
            voided_at: None,
            voided_by_id: None,
            void_reason: None,
            created_at: now,
            updated_at: now,
            allocations: Vec::new(),
        },
    )?;
    let memo = format!(
        "Till payment {} ({})",
        payment.payment_number,
        tender.as_str()
    );
    let lines = [
        PostingLine::debit(CODE_BANK, total),
        PostingLine::credit(CODE_AR, total),
    ];
    ledger::post(
        tx,
        &Posting::new(JournalDocumentType::Payment, payment.id, &memo, &lines)
            .on(invoice.issue_date),
    )?;
    Ok(payment)
}

struct StockPlan {
    lines: Vec<StockLine>,
    /// SKUs sold without stock. Every line of such a SKU is marked, one from a pick too.
    services: HashSet<Uuid>,
    /// Units per SKU to pick elsewhere, in the order of the sale's lines.
    remainders: Vec<(Uuid, i32)>,
    linked_picks: Vec<Uuid>,
}

struct StockLine {
    index: usize,
    withdrawals: Vec<StockWithdrawal>,
    kit: bool,
    pick_id: Option<Uuid>,
}

fn plan_stock(
    tx: &mut Tx<'_>,
    location: &Location,
    skus: &[Sku],
    quantities: &[i32],
    candidate_ids: &[Uuid],
    has_basket: bool,
    customer_id: Uuid,
) -> Result<StockPlan> {
    let mut claimed = HashMap::<Uuid, i32>::new();
    let mut explicit = HashMap::new();
    let mut used = HashSet::new();
    let mut linked_picks = Vec::new();
    for (index, (sku, &qty)) in skus.iter().zip(quantities).enumerate() {
        if let Some(pick) = match_pick(tx, candidate_ids, sku, qty, &used, customer_id)? {
            let withdrawals = sale_kit_stock::plan_pick_withdrawals(tx, &pick.pick)?;
            for item in &withdrawals {
                if item.location_id == location.id {
                    *claimed.entry(item.sku_id).or_default() += item.qty;
                }
            }
            used.insert(pick.pick.id);
            linked_picks.push(pick.pick.id);
            explicit.insert(
                index,
                StockLine {
                    index,
                    withdrawals,
                    kit: true,
                    pick_id: Some(pick.pick.id),
                },
            );
        }
    }
    let mut plan = StockPlan {
        lines: Vec::new(),
        services: HashSet::new(),
        remainders: Vec::new(),
        linked_picks,
    };
    let mut blocks = Vec::new();
    for (index, (sku, &qty)) in skus.iter().zip(quantities).enumerate() {
        if let Some(picked) = explicit.remove(&index) {
            plan.lines.push(picked);
            continue;
        }
        let components = sale_kit_stock::requirements(tx, sku.id, qty)?;
        if !components.is_empty() {
            match showroom_kit(tx, sku, qty, location, &components, &mut claimed)? {
                Ok(withdrawals) => plan.lines.push(StockLine {
                    index,
                    withdrawals,
                    kit: true,
                    pick_id: None,
                }),
                Err(block) => blocks.push(*block),
            }
        } else if sku.till_no_stock_required {
            plan.services.insert(sku.id);
        } else {
            let available = showroom_on_hand(tx, sku.id, location.id)?
                - Decimal::from(claimed.get(&sku.id).copied().unwrap_or_default());
            let mut here = qty;
            if available < Decimal::from(qty) {
                if !has_basket {
                    return Err(Error::conflict(format!(
                        "Insufficient on-hand quantity for {} at this location",
                        sku.our_ref
                    )));
                }
                here = i32::try_from(whole_available_quantity(available.max(Decimal::ZERO)))
                    .map_err(Error::internal)?;
                let rest = qty - here;
                match plan.remainders.iter_mut().find(|(id, _)| *id == sku.id) {
                    Some((_, qty)) => *qty += rest,
                    None => plan.remainders.push((sku.id, rest)),
                }
            }
            if here > 0 {
                *claimed.entry(sku.id).or_default() += here;
                let withdrawals = vec![StockWithdrawal {
                    sku_id: sku.id,
                    location_id: location.id,
                    qty: here,
                    sku_ref: sku.our_ref.clone(),
                }];
                plan.lines.push(StockLine {
                    index,
                    withdrawals,
                    kit: false,
                    pick_id: None,
                });
            }
        }
    }
    if !blocks.is_empty() {
        let message = blocks
            .iter()
            .map(|block| block.message.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        return Err(Error::conflict(
            json!({"code": "kit_requires_pick", "message": message, "kits": blocks}),
        ));
    }
    Ok(plan)
}

fn match_pick(
    tx: &mut Tx<'_>,
    candidates: &[Uuid],
    sku: &Sku,
    qty: i32,
    used: &HashSet<Uuid>,
    customer_id: Uuid,
) -> Result<Option<PickRecord>> {
    let mut candidate_ids = candidates.to_vec();
    if sku.is_archived && sku.is_sellable {
        candidate_ids.sort_unstable();
        if sku.archived_at.is_none() {
            return Err(Error::validation(format!(
                "Restore SKU {} before adding it to new business",
                sku.our_ref
            )));
        }
    } else {
        sku.assert_sellable()?;
    }
    let mut invoiced = false;
    for id in candidate_ids.into_iter().filter(|id| !used.contains(id)) {
        let Some(pick) = pick_rows::by_id(tx, id, true)? else {
            continue;
        };
        if pick.source_type != PickSourceType::Till
            || !COMMITMENT_STATUSES.contains(&pick.status)
            || pick.pick.kit_sku_id != Some(sku.id)
            || pick.pick.kit_qty != Some(qty)
        {
            continue;
        }
        if sku.is_archived
            && (pick.pick.invoice_id.is_some()
                || sku
                    .archived_at
                    .is_some_and(|archived| pick.created_at > archived)
                || pick.customer_id.is_some_and(|id| id != customer_id))
        {
            continue;
        }
        if pick.pick.invoice_id.is_some() {
            invoiced = true;
            continue;
        }
        return Ok(Some(pick));
    }
    if sku.is_archived {
        return Err(Error::validation(format!(
            "Restore SKU {} before adding it to new business; only its exact, unconsumed pre-archive pick can be completed",
            sku.our_ref,
        )));
    }
    if invoiced {
        return Err(Error::conflict("Pick is already linked to an invoice"));
    }
    Ok(None)
}

fn showroom_kit(
    tx: &mut Tx<'_>,
    sku: &Sku,
    qty: i32,
    location: &Location,
    components: &[(Uuid, i32)],
    claimed: &mut HashMap<Uuid, i32>,
) -> Result<Result<Vec<StockWithdrawal>, Box<KitBlock>>> {
    let team = tx.team_id()?;
    let mut withdrawals = Vec::new();
    for &(component, need) in components {
        let available = showroom_on_hand(tx, component, location.id)?
            - Decimal::from(claimed.get(&component).copied().unwrap_or_default());
        if available < Decimal::from(need) {
            let mut missing = false;
            for &(id, need) in components {
                let total: i64 = location_stock::list_by_sku(tx, id)?
                    .into_iter()
                    .filter(|row| !row.location_is_archived)
                    .map(|row| whole_available_quantity(row.stock.on_hand))
                    .sum();
                if total - i64::from(claimed.get(&id).copied().unwrap_or_default())
                    < i64::from(need)
                {
                    missing = true;
                    break;
                }
            }
            return Ok(Err(Box::new(KitBlock::new(sku, qty, location, missing))));
        }
        let component = sku_rows::by_id(tx, team, component)?.found("SKU not found")?;
        withdrawals.push(StockWithdrawal {
            sku_id: component.id,
            location_id: location.id,
            qty: need,
            sku_ref: component.our_ref,
        });
    }
    for item in &withdrawals {
        *claimed.entry(item.sku_id).or_default() += item.qty;
    }
    Ok(Ok(withdrawals))
}

fn showroom_on_hand(tx: &mut Tx<'_>, sku: Uuid, location: Uuid) -> Result<Decimal> {
    Ok(location_stock::by_sku_and_location(tx, sku, location)?
        .map_or(Decimal::ZERO, |row| row.on_hand))
}

fn deduct_stock(
    tx: &mut Tx<'_>,
    actor: Uuid,
    invoice: &TaxInvoice,
    lines: &[InvoiceLine],
    skus: &[Sku],
    plans: &[StockLine],
) -> Result<()> {
    let category = category_accounts::posting(tx)?;
    let note = format!("Till sale {}", invoice.invoice_number);
    let reason = Reason::new(actor, UnitCostAuditSource::Till, &note).unaudited();
    let mut cogs = Vec::new();
    for plan in plans {
        let line = &lines[plan.index];
        let sku = &skus[plan.index];
        let cogs_code = category.cogs_code(sku.category.as_deref());
        let mut line_cogs = Decimal::ZERO;
        let mut components = Vec::new();
        for item in &plan.withdrawals {
            let taken = stock_movements::take_out(
                tx,
                Place::new(item.sku_id, item.location_id),
                Decimal::from(item.qty),
                &reason,
            )?;
            let cost = taken.unit_cost_zar.ok_or_else(|| {
                Error::conflict(format!(
                    "No unit cost for {} at this location",
                    item.sku_ref
                ))
            })?;
            let value = taken.total_zar()?;
            line_cogs += value;
            if plan.kit {
                components.push(KitComponentWithdrawal {
                    sku_id: item.sku_id,
                    location_id: item.location_id,
                    qty: item.qty,
                    unit_cost_zar: cost,
                    total_zar: value,
                });
            } else if line.qty == item.qty {
                invoices::set_line_cost(tx, line.id, cost)?;
            }
        }
        if plan.kit {
            sale_kit_stock::invoice_fulfillment(tx, line.id, components, cogs_code, plan.pick_id)?;
        }
        cogs.push(PostingLine::debit(cogs_code, line_cogs));
    }
    let memo = format!("COGS for till sale {}", invoice.invoice_number);
    sales_orders::post_cogs(tx, invoice.id, &memo, cogs, invoice.issue_date)
}
