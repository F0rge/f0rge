//! Draft and accepted sales orders, deposits, stock holds and remainder invoices.

use std::collections::{BTreeSet, HashMap};

use rust_decimal::Decimal;
use uuid::Uuid;

use super::{
    category_accounts, ledger, numbering, quotes, sale_kit_stock,
    sale_line_pricing::{PricingOptions, SaleLinePricing, authority_of},
    skus, stock_movements, stocktakes,
    suspect_price::{self, StoredUnit},
    tax_invoice_issue,
};
use crate::{
    domain::{
        accounts::{CODE_BANK, CODE_DEPOSITS, CODE_INVENTORY},
        archive_documents::{assert_operational_document, source_document_flags},
        cost_audit::UnitCostAuditSource,
        customers::assert_customer_active,
        error::{Error, Found, Result},
        items_label::items_label,
        journals::{JournalDocumentType, Posting, PostingLine, collapse},
        locations::LocationType,
        numbering::DocumentType,
        page::{Page, PageParams},
        pricing::shows_prices_including_vat,
        quotes::QuoteStatus,
        sale_kit_stock::DocumentPickSource,
        sale_line_pricing::{SaleLineRequest, SalePricePreview, document_totals},
        sales_orders::{
            ConfirmOrder, DepositPayment, OrderLineInput, SalesOrder, SalesOrderLine,
            SalesOrderLineResponse, SalesOrderListItem, SalesOrderPayment,
            SalesOrderPaymentResponse, SalesOrderResponse, SalesOrderStatus,
            StorefrontHandoffStatus, invoice_lines, storefront_snapshot,
        },
        skus::Sku,
        stock_movements::{Place, Reason, StockCost},
        tax_invoices::{Deposits, KitComponentWithdrawal, NewInvoice},
        text_enum::TextEnum,
        time::Timestamp,
    },
    infrastructure::db::{
        Tx, location_stock, locations, quotes as quote_rows, sale_kit_stock as kit_rows,
        sales_orders as db, skus as sku_rows, tax_invoices as invoice_rows,
    },
};

pub fn create_draft(
    tx: &mut Tx<'_>,
    customer_id: Uuid,
    inputs: &[OrderLineInput],
    notes: Option<String>,
    user_id: Option<Uuid>,
) -> Result<SalesOrderResponse> {
    let id = stage_create_draft(tx, customer_id, inputs, notes, user_id)?;
    get(tx, id, user_id)
}

pub fn stage_create_draft(
    tx: &mut Tx<'_>,
    customer_id: Uuid,
    inputs: &[OrderLineInput],
    notes: Option<String>,
    user_id: Option<Uuid>,
) -> Result<Uuid> {
    let customer = quotes::customer(tx, customer_id)?;
    assert_customer_active(customer.is_archived)?;
    let ids: Vec<_> = inputs.iter().map(|line| line.sku_id).collect();
    let skus: HashMap<_, _> = skus::lock(tx, &ids)?
        .into_iter()
        .map(|sku| (sku.id, sku))
        .collect();
    let requests = inputs
        .iter()
        .map(|line| {
            let sku = skus.get(&line.sku_id).found("SKU not found")?;
            sku.assert_sellable()?;
            Ok(SaleLineRequest::of(sku, line.qty))
        })
        .collect::<Result<Vec<_>>>()?;
    let authority = authority_of(tx, user_id)?;
    let priced =
        SaleLinePricing::for_customer(tx, &customer, authority, PricingOptions::default())?
            .price(tx, &requests)?;
    let order = SalesOrder {
        notes,
        prices_include_vat: shows_prices_including_vat(Some(&customer)),
        created_by_user_id: user_id,
        ..new_order(tx.now(), customer_id, &priced)
    };
    let lines = inputs
        .iter()
        .zip(requests)
        .zip(priced.lines)
        .map(|((line, request), price)| {
            let sku_name = request.sku.map(|sku| sku.name.clone()).unwrap_or_default();
            SalesOrderLine {
                unit_ex_vat: price.unit_ex_vat,
                discount_percent: Some(price.discount_percent),
                description: sku_name,
                notes: line.notes.clone(),
                price_warning: price.price_warning,
                ..new_line(&order, line.sku_id, line.qty)
            }
        })
        .collect();
    let id = stage(tx, order, lines)?;
    Ok(id)
}

