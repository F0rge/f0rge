//! Counting a location's stock, and the lock a count puts on it.

use std::collections::HashMap;

use rust_decimal::Decimal;
use uuid::Uuid;

use super::stock_movements;
use crate::{
    domain::{
        cost_audit::UnitCostAuditSource,
        error::{Error, Found, Result},
        quantity::Quantity,
        skus::{Lifecycle, SkuFilter},
        stock_movements::{Place, Reason},
        stocktakes::{Stocktake, StocktakeLine, StocktakeStatus},
        text::strip,
    },
    infrastructure::db::{
        OnIntegrity, Tx, location_stock, locations, skus,
        stocktakes::{self, LineKey},
    },
};

fn location_locked() -> Error {
    Error::conflict("Location is locked for stocktake")
}

/// Call it before anything moves stock at a location: refuses while a count is under way,
/// and keeps a new one from starting until the transaction ends.
pub fn assert_location_unlocked(tx: &mut Tx<'_>, location_id: Uuid) -> Result<()> {
    hold_location(tx, location_id, false)
}

fn hold_location(tx: &mut Tx<'_>, location_id: Uuid, starting: bool) -> Result<()> {
    let team_id = tx.team_id()?;
    if !locations::lock_for_stocktake(tx, team_id, location_id, starting)? {
        return Err(Error::not_found("Location not found"));
    }
    if stocktakes::under_way_at(tx, location_id)? {
        return Err(location_locked());
    }
    Ok(())
}

pub fn list(
    tx: &mut Tx<'_>,
    include_lines: bool,
    status: Option<StocktakeStatus>,
    limit: Option<i64>,
) -> Result<Vec<Stocktake>> {
    Ok(stocktakes::list(tx, include_lines, status, limit)?)
}

pub fn get(tx: &mut Tx<'_>, id: Uuid) -> Result<Stocktake> {
    stocktakes::by_id(tx, id)?.found("Stocktake not found")
}

pub fn start(tx: &mut Tx<'_>, location_id: Uuid, category: Option<&str>) -> Result<Stocktake> {
    hold_location(tx, location_id, true)?;
    let team_id = tx.team_id()?;
    if locations::by_id(tx, team_id, location_id)?
        .found("Location not found")?
        .is_archived
    {
        return Err(Error::conflict("Cannot stocktake archived location"));
    }
    let category = category.map(strip).filter(|name| !name.is_empty());
    let filter = SkuFilter {
        category: category.map(str::to_owned),
        lifecycle: Lifecycle::All,
        ..SkuFilter::default()
    };
    let skus = skus::list_all(tx, team_id, &filter)?;
    let on_hand: HashMap<Uuid, Decimal> = location_stock::list_by_location(tx, location_id)?
        .into_iter()
        .map(|row| (row.sku_id, row.on_hand))
        .collect();
    // An archived SKU that is still on the shelf needs counting.
    let expected: Vec<(Uuid, Decimal)> = skus
        .into_iter()
        .map(|sku| {
            let expected = on_hand.get(&sku.id).copied().unwrap_or_default();
            (sku.id, sku.is_archived, expected)
        })
        .filter(|(_, is_archived, expected)| !is_archived || !expected.is_zero())
        .map(|(sku_id, _, expected)| (sku_id, expected))
        .collect();
    if category.is_some() && expected.is_empty() {
        return Err(Error::conflict("No SKUs in that category"));
    }
    let (user_id, now) = (tx.user_id()?, tx.now());
    let id = tx
        .unit_of_work(|tx| {
            let id = stocktakes::insert(tx, location_id, category, user_id, now)?;
            stocktakes::insert_lines(tx, id, &expected, now)?;
            Ok(id)
        })
        .on_integrity(location_locked)?;
    get(tx, id)
}

pub fn count_line(
    tx: &mut Tx<'_>,
    id: Uuid,
    line_id: Uuid,
    counted_qty: Option<Quantity>,
) -> Result<StocktakeLine> {
    lock_under_way(tx, id)?;
    let line = find_line(tx, id, LineKey::Id(line_id))?;
    if line.counted_qty == counted_qty {
        return Ok(line);
    }
    let now = tx.now();
    stocktakes::save_count(tx, line_id, counted_qty, now)?;
    find_line(tx, id, LineKey::Id(line_id))
}

pub fn find_by_barcode(tx: &mut Tx<'_>, id: Uuid, barcode: &str) -> Result<StocktakeLine> {
    if !stocktakes::exists(tx, id)? {
        return Err(not_found());
    }
    find_line(tx, id, LineKey::Barcode(barcode))
}

fn find_line(tx: &mut Tx<'_>, id: Uuid, key: LineKey<'_>) -> Result<StocktakeLine> {
    stocktakes::line_of(tx, id, key)?.found("Stocktake line not found")
}

/// Moves stock by what each counted line is off, and ends the count.
pub fn complete(tx: &mut Tx<'_>, id: Uuid) -> Result<Stocktake> {
    lock_under_way(tx, id)?;
    let stocktake = get(tx, id)?;
    let user_id = tx.user_id()?;
    for line in stocktake.lines {
        let Some(Quantity(delta)) = line.variance else {
            continue;
        };
        let note = format!("Stocktake qty {delta:+}");
        let reason = Reason::new(user_id, UnitCostAuditSource::Stocktake, &note);
        let place = Place::new(line.sku_id, stocktake.location_id);
        stock_movements::change_by(tx, place, delta, &reason)?;
    }
    finish(tx, id, StocktakeStatus::Completed)
}

pub fn cancel(tx: &mut Tx<'_>, id: Uuid) -> Result<Stocktake> {
    lock_under_way(tx, id)?;
    finish(tx, id, StocktakeStatus::Cancelled)
}

fn finish(tx: &mut Tx<'_>, id: Uuid, status: StocktakeStatus) -> Result<Stocktake> {
    let now = tx.now();
    stocktakes::finish(tx, id, status, now)?;
    get(tx, id)
}

/// Locks the count until the transaction ends, so it cannot end twice.
fn lock_under_way(tx: &mut Tx<'_>, id: Uuid) -> Result<()> {
    match stocktakes::lock(tx, id)? {
        None => Err(not_found()),
        Some(StocktakeStatus::InProgress) => Ok(()),
        Some(_) => Err(Error::conflict("Stocktake is not in progress")),
    }
}

fn not_found() -> Error {
    Error::not_found("Stocktake not found")
}
