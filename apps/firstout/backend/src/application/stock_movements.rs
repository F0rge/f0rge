//! The only way stock and its average cost change.
//!
//! Every function first locks the SKU at the location until the transaction ends. A
//! location's quantity is always the sum of its bins: both change in one movement. Lock the
//! location with `stocktakes::assert_location_unlocked` before moving several SKUs.

use rust_decimal::Decimal;
use uuid::Uuid;

use super::{cost_audit, location_bins};
use crate::{
    domain::{
        cost_audit::CostChange,
        error::{Error, Result},
        location_stock::{LocationStock, SkuStock},
        quantity::exact_quantity,
        stock_movements::{Place, Reason, StockCost, blended_cost, insufficient, take_from_bins},
    },
    infrastructure::db::{Tx, location_bins as bins, location_stock},
};

/// Puts `qty` on the shelf at `unit_cost_zar` and moves the location's average cost.
/// Python's `apply_incoming_qty`.
pub fn put_in(
    tx: &mut Tx<'_>,
    place: Place,
    qty: Decimal,
    unit_cost_zar: Option<Decimal>,
    reason: &Reason<'_>,
) -> Result<()> {
    let qty = exact_quantity(qty)?;
    if qty <= Decimal::ZERO {
        return Err(Error::validation("Incoming quantity must be positive"));
    }
    let stock = location_stock::lock_for_movement(tx, place.sku_id, place.location_id)?;
    add(tx, place, stock.as_ref(), qty, unit_cost_zar, reason)
}

/// Takes `qty` off the shelf and returns what it consumed, at the cost it had there.
/// Python's `apply_outgoing_qty`.
///
/// Book cost of goods from the result, never from a separate read of the average. Its
/// `unit_cost_zar` is `None` when the cost is unknown: refuse that where Python does.
pub fn take_out(
    tx: &mut Tx<'_>,
    place: Place,
    qty: Decimal,
    reason: &Reason<'_>,
) -> Result<StockCost> {
    let qty = exact_quantity(qty)?;
    if qty <= Decimal::ZERO {
        return Err(Error::validation("Outgoing quantity must be positive"));
    }
    let stock = location_stock::lock_for_movement(tx, place.sku_id, place.location_id)?;
    remove(tx, place, stock.as_ref(), qty, reason)
}

/// Adds or takes off a counted difference, at the location's own cost. Zero does nothing.
/// Python's `apply_qty_delta`.
pub fn change_by(tx: &mut Tx<'_>, place: Place, delta: Decimal, reason: &Reason<'_>) -> Result<()> {
    let delta = exact_quantity(delta)?;
    if delta.is_zero() {
        return Ok(());
    }
    let stock = location_stock::lock_for_movement(tx, place.sku_id, place.location_id)?;
    move_by(tx, place, stock.as_ref(), delta, None, reason)
}

/// Makes the quantity at the location exactly `qty`. An increase costs `unit_cost_zar`, or
/// what the location's stock costs when that is `None`.
pub fn set_on_hand(
    tx: &mut Tx<'_>,
    place: Place,
    qty: Decimal,
    unit_cost_zar: Option<Decimal>,
    reason: &Reason<'_>,
) -> Result<()> {
    let qty = exact_quantity(qty)?;
    if qty < Decimal::ZERO {
        return Err(Error::validation("On-hand quantity must be nonnegative"));
    }
    let stock = location_stock::lock_for_movement(tx, place.sku_id, place.location_id)?;
    let delta = qty - stock.as_ref().map_or(Decimal::ZERO, |stock| stock.on_hand);
    move_by(tx, place, stock.as_ref(), delta, unit_cost_zar, reason)
}

fn move_by(
    tx: &mut Tx<'_>,
    place: Place,
    stock: Option<&LocationStock>,
    delta: Decimal,
    unit_cost_zar: Option<Decimal>,
    reason: &Reason<'_>,
) -> Result<()> {
    if delta.is_zero() {
        return Ok(());
    }
    if delta < Decimal::ZERO {
        return remove(tx, place, stock, -delta, reason).map(|_| ());
    }
    let unit_cost = unit_cost_zar
        .or_else(|| stock.and_then(|stock| stock.unit_cost_zar))
        .ok_or_else(|| Error::validation("unit cost required to increase stock"))?;
    add(tx, place, stock, delta, Some(unit_cost), reason)
}

fn add(
    tx: &mut Tx<'_>,
    place: Place,
    stock: Option<&LocationStock>,
    qty: Decimal,
    unit_cost_zar: Option<Decimal>,
    reason: &Reason<'_>,
) -> Result<()> {
    let bin = location_bins::resolve_for_movement(tx, place.location_id, place.bin_id, true)?;
    let now = tx.now();
    match bins::stock_in_bin(tx, place.sku_id, bin.id)? {
        Some(held) => bins::save_stock(tx, held.id, exact_quantity(held.on_hand + qty)?, now)?,
        None => bins::insert_stock(tx, place.sku_id, bin.id, qty, now)?,
    }
    let on_hand = sum_of_bins(tx, place)?;
    let old_cost = stock.and_then(|stock| stock.unit_cost_zar);
    let cost = blended_cost(
        (stock.map_or(Decimal::ZERO, |stock| stock.on_hand), old_cost),
        (qty, unit_cost_zar),
        on_hand,
    );
    match stock {
        Some(stock) => location_stock::save(tx, stock, on_hand, cost, now)?,
        None => {
            let key = (place.sku_id, place.location_id);
            location_stock::insert(tx, key, on_hand, cost, now)?;
        }
    }
    audit(tx, place, old_cost, cost, reason)
}