fn new_order(now: Timestamp, customer_id: Uuid, price: &SalePricePreview) -> SalesOrder {
    SalesOrder {
        id: Uuid::new_v4(),
        created_at: now,
        updated_at: now,
        so_number: String::new(),
        customer_id,
        quote_id: None,
        location_id: None,
        invoice_id: None,
        hold_stock: false,
        awaiting_stock: false,
        status: SalesOrderStatus::Draft,
        subtotal_ex_vat: price.subtotal_ex_vat,
        vat_amount: price.vat_amount,
        total_inc_vat: price.total_inc_vat,
        vat_rate: price.vat_rate,
        amount_paid: Decimal::ZERO,
        notes: None,
        created_by_user_id: None,
        fulfillment_promise: None,
        is_archive: false,
        prices_include_vat: false,
        cin7_source_payload: None,
    }
}

fn new_line(order: &SalesOrder, sku_id: Uuid, qty: i32) -> SalesOrderLine {
    SalesOrderLine {
        id: Uuid::new_v4(),
        created_at: order.created_at,
        updated_at: order.updated_at,
        sales_order_id: order.id,
        sku_id,
        qty,
        unit_ex_vat: Decimal::ZERO,
        description: String::new(),
        notes: None,
        held_qty: 0,
        hold_location_id: None,
        hold_unit_cost_zar: None,
        fulfillment_promise: None,
        price_warning: None,
        discount_percent: None,
        kit_hold: None,
    }
}

/// Numbers and inserts a sales order with its lines, inside the caller's transaction.
pub fn stage(tx: &mut Tx<'_>, mut order: SalesOrder, lines: Vec<SalesOrderLine>) -> Result<Uuid> {
    order.so_number = numbering::allocate(tx, DocumentType::SalesOrder)?;
    let id = order.id;
    db::insert(tx, order)?;
    for line in lines {
        db::insert_line(tx, line)?;
    }
    Ok(id)
}

pub fn accept_quote(
    tx: &mut Tx<'_>,
    id: Uuid,
    data: ConfirmOrder,
    user: Uuid,
) -> Result<SalesOrderResponse> {
    let order_id = stage_accept_quote(tx, id, data, user)?;
    get(tx, order_id, Some(user))
}

pub fn stage_accept_quote(
    tx: &mut Tx<'_>,
    id: Uuid,
    data: ConfirmOrder,
    user: Uuid,
) -> Result<Uuid> {
    let quote = quotes::find(tx, id)?;
    quotes::require_draft_or_sent(&quote, "accepted")?;
    if db::by_quote(tx, id)? {
        return Err(Error::conflict("Quote already has a sales order"));
    }
    let quote_lines = quote_rows::lines(tx, &[id])?;
    let totals = document_totals(
        quote_lines
            .iter()
            .map(|line| (line.unit_ex_vat, line.qty, Some(line.discount_percent))),
        quote.vat_rate,
    );
    let now = tx.now();
    let order = SalesOrder {
        id: Uuid::new_v4(),
        created_at: now,
        updated_at: now,
        so_number: String::new(),
        customer_id: quote.customer_id,
        quote_id: Some(id),
        location_id: data.location_id,
        invoice_id: None,
        hold_stock: false,
        awaiting_stock: false,
        status: SalesOrderStatus::Open,
        subtotal_ex_vat: totals.ex_vat,
        vat_amount: totals.vat,
        total_inc_vat: totals.inc_vat,
        vat_rate: quote.vat_rate,
        amount_paid: Decimal::ZERO,
        notes: quote.notes,
        created_by_user_id: Some(user),
        fulfillment_promise: None,
        is_archive: false,
        prices_include_vat: quote.prices_include_vat,
        cin7_source_payload: None,
    };
    let lines = quote_lines
        .into_iter()
        .map(|line| SalesOrderLine {
            unit_ex_vat: line.unit_ex_vat,
            description: line.description,
            notes: line.notes,
            price_warning: line.price_warning,
            discount_percent: Some(line.discount_percent),
            ..new_line(&order, line.sku_id, line.qty)
        })
        .collect();
    let order_id = stage(tx, order, lines)?;
    quote_rows::set_status(tx, id, QuoteStatus::Accepted, now)?;
    let order = find(tx, order_id, false)?;
    apply_confirmation(tx, order, data, user)?;
    Ok(order_id)
}

pub fn confirm(
    tx: &mut Tx<'_>,
    id: Uuid,
    data: ConfirmOrder,
    user: Uuid,
) -> Result<SalesOrderResponse> {
    let paid = stage_confirm(tx, id, data, user)?;
    after_payment(tx, paid, user)
}

