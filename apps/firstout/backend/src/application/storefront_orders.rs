use std::collections::{BTreeSet, HashMap};

use chrono::TimeDelta;
use rust_decimal::Decimal;
use serde_json::Value;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{
    Tx, ledger,
    ops_commerce::{self, MachineRequest},
    sales_orders,
    storefront_fulfillment::{self, CollectionStatus},
    team_settings, users,
};
use crate::{
    domain::{
        accounts::{CODE_DEPOSITS, CODE_STOREFRONT_CLEARING},
        books_periods::is_period_locked,
        cost_audit::UnitCostAuditSource,
        customers::NewCustomer,
        error::{Error, Found, Kind, Result},
        identity::{constant_time_eq, hex},
        journals::{JournalDocumentType, Posting, PostingLine},
        sales_orders::{CommerceOrder, SalesOrder, SalesOrderLine, SalesOrderStatus},
        storefront_orders::{
            ReceiptStatus, StorefrontHandoffListResponse, StorefrontHandoffResponse,
            StorefrontOrderStatusItem, StorefrontOrderStatusResponse, as_utc, canonical_json,
            has_made_to_order, money, paid_line_notes, stocked_requirements,
        },
        storefront_paid_order::StorefrontPaidOrder,
        time::shop_date,
    },
    infrastructure::db::{customers, sales_orders as orders, skus, storefront_orders as db},
    state::AppState,
};
use orders::handoffs;

const CHANNEL: &str = "storefront";
const NOT_FOUND: &str = "Storefront handoff not found";

pub enum Acceptance {
    New,
    Replay,
    Incomplete,
}

/// Commits the immutable capture first, then separately leases, selects stock and fulfils it.
pub fn accept(
    state: &AppState,
    request: &MachineRequest,
    payload: Value,
) -> Result<(StorefrontHandoffResponse, Acceptance)> {
    let order = StorefrontPaidOrder::from_payload(payload.clone()).map_err(Error::internal)?;
    let digest = hex(&Sha256::digest(canonical_json(&payload)?.as_bytes()));
    let recorded = ops_commerce::machine(state, request, |tx, company| {
        if order.company_id != company {
            return Err(Error::forbidden("Wrong operational company"));
        }
        let existing =
            handoffs::by_identity(tx, company, CHANNEL, &order.external_order_id, false)?;
        if let Some(existing) = existing {
            if !constant_time_eq(&existing.payload_sha256, &digest) {
                return Err(Error::conflict(
                    "Order identity was already used for another payload",
                ));
            }
            return Ok((existing.id, false));
        }
        refuse_reused_payment(tx, &order)?;
        tx.recover_integrity(
            |tx| record_paid(tx, &order, &payload, &digest).map(|id| (id, true)),
            |tx, _| {
                let existing =
                    handoffs::by_identity(tx, company, CHANNEL, &order.external_order_id, false)?;
                if let Some(existing) = existing
                    && constant_time_eq(&existing.payload_sha256, &digest)
                {
                    return Ok((existing.id, false));
                }
                refuse_reused_payment(tx, &order)?;
                Err(Error::internal("Could not record the storefront capture"))
            },
        )
    });
    let (id, is_new) = match recorded {
        Err(error) if is_period_locked(&error) => {
            return Err(Error::unavailable(
                "Books period is locked for the payment date; retry after it is reopened",
            ));
        }
        other => other?,
    };
    let row = attempt_import(state, order.company_id, id, None)?;
    let acceptance = match (row.status.as_str(), is_new) {
        ("imported", true) => Acceptance::New,
        ("imported", false) => Acceptance::Replay,
        _ => Acceptance::Incomplete,
    };
    Ok((row.try_into()?, acceptance))
}

fn refuse_reused_payment(tx: &mut Tx<'_>, order: &StorefrontPaidOrder) -> Result<()> {
    if handoffs::payment_in_use(tx, order.company_id, CHANNEL, &order.external_payment_id)? {
        return Err(Error::conflict("Payment identity was already used"));
    }
    Ok(())
}

fn ordered_locations(tx: &mut Tx<'_>) -> Result<Vec<Uuid>> {
    let preferred =
        team_settings::find(tx)?.and_then(|settings| settings.default_receive_location_id);
    Ok(db::ordered_locations(tx, preferred)?)
}