fn remove(
    tx: &mut Tx<'_>,
    place: Place,
    stock: Option<&LocationStock>,
    qty: Decimal,
    reason: &Reason<'_>,
) -> Result<StockCost> {
    let stock = stock
        .filter(|stock| stock.on_hand >= qty)
        .ok_or_else(insufficient)?;
    let held = match place.bin_id {
        None => {
            let team_id = tx.team_id()?;
            bins::list_for_outgoing(tx, team_id, place.sku_id, place.location_id)?
        }
        Some(_) => {
            let bin =
                location_bins::resolve_for_movement(tx, place.location_id, place.bin_id, false)?;
            Vec::from_iter(bins::stock_in_bin(tx, place.sku_id, bin.id)?)
        }
    };
    let now = tx.now();
    for bin in take_from_bins(&held, qty)? {
        bins::save_stock(tx, bin.id, bin.on_hand, now)?;
    }
    let on_hand = sum_of_bins(tx, place)?;
    let cost = stock.unit_cost_zar;
    location_stock::save(tx, stock, on_hand, cost, now)?;
    audit(tx, place, cost, cost, reason)?;
    Ok(StockCost {
        qty,
        unit_cost_zar: cost,
    })
}

fn sum_of_bins(tx: &mut Tx<'_>, place: Place) -> Result<Decimal> {
    exact_quantity(bins::stock_at_location(
        tx,
        place.sku_id,
        place.location_id,
    )?)
}

/// Nothing to write without a person, or when the cost is not known.
fn audit(
    tx: &mut Tx<'_>,
    place: Place,
    old_cost_zar: Option<Decimal>,
    new_cost_zar: Option<Decimal>,
    reason: &Reason<'_>,
) -> Result<()> {
    let (true, Some(new_cost_zar), Some(user_id)) = (reason.audited, new_cost_zar, reason.user_id)
    else {
        return Ok(());
    };
    let change = CostChange {
        sku_id: place.sku_id,
        location_id: Some(place.location_id),
        order_line: reason.order_line,
        old_cost_zar,
        new_cost_zar,
        changed_by_user_id: user_id,
        source: reason.source,
        note: Some(reason.note),
    };
    cost_audit::record(tx, &change).map(|_| ())
}

/// More units ordered from a supplier: when a purchase order goes on the water.
pub fn add_on_order(tx: &mut Tx<'_>, sku_id: Uuid, qty: Decimal) -> Result<()> {
    let now = tx.now();
    match location_stock::on_order(tx, sku_id)? {
        Some(stock) => location_stock::save_on_order(tx, stock.id, stock.on_order + qty, now)?,
        None => location_stock::insert_on_order(tx, sku_id, qty, now)?,
    }
    Ok(())
}

/// Move ordered units into the destination, following the legacy receipt lock order.
pub fn receive_ordered(
    tx: &mut Tx<'_>,
    place: Place,
    qty: Decimal,
    unit_cost_zar: Option<Decimal>,
    reason: &Reason<'_>,
) -> Result<()> {
    let stock = sufficient_on_order(tx, place.sku_id, qty)?;
    let cost =
        unit_cost_zar.ok_or_else(|| Error::internal("Missing cost on a landed order line"))?;
    let qty = exact_quantity(qty)?;
    if qty <= Decimal::ZERO {
        return Err(Error::validation("Incoming quantity must be positive"));
    }

    // Python takes the advisory lock before its ORM flush writes the staged decrement.
    location_stock::lock_movement_key(tx, place.sku_id, place.location_id)?;
    let now = tx.now();
    location_stock::save_on_order(tx, stock.id, stock.on_order - qty, now)?;
    let balance = location_stock::balance_for_update(tx, place.sku_id, place.location_id)?;
    add(tx, place, balance.as_ref(), qty, Some(cost), reason)
}

/// Decrement the supplier-order counter without receiving anything into a location.
pub fn take_on_order(tx: &mut Tx<'_>, sku_id: Uuid, qty: Decimal) -> Result<()> {
    let stock = sufficient_on_order(tx, sku_id, qty)?;
    let now = tx.now();
    Ok(location_stock::save_on_order(
        tx,
        stock.id,
        stock.on_order - qty,
        now,
    )?)
}

fn sufficient_on_order(tx: &mut Tx<'_>, sku_id: Uuid, qty: Decimal) -> Result<SkuStock> {
    let stock = location_stock::on_order(tx, sku_id)?
        .ok_or_else(|| Error::conflict("SKU stock record not found"))?;
    if stock.on_order < qty {
        return Err(Error::conflict("On-order quantity insufficient"));
    }
    Ok(stock)
}