pub fn stage_confirm(
    tx: &mut Tx<'_>,
    id: Uuid,
    data: ConfirmOrder,
    user: Uuid,
) -> Result<OrderAfterPayment> {
    let order = find(tx, id, true)?;
    assert_operational_document(order.is_archive)?;
    if order.status != SalesOrderStatus::Draft {
        return Err(Error::conflict("Sales order is not a draft"));
    }
    let earlier_payments = payment_responses(tx, id)?;
    let order = apply_confirmation(tx, order, data, user)?;
    Ok(OrderAfterPayment {
        order,
        earlier_payments,
    })
}

fn apply_confirmation(
    tx: &mut Tx<'_>,
    before: SalesOrder,
    data: ConfirmOrder,
    user: Uuid,
) -> Result<SalesOrder> {
    let mut order = before.clone();
    order.status = SalesOrderStatus::Open;
    order.location_id = data.location_id;
    order.created_by_user_id = Some(user);
    if data.hold_stock {
        apply_hold(tx, &mut order, data.location_id, user, None)?;
    }
    if let Some(deposit) = data.deposit {
        add_deposit(tx, &mut order, deposit)?;
    }
    order.updated_at = tx.now();
    db::save(tx, &before, &order, order.updated_at)?;
    Ok(order)
}

/// Holds eligible lines while the caller owns the order transaction. Storefront can exclude
/// its made-to-order lines and persist its handoff in the same transaction.
pub fn apply_hold(
    tx: &mut Tx<'_>,
    order: &mut SalesOrder,
    location_id: Option<Uuid>,
    user: Uuid,
    eligible: Option<&BTreeSet<Uuid>>,
) -> Result<()> {
    let id =
        location_id.ok_or_else(|| Error::validation("location_id is required to hold stock"))?;
    let team = tx.team_id()?;
    let location = locations::by_id(tx, team, id)?.found("Location not found")?;
    if location.is_archived {
        return Err(Error::conflict("Cannot hold stock at archived location"));
    }
    if !matches!(
        location.kind,
        LocationType::Warehouse | LocationType::Showroom
    ) {
        return Err(Error::conflict(
            "Sales order hold is only allowed at warehouse or showroom locations",
        ));
    }
    stocktakes::assert_location_unlocked(tx, id)?;
    order.location_id = Some(id);
    let mut any_held = false;
    let mut any_unheld = false;
    let note = format!("Sales order {} hold", order.so_number);
    let reason = Reason::new(user, UnitCostAuditSource::SalesOrder, &note);
    for before in db::lines(tx, &[order.id])? {
        if eligible.is_some_and(|eligible| !eligible.contains(&before.id)) {
            any_unheld = true;
            continue;
        }
        let mut line = before.clone();
        let components = sale_kit_stock::requirements(tx, line.sku_id, line.qty)?;
        if components.is_empty() {
            let stock = location_stock::by_sku_and_location(tx, line.sku_id, id)?;
            if !stock.is_some_and(|stock| {
                stock.unit_cost_zar.is_some() && stock.on_hand >= Decimal::from(line.qty)
            }) {
                any_unheld = true;
                continue;
            }
            line.hold_unit_cost_zar = stock_movements::take_out(
                tx,
                Place::new(line.sku_id, id),
                Decimal::from(line.qty),
                &reason,
            )?
            .unit_cost_zar;
        } else {
            if !sale_kit_stock::can_hold(tx, &components, id)? {
                any_unheld = true;
                continue;
            }
            let taken = sale_kit_stock::take(tx, &components, id, &reason)?;
            line.kit_hold = Some(serde_json::to_value(taken).map_err(Error::internal)?);
        }
        line.held_qty = line.qty;
        line.hold_location_id = Some(id);
        let now = tx.now();
        db::save_hold(tx, &before, &line, now)?;
        any_held = true;
    }
    order.hold_stock = any_held;
    order.awaiting_stock = any_unheld;
    order.status = if any_unheld && !any_held {
        SalesOrderStatus::AwaitingStock
    } else {
        SalesOrderStatus::Open
    };
    Ok(())
}

pub fn add_payment(
    tx: &mut Tx<'_>,
    id: Uuid,
    data: DepositPayment,
    user: Uuid,
) -> Result<SalesOrderResponse> {
    let paid = stage_add_payment(tx, id, data)?;
    after_payment(tx, paid, user)
}

/// What the reply to a payment shows: the order as this request saved it, with the payments
/// it read under the order lock. The new payment appears on the next read, as in Python.
pub struct OrderAfterPayment {
    order: SalesOrder,
    earlier_payments: Vec<SalesOrderPaymentResponse>,
}

