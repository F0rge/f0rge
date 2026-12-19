//! Correcting stock by hand. Completing moves the stock and posts one journal.

use std::collections::{HashMap, HashSet};

use rust_decimal::Decimal;
use uuid::Uuid;

use super::{category_accounts, ledger, skus, stock_movements, stocktakes};
use crate::{
    domain::{
        accounts::{CODE_INVENTORY, CODE_OPENING},
        cost_audit::UnitCostAuditSource,
        error::{Error, Found, Result},
        journals::{JournalDocumentType, Posting, PostingLine, collapse},
        money::cents,
        stock_adjustments::{
            Adjustment, AdjustmentLine, StockAdjustmentLineResponse, StockAdjustmentReason,
            StockAdjustmentResponse, StockAdjustmentStatus,
        },
        stock_movements::{Place, Reason},
    },
    infrastructure::db::{Tx, location_stock, locations, stock_adjustments},
};

/// Newest first. Without `include_lines` every adjustment comes back with no lines.
pub fn list(tx: &mut Tx<'_>, include_lines: bool) -> Result<Vec<StockAdjustmentResponse>> {
    let adjustments = stock_adjustments::list(tx)?;
    if !include_lines {
        let shown = adjustments.into_iter();
        let shown = shown.map(|adjustment| with_lines(adjustment, Vec::new(), &HashMap::new()));
        return Ok(shown.collect());
    }
    let ids: Vec<Uuid> = adjustments.iter().map(|adjustment| adjustment.id).collect();
    let mut lines = stock_adjustments::lines_of(tx, &ids)?;
    let location_ids: HashSet<Uuid> = adjustments.iter().map(|row| row.location_id).collect();
    let mut on_hand = HashMap::new();
    for id in location_ids {
        on_hand.insert(id, on_hand_at(tx, id)?);
    }
    Ok(adjustments
        .into_iter()
        .map(|adjustment| {
            let lines = lines.remove(&adjustment.id).unwrap_or_default();
            let at_location = &on_hand[&adjustment.location_id];
            with_lines(adjustment, lines, at_location)
        })
        .collect())
}

fn on_hand_at(tx: &mut Tx<'_>, location_id: Uuid) -> Result<HashMap<Uuid, Decimal>> {
    let rows = location_stock::list_by_location(tx, location_id)?;
    Ok(rows
        .into_iter()
        .map(|row| (row.sku_id, row.on_hand))
        .collect())
}

fn with_lines(
    adjustment: Adjustment,
    mut lines: Vec<AdjustmentLine>,
    on_hand: &HashMap<Uuid, Decimal>,
) -> StockAdjustmentResponse {
    lines.sort_by(|a, b| a.our_ref.cmp(&b.our_ref));
    StockAdjustmentResponse {
        id: adjustment.id,
        location_id: adjustment.location_id,
        location_name: adjustment.location_name,
        reason: adjustment.reason,
        notes: adjustment.notes,
        status: adjustment.status,
        lines: lines
            .into_iter()
            .map(|line| {
                let on_hand = on_hand.get(&line.sku_id).copied().unwrap_or_default();
                StockAdjustmentLineResponse::new(line, on_hand, adjustment.status)
            })
            .collect(),
        created_at: adjustment.created_at,
        updated_at: adjustment.updated_at,
    }
}

pub fn get(tx: &mut Tx<'_>, id: Uuid) -> Result<StockAdjustmentResponse> {
    let adjustment = stock_adjustments::by_id(tx, id)?.found("Adjustment not found")?;
    let lines = lines_of(tx, id)?;
    let on_hand = on_hand_at(tx, adjustment.location_id)?;
    Ok(with_lines(adjustment, lines, &on_hand))
}

fn lines_of(tx: &mut Tx<'_>, id: Uuid) -> Result<Vec<AdjustmentLine>> {
    let mut lines = stock_adjustments::lines_of(tx, &[id])?;
    Ok(lines.remove(&id).unwrap_or_default())
}

/// The adjustment, locked until the transaction ends.
fn lock_draft(tx: &mut Tx<'_>, id: Uuid) -> Result<Adjustment> {
    let adjustment = stock_adjustments::lock(tx, id)?.found("Adjustment not found")?;
    adjustment.require_draft()?;
    Ok(adjustment)
}

pub fn create(
    tx: &mut Tx<'_>,
    location_id: Uuid,
    reason: StockAdjustmentReason,
    notes: Option<&str>,
    user_id: Uuid,
) -> Result<StockAdjustmentResponse> {
    let team_id = tx.team_id()?;
    let location = locations::by_id(tx, team_id, location_id)?.found("Location not found")?;
    if location.is_archived {
        return Err(Error::conflict("Cannot adjust archived location"));
    }
    stocktakes::assert_location_unlocked(tx, location_id)?;
    let (id, now) = (Uuid::new_v4(), tx.now());
    stock_adjustments::insert(tx, (id, location_id), reason, notes, user_id, now)?;
    get(tx, id)
}

fn line_response(
    tx: &mut Tx<'_>,
    adjustment: &Adjustment,
    line: AdjustmentLine,
) -> Result<StockAdjustmentLineResponse> {
    let stock = location_stock::by_sku_and_location(tx, line.sku_id, adjustment.location_id)?;
    let on_hand = stock.map_or(Decimal::ZERO, |stock| stock.on_hand);
    Ok(StockAdjustmentLineResponse::new(
        line,
        on_hand,
        adjustment.status,
    ))
}