fn record_paid(
    tx: &mut Tx<'_>,
    order: &StorefrontPaidOrder,
    payload: &Value,
    digest: &str,
) -> Result<Uuid> {
    let sku_ids: Vec<_> = order.lines.iter().map(|line| line.source_sku_id).collect();
    let skus: HashMap<_, _> = skus::list_by_ids(tx, order.company_id, &sku_ids)?
        .into_iter()
        .map(|sku| (sku.id, sku.our_ref))
        .collect();
    for line in &order.lines {
        if skus.get(&line.source_sku_id) != Some(&line.sku) {
            return Err(Error::conflict(
                "An order item no longer matches its operational SKU",
            ));
        }
    }

    let now = tx.now();
    let customer_id = match db::customer_for_email(tx, &order.customer.email)? {
        Some(id) => id,
        None => {
            let customer = NewCustomer {
                name: order.customer.name.clone(),
                email: Some(order.customer.email.clone()),
                phone: Some(order.customer.phone.clone()),
                billing_address: (!order.customer.billing_address.is_empty())
                    .then(|| order.customer.billing_address.clone()),
                ..NewCustomer::named(&order.customer.name)
            };
            customers::insert(tx, &customer, now)?.id
        }
    };
    let location_id = ordered_locations(tx)?.first().copied();
    let sales_order_id = Uuid::new_v4();
    let amount = money(order.totals.total_minor_zar);
    let sales_order = SalesOrder {
        id: sales_order_id,
        created_at: now,
        updated_at: now,
        so_number: String::new(),
        customer_id,
        quote_id: None,
        location_id,
        invoice_id: None,
        hold_stock: false,
        awaiting_stock: true,
        status: SalesOrderStatus::AwaitingStock,
        subtotal_ex_vat: money(
            order.totals.subtotal_ex_minor_zar + order.totals.delivery_ex_minor_zar,
        ),
        vat_amount: money(order.totals.tax_minor_zar),
        total_inc_vat: amount,
        amount_paid: amount,
        notes: Some(format!(
            "Storefront order {}; delivery {}",
            order.external_order_id, order.fulfillment.reference
        )),
        created_by_user_id: None,
        fulfillment_promise: optional_snapshot(&payload["fulfillment_promise"]),
        is_archive: false,
        prices_include_vat: true,
        cin7_source_payload: None,
        vat_rate: team_settings::current_vat_rate(tx)?,
    };
    let lines = order
        .lines
        .iter()
        .zip(payload["lines"].as_array().into_iter().flatten())
        .map(|(line, snapshot)| SalesOrderLine {
            id: Uuid::new_v4(),
            created_at: now,
            updated_at: now,
            sales_order_id,
            sku_id: line.source_sku_id,
            qty: line.quantity,
            unit_ex_vat: money(line.unit_ex_minor_zar),
            description: line.title.clone(),
            notes: Some(format!("Storefront line {}", line.external_line_id)),
            held_qty: 0,
            hold_location_id: None,
            hold_unit_cost_zar: None,
            fulfillment_promise: optional_snapshot(&snapshot["fulfillment_promise"]),
            price_warning: None,
            discount_percent: None,
            kit_hold: None,
        })
        .collect();
    sales_orders::stage(tx, sales_order, lines)?;

    let id = Uuid::new_v4();
    let memo = format!("Storefront captured payment {}", order.external_order_id);
    let entries = [
        PostingLine::debit(CODE_STOREFRONT_CLEARING, amount),
        PostingLine::credit(CODE_DEPOSITS, amount),
    ];
    let journal = ledger::post(
        tx,
        &Posting::new(JournalDocumentType::Payment, id, &memo, &entries)
            .on(shop_date(as_utc(&order.payment.captured_at)))
            .from_source("storefront"),
    )?;
    db::insert(
        tx,
        &CommerceOrder {
            id,
            created_at: now,
            updated_at: now,
            company_id: order.company_id,
            channel: CHANNEL.into(),
            external_order_id: order.external_order_id.clone(),
            external_payment_id: order.external_payment_id.clone(),
            gateway_provider: order.payment.provider.clone(),
            gateway_reference: order.payment.reference.clone(),
            currency_code: "ZAR".into(),
            captured_amount_minor: i32::try_from(order.payment.amount_minor_zar).map_err(|_| {
                Error::internal("Storefront capture exceeds the database amount range")
            })?,
            payload_sha256: digest.into(),
            payload: payload.clone(),
            correlation_id: order.correlation_id.clone(),
            status: "pending".into(),
            failure_code: None,
            attempt_count: 0,
            last_attempt_at: None,
            imported_at: None,
            sales_order_id,
            payment_journal_id: journal,
            fulfillment_status: "confirmed".into(),
            fulfillment_revision: 0,
            cancelled_at: None,
        },
    )?;
    Ok(id)
}

fn optional_snapshot(value: &Value) -> Option<Value> {
    (!value.is_null()).then(|| value.clone())
}