/// The reply to a payment or a confirmation. Call it after the checkpoint.
pub fn after_payment(
    tx: &mut Tx<'_>,
    paid: OrderAfterPayment,
    user: Uuid,
) -> Result<SalesOrderResponse> {
    find(tx, paid.order.id, false)?;
    Ok(SalesOrderResponse {
        payments: paid.earlier_payments,
        ..response(tx, paid.order, Some(user))?
    })
}

pub fn stage_add_payment(
    tx: &mut Tx<'_>,
    id: Uuid,
    data: DepositPayment,
) -> Result<OrderAfterPayment> {
    let before = require_open(tx, id)?;
    if before.amount_paid + data.amount > before.total_inc_vat {
        return Err(Error::validation("Payment would exceed sales order total"));
    }
    let earlier_payments = payment_responses(tx, id)?;
    let mut order = before.clone();
    add_deposit(tx, &mut order, data)?;
    order.updated_at = tx.now();
    db::save(tx, &before, &order, order.updated_at)?;
    Ok(OrderAfterPayment {
        order,
        earlier_payments,
    })
}

fn add_deposit(tx: &mut Tx<'_>, order: &mut SalesOrder, data: DepositPayment) -> Result<()> {
    if data.amount > order.total_inc_vat - order.amount_paid {
        return Err(Error::validation("Deposit cannot exceed remaining balance"));
    }
    let id = Uuid::new_v4();
    let date = tx.today();
    let now = tx.now();
    let tender = data.tender.as_str();
    db::insert_payment(
        tx,
        SalesOrderPayment {
            id,
            sales_order_id: order.id,
            amount: data.amount,
            tender: tender.into(),
            paid_on: date,
            created_at: now,
            updated_at: now,
        },
    )?;
    let memo = format!("Sales order deposit {} ({tender})", order.so_number);
    let lines = [
        PostingLine::debit(CODE_BANK, data.amount),
        PostingLine::credit(CODE_DEPOSITS, data.amount),
    ];
    ledger::post(
        tx,
        &Posting::new(JournalDocumentType::Payment, id, &memo, &lines).on(date),
    )?;
    // Adding to 0.00 drops the decimals that Python's sum keeps.
    let places = order.amount_paid.scale().max(data.amount.scale());
    order.amount_paid += data.amount;
    order.amount_paid.rescale(places);
    Ok(())
}

pub fn cancel(tx: &mut Tx<'_>, id: Uuid, user: Uuid) -> Result<SalesOrderResponse> {
    stage_cancel(tx, id, user)?;
    get(tx, id, Some(user))
}

pub fn stage_cancel(tx: &mut Tx<'_>, id: Uuid, user: Uuid) -> Result<()> {
    let before = find(tx, id, true)?;
    assert_operational_document(before.is_archive)?;
    if db::handoffs::status_for_order(tx, id)?.is_some() {
        return Err(Error::conflict(
            "Storefront orders require the verified refund workflow to cancel",
        ));
    }
    if before.status != SalesOrderStatus::Draft && !before.status.is_open() {
        return Err(Error::conflict("Sales order cannot be cancelled"));
    }
    release_held_stock(
        tx,
        &before,
        user,
        &format!("Sales order {} cancel restock", before.so_number),
    )?;
    if before.amount_paid > Decimal::ZERO {
        let payment_id = db::payments(tx, &[id])?
            .last()
            .map_or(id, |payment| payment.id);
        let memo = format!("Refund sales order deposits {}", before.so_number);
        let lines = [
            PostingLine::debit(CODE_DEPOSITS, before.amount_paid),
            PostingLine::credit(CODE_BANK, before.amount_paid),
        ];
        ledger::post(
            tx,
            &Posting::new(JournalDocumentType::Payment, payment_id, &memo, &lines),
        )?;
    }
    record_cancelled(tx, before)?;
    Ok(())
}

/// Releases stock after verified refund. The caller owns the order lock.
pub fn complete_storefront_cancel_after_refund(
    tx: &mut Tx<'_>,
    order: SalesOrder,
    user: Uuid,
) -> Result<()> {
    if order.invoice_id.is_some() || !order.status.is_open() {
        return Err(Error::conflict(
            "Storefront sales order is no longer eligible for cancellation",
        ));
    }
    if !order.amount_paid.is_zero() {
        return Err(Error::conflict(
            "Storefront order must have a zero deposit balance before cancellation",
        ));
    }
    release_held_stock(
        tx,
        &order,
        user,
        &format!("Storefront sales order {} cancel restock", order.so_number),
    )?;
    record_cancelled(tx, order)
}