/// Answers with the cost as it was sent, as Python does.
pub fn add_line(
    tx: &mut Tx<'_>,
    adjustment_id: Uuid,
    sku_id: Uuid,
    qty_delta: Decimal,
    unit_cost_zar: Option<Decimal>,
) -> Result<StockAdjustmentLineResponse> {
    let adjustment = lock_draft(tx, adjustment_id)?;
    adjustment.reason.check_quantity(qty_delta)?;
    let sku = skus::find(tx, sku_id)?;
    let line = AdjustmentLine {
        id: Uuid::new_v4(),
        adjustment_id,
        sku_id,
        our_ref: sku.our_ref,
        name: sku.name,
        category: sku.category,
        qty_delta,
        unit_cost_zar,
    };
    let now = tx.now();
    stock_adjustments::insert_line(tx, &line, now)?;
    line_response(tx, &adjustment, line)
}

fn find_line(tx: &mut Tx<'_>, adjustment_id: Uuid, line_id: Uuid) -> Result<AdjustmentLine> {
    let lines = lines_of(tx, adjustment_id)?;
    let found = lines.into_iter().find(|line| line.id == line_id);
    found.found("Adjustment line not found")
}

/// The outer `None` leaves a value alone. A quantity cannot be cleared.
pub fn update_line(
    tx: &mut Tx<'_>,
    adjustment_id: Uuid,
    line_id: Uuid,
    qty_delta: Option<Option<Decimal>>,
    unit_cost_zar: Option<Option<Decimal>>,
) -> Result<StockAdjustmentLineResponse> {
    let adjustment = lock_draft(tx, adjustment_id)?;
    let before = find_line(tx, adjustment_id, line_id)?;
    let mut line = before.clone();
    if let Some(qty_delta) = qty_delta {
        line.qty_delta = qty_delta.unwrap_or_default();
        adjustment.reason.check_quantity(line.qty_delta)?;
    }
    if let Some(unit_cost_zar) = unit_cost_zar {
        line.unit_cost_zar = unit_cost_zar;
    }
    let now = tx.now();
    stock_adjustments::save_line(tx, &before, &line, now)?;
    line_response(tx, &adjustment, line)
}

pub fn delete_line(tx: &mut Tx<'_>, adjustment_id: Uuid, line_id: Uuid) -> Result<()> {
    lock_draft(tx, adjustment_id)?;
    find_line(tx, adjustment_id, line_id)?;
    Ok(stock_adjustments::delete_line(tx, line_id)?)
}

/// Moves the stock of every line and posts its value: a decrease to the category's account,
/// an increase to opening equity.
pub fn complete(tx: &mut Tx<'_>, id: Uuid, user_id: Uuid) -> Result<StockAdjustmentResponse> {
    let adjustment = lock_draft(tx, id)?;
    let lines = lines_of(tx, id)?;
    if lines.is_empty() {
        return Err(Error::validation("Adjustment has no lines"));
    }
    let location_id = adjustment.location_id;
    stocktakes::assert_location_unlocked(tx, location_id)?;
    // Every line is checked before any stock moves, so its cost is the one from before.
    let mut priced = Vec::new();
    for line in lines {
        adjustment.reason.check_quantity(line.qty_delta)?;
        let stock = location_stock::by_sku_and_location(tx, line.sku_id, location_id)?;
        let stocked_at = stock.and_then(|stock| stock.unit_cost_zar);
        let typed = line
            .unit_cost_zar
            .filter(|_| line.qty_delta > Decimal::ZERO);
        let Some(unit_cost) = typed.or(stocked_at) else {
            return Err(Error::validation("unit cost required"));
        };
        priced.push((line, unit_cost));
    }

    let accounts = category_accounts::posting(tx)?;
    let mut increase = Decimal::ZERO;
    let mut posting = Vec::new();
    for (line, unit_cost) in priced {
        let note = format!("Adjustment {} qty {:+}", adjustment.reason, line.qty_delta);
        let reason = Reason::new(user_id, UnitCostAuditSource::Adjustment, &note);
        let place = Place::new(line.sku_id, location_id);
        if line.qty_delta > Decimal::ZERO {
            stock_movements::put_in(tx, place, line.qty_delta, Some(unit_cost), &reason)?;
            increase += cents(line.qty_delta * unit_cost);
            continue;
        }
        let taken = stock_movements::take_out(tx, place, -line.qty_delta, &reason)?;
        let amount = taken.total_zar()?;
        let category = line.category.as_deref();
        let expense = if adjustment.reason == StockAdjustmentReason::CountFix {
            accounts.count_var_code(category)
        } else {
            accounts.stock_adj_code(category)
        };
        posting.push(PostingLine::debit(expense, amount));
        posting.push(PostingLine::credit(CODE_INVENTORY, amount));
    }
    if increase > Decimal::ZERO {
        posting.push(PostingLine::debit(CODE_INVENTORY, increase));
        posting.push(PostingLine::credit(CODE_OPENING, increase));
    }
    let posting = collapse(&posting);
    if !posting.is_empty() {
        let memo = format!("Stock adjustment {}", adjustment.reason);
        let document = JournalDocumentType::StockAdjustment;
        ledger::post(tx, &Posting::new(document, id, &memo, &posting))?;
    }
    let now = tx.now();
    stock_adjustments::set_status(tx, id, StockAdjustmentStatus::Completed, now)?;
    get(tx, id)
}

pub fn cancel(tx: &mut Tx<'_>, id: Uuid) -> Result<StockAdjustmentResponse> {
    lock_draft(tx, id)?;
    let now = tx.now();
    stock_adjustments::set_status(tx, id, StockAdjustmentStatus::Cancelled, now)?;
    get(tx, id)
}