fn available_location(tx: &mut Tx<'_>, order: &StorefrontPaidOrder) -> Result<Option<Uuid>> {
    let ids = ordered_locations(tx)?;
    let required = stocked_requirements(order);
    let skus: Vec<_> = required.keys().copied().collect();
    let available: HashMap<_, _> = db::stock_at_locations(tx, &ids, &skus)?
        .into_iter()
        .map(|(location, sku, quantity)| ((location, sku), quantity))
        .collect();
    Ok(ids.into_iter().find(|location| {
        required.iter().all(|(sku, quantity)| {
            available
                .get(&(*location, *sku))
                .copied()
                .unwrap_or_default()
                >= Decimal::from(*quantity)
        })
    }))
}

fn attempt_import(
    state: &AppState,
    company: Uuid,
    id: Uuid,
    requested_by: Option<Uuid>,
) -> Result<CommerceOrder> {
    let (handoff, attempt) = state.tx(Some(company), |tx| {
        let row = find(tx, id, company, true)?;
        let now = tx.now();
        if row.status == "imported"
            || (row.status == "processing"
                && row
                    .last_attempt_at
                    .is_some_and(|last| *last > *now - TimeDelta::minutes(2)))
        {
            return Ok((row, None));
        }
        db::claim(tx, &row, now)?;
        // The row is locked and claim has advanced this count in the database.
        let attempt = row.attempt_count + 1;
        Ok((row, Some(attempt)))
    })?;
    let Some(attempt) = attempt else {
        return Ok(handoff);
    };

    let payload =
        StorefrontPaidOrder::from_payload(handoff.payload.clone()).map_err(Error::internal)?;
    let selected = state.tx(Some(company), |tx| {
        // Stock is a hint. Recheck the claim before locking or writing the order.
        let location = available_location(tx, &payload)?;
        let Some(current) = current_claim(tx, company, id, attempt)? else {
            return Ok(Selection::Superseded);
        };
        let Some(location) = location else {
            return Ok(Selection::Failed("stock_conflict", "stock_unavailable"));
        };
        let Some(before) = orders::by_id(tx, current.sales_order_id, true)? else {
            return Ok(Selection::Failed("failed", "sales_order_missing"));
        };
        let mut order = before.clone();
        order.location_id = Some(location);
        order.awaiting_stock = true;
        let now = tx.now();
        orders::save(tx, &before, &order, now)?;
        Ok(Selection::Location(location))
    })?;
    let location = match selected {
        Selection::Superseded => return state.tx(Some(company), |tx| find(tx, id, company, false)),
        Selection::Location(location) => location,
        Selection::Failed(status, code) => {
            return finish_failed(state, company, id, attempt, status, code);
        }
    };

    let actor = state.tx(Some(company), |tx| {
        if current_claim(tx, company, id, attempt)?.is_none() {
            return Ok(None);
        }
        users::ensure_storefront_actor(tx, Some(company)).map(Some)
    })?;
    let Some(actor) = actor else {
        return state.tx(Some(company), |tx| find(tx, id, company, false));
    };
    let actor = requested_by.unwrap_or(actor);
    let result = state.tx(Some(company), |tx| {
        let Some(current) = current_claim(tx, company, id, attempt)? else {
            return Ok(());
        };
        if has_made_to_order(&payload) {
            hold_stocked_lines(tx, &current, &payload, location, actor)?;
            record_acknowledgements(tx, &current, &payload)
        } else {
            sales_orders::create_remainder_invoice(
                tx,
                current.sales_order_id,
                actor,
                UnitCostAuditSource::Storefront,
                |tx, _| {
                    record_acknowledgements(tx, &current, &payload)?;
                    // Python commits the entire invoice and import before refreshing the response.
                    tx.checkpoint()
                },
            )?;
            Ok(())
        }
    });
    if let Err(error) = result {
        let (status, code) = if error.is(Kind::Conflict) {
            if error.to_string() == "Insufficient on-hand quantity" {
                ("stock_conflict", "stock_unavailable")
            } else {
                ("failed", "inventory_or_period_conflict")
            }
        } else {
            ("failed", "handoff_processing_failed")
        };
        return finish_failed(state, company, id, attempt, status, code);
    }
    state.tx(Some(company), |tx| find(tx, id, company, false))
}

enum Selection {
    Superseded,
    Location(Uuid),
    Failed(&'static str, &'static str),
}

/// A replacement advances the attempt count under the same handoff lock.
/// Hold that lock until the writes for this attempt commit.
fn current_claim(
    tx: &mut Tx<'_>,
    company: Uuid,
    id: Uuid,
    attempt: i32,
) -> Result<Option<CommerceOrder>> {
    let current = find(tx, id, company, true)?;
    Ok((current.status == "processing" && current.attempt_count == attempt).then_some(current))
}