fn record_cancelled(tx: &mut Tx<'_>, before: SalesOrder) -> Result<()> {
    let order = SalesOrder {
        status: SalesOrderStatus::Cancelled,
        hold_stock: false,
        ..before.clone()
    };
    let now = tx.now();
    Ok(db::save(tx, &before, &order, now)?)
}

fn release_held_stock(tx: &mut Tx<'_>, order: &SalesOrder, user: Uuid, note: &str) -> Result<()> {
    let lines = db::lines(tx, &[order.id])?;
    for location in lines
        .iter()
        .filter_map(|line| line.hold_location_id)
        .collect::<BTreeSet<_>>()
    {
        stocktakes::assert_location_unlocked(tx, location)?;
    }
    let reason = Reason::new(user, UnitCostAuditSource::SalesOrder, note);
    for before in lines {
        let Some(location) = before.hold_location_id.filter(|_| before.held_qty > 0) else {
            continue;
        };
        if let Some(components) = held_components(before.kit_hold.as_ref())? {
            sale_kit_stock::release(tx, &components, &reason)?;
        } else {
            let cost = held_cost(tx, &before)?
                .unit_cost_zar
                .ok_or_else(|| Error::validation("unit cost required"))?;
            stock_movements::put_in(
                tx,
                Place::new(before.sku_id, location),
                Decimal::from(before.held_qty),
                Some(cost),
                &reason,
            )?;
        }
        let line = SalesOrderLine {
            held_qty: 0,
            ..before.clone()
        };
        let now = tx.now();
        db::save_hold(tx, &before, &line, now)?;
    }
    Ok(())
}

pub(super) fn held_components(
    data: Option<&serde_json::Value>,
) -> Result<Option<Vec<KitComponentWithdrawal>>> {
    data.map(|data| serde_json::from_value(data.clone()).map_err(Error::internal))
        .transpose()
}

fn held_cost(tx: &mut Tx<'_>, line: &SalesOrderLine) -> Result<StockCost> {
    let mut cost = line.hold_unit_cost_zar;
    if cost.is_none()
        && let Some(location) = line.hold_location_id
    {
        cost = location_stock::by_sku_and_location(tx, line.sku_id, location)?
            .and_then(|stock| stock.unit_cost_zar);
    }
    Ok(StockCost {
        qty: Decimal::from(line.held_qty),
        unit_cost_zar: cost,
    })
}

pub fn find(tx: &mut Tx<'_>, id: Uuid, lock: bool) -> Result<SalesOrder> {
    db::by_id(tx, id, lock)?.found("Sales order not found")
}

fn require_open(tx: &mut Tx<'_>, id: Uuid) -> Result<SalesOrder> {
    let order = find(tx, id, true)?;
    assert_operational_document(order.is_archive)?;
    if !order.status.is_open() {
        return Err(Error::conflict("Sales order is not open"));
    }
    Ok(order)
}

pub fn list(
    tx: &mut Tx<'_>,
    params: &PageParams,
    status: Option<SalesOrderStatus>,
    customer_id: Option<Uuid>,
) -> Result<Page<SalesOrderListItem>> {
    let (orders, total) = db::page(tx, params, status, customer_id)?;
    Ok(Page {
        items: list_items(tx, orders)?,
        total,
    })
}

pub fn list_by_ids(tx: &mut Tx<'_>, ids: &[Uuid]) -> Result<Vec<SalesOrderListItem>> {
    let orders = db::by_ids(tx, ids)?;
    list_items(tx, orders)
}

