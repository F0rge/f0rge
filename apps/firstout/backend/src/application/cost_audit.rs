//! The history of unit costs, and correcting one by hand.

use rust_decimal::Decimal;
use uuid::Uuid;

use crate::{
    domain::{
        cost_audit::{CostChange, UnitCostAuditResponse, UnitCostAuditSource},
        error::{Error, Result},
    },
    infrastructure::db::{Tx, cost_audit, location_stock},
};

/// Adds one entry to a SKU's cost history. Stock movements do this themselves; landing a
/// purchase order calls it.
pub fn record(tx: &mut Tx<'_>, change: &CostChange<'_>) -> Result<Uuid> {
    let now = tx.now();
    Ok(cost_audit::insert(tx, change, now)?)
}

pub fn list_for_sku(
    tx: &mut Tx<'_>,
    sku_id: Uuid,
    location_id: Option<Uuid>,
) -> Result<Vec<UnitCostAuditResponse>> {
    Ok(cost_audit::list_for_sku(tx, sku_id, location_id)?)
}

/// Replaces the average cost of the stock at one location.
pub fn correct_unit_cost(
    tx: &mut Tx<'_>,
    sku_id: Uuid,
    location_id: Uuid,
    unit_cost_zar: Decimal,
) -> Result<UnitCostAuditResponse> {
    if unit_cost_zar <= Decimal::ZERO {
        return Err(Error::validation("unit_cost_zar must be positive"));
    }
    let stock = location_stock::lock_for_movement(tx, sku_id, location_id)?
        .filter(|stock| stock.on_hand > Decimal::ZERO)
        .ok_or_else(|| Error::not_found("No on-hand stock at this location for the SKU"))?;
    let (user_id, now) = (tx.user_id()?, tx.now());
    location_stock::save(tx, &stock, stock.on_hand, Some(unit_cost_zar), now)?;
    let change = CostChange {
        sku_id,
        location_id: Some(location_id),
        order_line: None,
        old_cost_zar: stock.unit_cost_zar,
        new_cost_zar: unit_cost_zar,
        changed_by_user_id: user_id,
        source: UnitCostAuditSource::Correction,
        note: Some("Manual unit cost correction"),
    };
    let id = cost_audit::insert(tx, &change, now)?;
    let entry = list_for_sku(tx, sku_id, Some(location_id))?
        .into_iter()
        .find(|entry| entry.id == id)
        .ok_or_else(|| Error::internal("The cost history lost the entry just written"))?;
    // Python answers with the values it wrote, not with what the columns made of them.
    Ok(UnitCostAuditResponse {
        new_cost_zar: unit_cost_zar,
        created_at: now.to_string(),
        ..entry
    })
}