fn hold_stocked_lines(
    tx: &mut Tx<'_>,
    handoff: &CommerceOrder,
    payload: &StorefrontPaidOrder,
    location: Uuid,
    actor: Uuid,
) -> Result<()> {
    let before = orders::by_id(tx, handoff.sales_order_id, true)?.found("Sales order not found")?;
    let lines = orders::lines(tx, &[before.id])?;
    let expected = paid_line_notes(payload, false);
    let actual: BTreeSet<_> = lines.iter().filter_map(|line| line.notes.clone()).collect();
    if lines.len() != expected.len() || actual != expected {
        return Err(Error::conflict(
            "Storefront order lines no longer match the paid snapshot",
        ));
    }
    let stocked = paid_line_notes(payload, true);
    let ids: BTreeSet<_> = lines
        .iter()
        .filter(|line| {
            line.notes
                .as_ref()
                .is_some_and(|notes| stocked.contains(notes))
        })
        .map(|line| line.id)
        .collect();
    let mut order = before.clone();
    if !ids.is_empty() {
        sales_orders::apply_hold(tx, &mut order, Some(location), actor, Some(&ids))?;
        let lines = orders::lines(tx, &[before.id])?;
        if lines
            .iter()
            .any(|line| ids.contains(&line.id) && line.held_qty != line.qty)
        {
            return Err(Error::conflict("Insufficient on-hand quantity"));
        }
    }
    order.awaiting_stock = true;
    order.status = SalesOrderStatus::AwaitingStock;
    let now = tx.now();
    orders::save(tx, &before, &order, now)?;
    Ok(())
}

fn record_acknowledgements(
    tx: &mut Tx<'_>,
    handoff: &CommerceOrder,
    payload: &StorefrontPaidOrder,
) -> Result<()> {
    let now = tx.now();
    for line in &payload.lines {
        let commitment = format!(
            "storefront:{}:{}",
            payload.external_order_id, line.external_line_id
        );
        db::acknowledge(
            tx,
            handoff.company_id,
            &commitment,
            line.source_sku_id,
            line.quantity,
            now,
        )?;
    }
    db::import(tx, handoff.id, now)?;
    Ok(())
}

fn finish_failed(
    state: &AppState,
    company: Uuid,
    id: Uuid,
    attempt: i32,
    status: &str,
    code: &str,
) -> Result<CommerceOrder> {
    state.tx(Some(company), |tx| {
        if current_claim(tx, company, id, attempt)?.is_some() {
            let now = tx.now();
            db::fail(tx, id, status, code, now)?;
        }
        Ok(())
    })?;
    state.tx(Some(company), |tx| find(tx, id, company, false))
}

pub fn find(tx: &mut Tx<'_>, id: Uuid, company: Uuid, lock: bool) -> Result<CommerceOrder> {
    handoffs::by_id(tx, id, lock)?
        .filter(|row| row.company_id == company && row.channel == CHANNEL)
        .found(NOT_FOUND)
}

pub fn list(tx: &mut Tx<'_>) -> Result<StorefrontHandoffListResponse> {
    let company = ops_commerce::require_company_staff(tx)?;
    let items = handoffs::list_latest(tx, company, 100)?
        .into_iter()
        .map(TryInto::try_into)
        .collect::<Result<_>>()?;
    Ok(StorefrontHandoffListResponse { items })
}

pub fn retry(
    state: &AppState,
    company: Uuid,
    user: Uuid,
    id: Uuid,
) -> Result<StorefrontHandoffResponse> {
    attempt_import(state, company, id, Some(user))?.try_into()
}

pub fn update_collection(
    tx: &mut Tx<'_>,
    id: Uuid,
    status: CollectionStatus,
) -> Result<StorefrontHandoffResponse> {
    let company = ops_commerce::require_company_staff(tx)?;
    handoffs::by_id(tx, id, false)?
        .filter(|row| row.company_id == company)
        .found("Storefront order not found")?;
    storefront_fulfillment::update_collection_status(tx, id, status)?.try_into()
}

pub fn statuses(
    tx: &mut Tx<'_>,
    company: Uuid,
    ids: Vec<String>,
) -> Result<StorefrontOrderStatusResponse> {
    let receipts = handoffs::receipt_statuses(tx, company, &ids)?;
    let items = ids
        .into_iter()
        .map(|external_order_id| {
            let status = match receipts
                .get(&external_order_id)
                .map(|(state, exists)| (state.as_str(), *exists))
            {
                Some(("imported", true)) => ReceiptStatus::Imported,
                Some(("stock_conflict", true)) => ReceiptStatus::StockConflict,
                Some((_, true)) => ReceiptStatus::Failed,
                _ => ReceiptStatus::Missing,
            };
            StorefrontOrderStatusItem {
                external_order_id,
                status,
            }
        })
        .collect();
    Ok(StorefrontOrderStatusResponse { items })
}