fn list_items(tx: &mut Tx<'_>, orders: Vec<SalesOrder>) -> Result<Vec<SalesOrderListItem>> {
    let ids: Vec<_> = orders.iter().map(|order| order.id).collect();
    let customers: Vec<_> = orders.iter().map(|order| order.customer_id).collect();
    let locations: Vec<_> = orders
        .iter()
        .filter_map(|order| order.location_id)
        .collect();
    let team = tx.team_id()?;
    let customers = quote_rows::customer_names(tx, team, &customers)?;
    let locations = db::location_names(tx, team, &locations)?;
    let lines = db::lines(tx, &ids)?;
    let skus = skus_for_lines(tx, &lines)?;
    let mut by_order: HashMap<_, Vec<_>> = HashMap::new();
    for line in lines {
        by_order.entry(line.sales_order_id).or_default().push(line);
    }
    orders
        .into_iter()
        .map(|order| {
            let flags = source_document_flags(order.is_archive, order.cin7_source_payload.as_ref());
            let lines = by_order.remove(&order.id).unwrap_or_default();
            Ok(SalesOrderListItem {
                is_archive: flags.is_archive,
                source_amounts_known: flags.source_amounts_known,
                source_currency_known: flags.source_currency_known,
                id: order.id,
                so_number: order.so_number,
                customer_id: order.customer_id,
                customer_name: customers
                    .get(&order.customer_id)
                    .cloned()
                    .found("Customer not found")?,
                quote_id: order.quote_id,
                location_id: order.location_id,
                location_name: order.location_id.and_then(|id| locations.get(&id).cloned()),
                invoice_id: order.invoice_id,
                hold_stock: order.hold_stock,
                awaiting_stock: order.awaiting_stock,
                status: order.status,
                subtotal_ex_vat: order.subtotal_ex_vat,
                vat_amount: order.vat_amount,
                total_inc_vat: order.total_inc_vat,
                amount_paid: order.amount_paid,
                balance: order.total_inc_vat - order.amount_paid,
                notes: order.notes,
                items_label: items_label(lines.iter().filter_map(|line| {
                    skus.get(&line.sku_id)
                        .map(|sku| (sku.our_ref.as_str(), line.description.as_str()))
                })),
                created_at: order.created_at,
                updated_at: order.updated_at,
            })
        })
        .collect()
}

fn skus_for_lines(tx: &mut Tx<'_>, lines: &[SalesOrderLine]) -> Result<HashMap<Uuid, Sku>> {
    let ids: Vec<_> = lines.iter().map(|line| line.sku_id).collect();
    let team = tx.team_id()?;
    Ok(sku_rows::list_by_ids(tx, team, &ids)?
        .into_iter()
        .map(|sku| (sku.id, sku))
        .collect())
}

pub fn get(tx: &mut Tx<'_>, id: Uuid, user: Option<Uuid>) -> Result<SalesOrderResponse> {
    let order = find(tx, id, false)?;
    response(tx, order, user)
}

/// Lists orders for the authenticated trade principal's customer, with customer-safe warnings.
pub fn for_customer(tx: &mut Tx<'_>, customer: Uuid) -> Result<Vec<SalesOrderResponse>> {
    db::for_customer(tx, customer)?
        .into_iter()
        .map(|order| Ok(response(tx, order, None)?.for_customer()))
        .collect()
}

fn response(tx: &mut Tx<'_>, order: SalesOrder, user: Option<Uuid>) -> Result<SalesOrderResponse> {
    let customer = quotes::customer(tx, order.customer_id)?;
    let team = tx.team_id()?;
    let location_name = order
        .location_id
        .map(|location| locations::by_id(tx, team, location))
        .transpose()?
        .flatten()
        .map(|location| location.name);
    let invoices =
        quote_rows::invoice_numbers(tx, &order.invoice_id.into_iter().collect::<Vec<_>>())?;
    let invoice_number = invoices.into_iter().next().map(|(_, number)| number);
    let handoff = db::handoffs::status_for_order(tx, order.id)?;
    let storefront_handoff_status = handoff
        .map(|status| {
            StorefrontHandoffStatus::parse(&status)
                .ok_or_else(|| Error::internal("unknown storefront handoff status"))
        })
        .transpose()?;
    let rows = db::lines(tx, &[order.id])?;
    let skus = skus_for_lines(tx, &rows)?;
    let stored: Vec<_> = rows
        .iter()
        .map(|line| StoredUnit {
            sku_id: Some(line.sku_id),
            unit_ex_vat: line.unit_ex_vat,
            discount_percent: line.discount_percent,
        })
        .collect();
    let warnings = suspect_price::line_warnings(
        tx,
        &stored,
        user,
        order.prices_include_vat.then_some(order.vat_rate),
    )?;
    let lines = rows
        .into_iter()
        .zip(warnings)
        .map(|(line, warning)| {
            let sku = skus.get(&line.sku_id).found("SKU not found")?;
            Ok(SalesOrderLineResponse {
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
                held_qty: line.held_qty,
                hold_location_id: line.hold_location_id,
            })
        })
        .collect::<Result<_>>()?;
    let payments = payment_responses(tx, order.id)?;
    let flags = source_document_flags(order.is_archive, order.cin7_source_payload.as_ref());
    Ok(SalesOrderResponse {
        is_archive: flags.is_archive,
        source_amounts_known: flags.source_amounts_known,
        source_currency_known: flags.source_currency_known,
        id: order.id,
        so_number: order.so_number,
        customer_id: customer.id,
        customer_name: customer.name,
        quote_id: order.quote_id,
        location_id: order.location_id,
        location_name,
        invoice_id: order.invoice_id,
        invoice_number,
        storefront_handoff_status,
        hold_stock: order.hold_stock,
        awaiting_stock: order.awaiting_stock,
        status: order.status,
        subtotal_ex_vat: order.subtotal_ex_vat,
        vat_amount: order.vat_amount,
        total_inc_vat: order.total_inc_vat,
        vat_rate: order.vat_rate,
        amount_paid: order.amount_paid,
        balance: order.total_inc_vat - order.amount_paid,
        notes: order.notes,
        prices_include_vat: order.prices_include_vat,
        lines,
        payments,
        created_at: order.created_at,
        updated_at: order.updated_at,
    })
}

