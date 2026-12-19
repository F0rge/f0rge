//! Moves a virtual kit's components and preserves their sale cost.

use std::collections::HashMap;

use rust_decimal::Decimal;
use uuid::Uuid;

use super::{stock_movements, stocktakes};
use crate::{
    domain::{
        error::{Error, Result},
        sale_kit_stock::{
            DocumentKitPick, DocumentPickSource, KitPick, StockWithdrawal, withdrawals,
        },
        sku_bom::whole_component_qty,
        stock_movements::{Place, Reason},
        tax_invoices::{KitComponentWithdrawal, KitFulfillment},
    },
    infrastructure::db::{
        Tx, location_stock, locations, sale_kit_stock as db, sku_bom, tax_invoices,
    },
};

pub fn requirements(tx: &mut Tx<'_>, sku_id: Uuid, qty: i32) -> Result<Vec<(Uuid, i32)>> {
    sku_bom::list_by_parent(tx, sku_id)?
        .into_iter()
        .map(|line| Ok((line.component_sku_id, whole_component_qty(line.qty.0, qty)?)))
        .collect()
}

/// Checks the transfers, completeness, location and stocktake lock before a pick is sold.
pub fn plan_pick_withdrawals(tx: &mut Tx<'_>, pick: &KitPick) -> Result<Vec<StockWithdrawal>> {
    let transfers = db::list_by_pick_id(tx, pick.id, false)?;
    let withdrawals = withdrawals(pick, &transfers)?;
    let location_id = withdrawals[0].location_id;
    stocktakes::assert_location_unlocked(tx, location_id)?;
    let team = tx.team_id()?;
    if locations::by_id(tx, team, location_id)?.is_none_or(|location| location.is_archived) {
        return Err(Error::conflict(format!(
            "Pick {} uses an archived location",
            pick.number
        )));
    }
    Ok(withdrawals)
}

/// Locks applicable picks and returns one staging/withdrawal plan per document line key.
pub fn document_picks(
    tx: &mut Tx<'_>,
    source: DocumentPickSource,
    id: Uuid,
    lines: &HashMap<Uuid, (Uuid, i32)>,
) -> Result<HashMap<Uuid, DocumentKitPick>> {
    document_picks_for_totals(tx, source, id, lines)
}

pub(super) fn document_picks_for_totals<Q: Copy + Into<i64>>(
    tx: &mut Tx<'_>,
    source: DocumentPickSource,
    id: Uuid,
    lines: &HashMap<Uuid, (Uuid, Q)>,
) -> Result<HashMap<Uuid, DocumentKitPick>> {
    if lines.is_empty() {
        return Ok(HashMap::new());
    }
    let keys: Vec<_> = lines.keys().copied().collect();
    let mut plans = HashMap::new();
    for pick in db::lock_document_kit_picks(tx, source, id, &keys)? {
        let key = match source {
            DocumentPickSource::Layby => pick.kit_sku_id,
            DocumentPickSource::SalesOrder => pick.sales_order_line_id,
        }
        .ok_or_else(|| Error::internal("document pick key is missing"))?;
        let (sku, qty) = lines[&key];
        if plans.contains_key(&key) {
            return Err(Error::conflict(
                "More than one active pick covers the same kit",
            ));
        }
        let kit_qty = pick
            .kit_qty
            .filter(|picked| {
                pick.invoice_id.is_none()
                    && pick.kit_sku_id == Some(sku)
                    && i64::from(*picked) == qty.into()
            })
            .ok_or_else(|| {
                Error::conflict(format!(
                    "Pick {} does not match the outstanding kit quantity",
                    pick.number
                ))
            })?;
        let withdrawals = plan_pick_withdrawals(tx, &pick)?;
        plans.insert(
            key,
            DocumentKitPick {
                pick_id: pick.id,
                pick_number: pick.number,
                location_id: withdrawals[0].location_id,
                withdrawals,
                kit_qty,
            },
        );
    }
    Ok(plans)
}

/// Holds successful availability and cost checks under the same row locks as the withdrawal.
pub fn can_hold(tx: &mut Tx<'_>, requirements: &[(Uuid, i32)], location: Uuid) -> Result<bool> {
    let mut requirements = requirements.to_vec();
    requirements.sort_unstable();
    for (sku, qty) in requirements {
        let stock = location_stock::lock_for_movement(tx, sku, location)?;
        if !stock.is_some_and(|stock| {
            stock.unit_cost_zar.is_some() && stock.on_hand >= Decimal::from(qty)
        }) {
            return Ok(false);
        }
    }
    Ok(true)
}

pub fn take(
    tx: &mut Tx<'_>,
    requirements: &[(Uuid, i32)],
    location: Uuid,
    reason: &Reason<'_>,
) -> Result<Vec<KitComponentWithdrawal>> {
    let mut requirements = requirements.to_vec();
    requirements.sort_unstable();
    requirements
        .into_iter()
        .map(|(sku, qty)| {
            let taken = stock_movements::take_out(
                tx,
                Place::new(sku, location),
                Decimal::from(qty),
                reason,
            )?;
            let cost = taken.unit_cost_zar.ok_or_else(|| {
                Error::conflict("Kit component has no unit cost at the issue location")
            })?;
            Ok(KitComponentWithdrawal {
                sku_id: sku,
                location_id: location,
                qty,
                unit_cost_zar: cost,
                total_zar: taken.total_zar()?,
            })
        })
        .collect()
}

pub fn release(
    tx: &mut Tx<'_>,
    components: &[KitComponentWithdrawal],
    reason: &Reason<'_>,
) -> Result<()> {
    for component in components {
        stock_movements::put_in(
            tx,
            Place::new(component.sku_id, component.location_id),
            Decimal::from(component.qty),
            Some(component.unit_cost_zar),
            reason,
        )?;
    }
    Ok(())
}

/// Records fulfilment and computes the exact COGS from its component withdrawals.
pub fn invoice_fulfillment(
    tx: &mut Tx<'_>,
    invoice_line_id: Uuid,
    components: Vec<KitComponentWithdrawal>,
    cogs_account_code: &str,
    pick_id: Option<Uuid>,
) -> Result<Decimal> {
    let total = components.iter().map(|part| part.total_zar).sum();
    let fulfillment = KitFulfillment {
        pick_id,
        cogs_account_code: cogs_account_code.to_owned(),
        components,
    };
    tax_invoices::set_line_kit(tx, invoice_line_id, &fulfillment)?;
    Ok(total)
}