fn payment_responses(tx: &mut Tx<'_>, id: Uuid) -> Result<Vec<SalesOrderPaymentResponse>> {
    Ok(db::payments(tx, &[id])?
        .into_iter()
        .map(|payment| SalesOrderPaymentResponse {
            id: payment.id,
            amount: payment.amount,
            tender: payment.tender,
            paid_on: payment.paid_on,
        })
        .collect())
}

pub fn invoice(tx: &mut Tx<'_>, id: Uuid, user: Uuid) -> Result<SalesOrderResponse> {
    stage_invoice(tx, id, user)?;
    get(tx, id, Some(user))
}

pub fn stage_invoice(tx: &mut Tx<'_>, id: Uuid, user: Uuid) -> Result<()> {
    if let Some(status) = db::handoffs::status_for_order(tx, id)?
        && status != "imported"
    {
        return Err(Error::conflict(format!(
            "This storefront order is invoiced by its import, which is {}. Retry the import instead.",
            status.replace('_', " ")
        )));
    }
    stage_remainder_invoice(tx, id, user, UnitCostAuditSource::SalesOrder, |_, _| Ok(()))?;
    Ok(())
}

/// Issues within the caller's open transaction. The storefront stages its handoff through
/// `before_commit` after the invoice, stock and order writes but before they can commit.
pub fn create_remainder_invoice(
    tx: &mut Tx<'_>,
    id: Uuid,
    user: Uuid,
    stock_source: UnitCostAuditSource,
    before_commit: impl FnOnce(&mut Tx<'_>, Uuid) -> Result<()>,
) -> Result<SalesOrderResponse> {
    stage_remainder_invoice(tx, id, user, stock_source, before_commit)?;
    get(tx, id, Some(user))
}

/// Writes the invoice and callback together in the caller's transaction. The caller
/// commits before reading the HTTP response. Returns the new invoice's ID.
pub fn stage_remainder_invoice(
    tx: &mut Tx<'_>,
    id: Uuid,
    user: Uuid,
    stock_source: UnitCostAuditSource,
    before_commit: impl FnOnce(&mut Tx<'_>, Uuid) -> Result<()>,
) -> Result<Uuid> {
    let before = require_open(tx, id)?;
    if before.invoice_id.is_some() {
        return Err(Error::conflict("Sales order already invoiced"));
    }
    if db::unresolved_refund(tx, id)? {
        return Err(Error::conflict(
            "Resolve the Storefront refund before invoicing the sales order",
        ));
    }
    let lines = db::lines(tx, &[id])?;
    let handoff = db::handoffs::by_sales_order(tx, id)?;
    let snapshot = handoff
        .map(|handoff| storefront_snapshot(&lines, handoff.payload))
        .transpose()?;
    let source = if snapshot.is_some() {
        UnitCostAuditSource::Storefront
    } else {
        stock_source
    };
    let billed = invoice_lines(&before, &lines, snapshot.as_ref())?;
    let outgoing: Vec<_> = lines
        .iter()
        .filter(|line| line.held_qty < line.qty)
        .collect();
    let kit_lines = outgoing
        .iter()
        .filter(|line| line.held_qty == 0)
        .map(|line| (line.id, (line.sku_id, line.qty)))
        .collect();
    let picked =
        sale_kit_stock::document_picks(tx, DocumentPickSource::SalesOrder, id, &kit_lines)?;
    if outgoing.iter().any(|line| !picked.contains_key(&line.id)) {
        let location = before
            .location_id
            .ok_or_else(|| Error::validation("Location is required to issue remaining stock"))?;
        stocktakes::assert_location_unlocked(tx, location)?;
    }
    let customer = quotes::customer(tx, before.customer_id)?;
    let date = tx.today();
    let memo = format!("Apply sales order deposits {}", before.so_number);
    let (invoice, invoice_lines) = tax_invoice_issue::issue(
        tx,
        &NewInvoice {
            prices_include_vat: before.prices_include_vat,
            deposits: Some(Deposits {
                source_id: id,
                memo: &memo,
                amount: before.amount_paid,
            }),
            ..NewInvoice::new(
                &customer,
                date,
                billed,
                before.vat_rate,
                "Sales order tax invoice",
                Some(user),
            )
        },
    )?;
    let category = category_accounts::posting(tx)?;
    let skus = skus_for_lines(tx, &lines)?;
    let note = format!("Sales order {} remainder", before.so_number);
    let reason = Reason::new(user, source, &note);
    let mut cogs = Vec::new();
    for (before_line, billed_line) in lines.into_iter().zip(invoice_lines) {
        let code = category.cogs_code(
            skus.get(&before_line.sku_id)
                .and_then(|sku| sku.category.as_deref()),
        );
        let mut line = before_line.clone();
        let mut components = held_components(line.kit_hold.as_ref())?;
        let plan = picked.get(&line.id);
        let mut sold = None;
        if line.held_qty < line.qty {
            let location = plan
                .map(|plan| plan.location_id)
                .or(before.location_id)
                .ok_or_else(|| {
                    Error::validation("Location is required to issue remaining stock")
                })?;
            let remaining = line.qty - line.held_qty;
            let requirements = match plan {
                Some(plan) => plan.requirements_for(remaining)?,
                None if line.held_qty == 0 => {
                    sale_kit_stock::requirements(tx, line.sku_id, remaining)?
                }
                None => Vec::new(),
            };
            if requirements.is_empty() {
                sold = Some(stock_movements::take_out(
                    tx,
                    Place::new(line.sku_id, location),
                    Decimal::from(remaining),
                    &reason,
                )?);
            } else {
                let taken = sale_kit_stock::take(tx, &requirements, location, &reason)?;
                line.kit_hold = Some(serde_json::to_value(&taken).map_err(Error::internal)?);
                components = Some(taken);
            }
            line.held_qty = line.qty;
            line.hold_location_id = Some(location);
            let now = tx.now();
            db::save_hold(tx, &before_line, &line, now)?;
        }
        let pick = plan.map(|plan| plan.pick_id);
        if let Some(pick) = pick {
            let now = tx.now();
            kit_rows::link_invoice(tx, pick, invoice.id, now)?;
        }
        let cost = if let Some(components) = components {
            sale_kit_stock::invoice_fulfillment(tx, billed_line.id, components, code, pick)?
        } else {
            let sold = match sold {
                Some(sold) => sold,
                None => held_cost(tx, &line)?,
            };
            record_line_cost(tx, billed_line.id, sold)?
        };
        cogs.push(PostingLine::debit(code, cost));
    }
    post_cogs(
        tx,
        invoice.id,
        &format!("COGS for sales order {}", before.so_number),
        cogs,
        date,
    )?;
    let order = SalesOrder {
        invoice_id: Some(invoice.id),
        status: SalesOrderStatus::Invoiced,
        awaiting_stock: false,
        ..before.clone()
    };
    let now = tx.now();
    db::save(tx, &before, &order, now)?;
    before_commit(tx, invoice.id)?;
    Ok(invoice.id)
}

pub(super) fn record_line_cost(tx: &mut Tx<'_>, id: Uuid, sold: StockCost) -> Result<Decimal> {
    let total = sold.total_zar()?;
    if let Some(cost) = sold.unit_cost_zar {
        invoice_rows::set_line_cost(tx, id, cost)?;
    }
    Ok(total)
}

pub(super) fn post_cogs(
    tx: &mut Tx<'_>,
    id: Uuid,
    memo: &str,
    mut lines: Vec<PostingLine>,
    date: chrono::NaiveDate,
) -> Result<()> {
    let total: Decimal = lines.iter().map(|line| line.debit).sum();
    if total > Decimal::ZERO {
        lines.push(PostingLine::credit(CODE_INVENTORY, total));
        let lines = collapse(&lines);
        ledger::post(
            tx,
            &Posting::new(JournalDocumentType::Invoice, id, memo, &lines).on(date),
        )?;
    }
    Ok(())
}
