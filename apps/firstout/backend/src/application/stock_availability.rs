//! What the company can still sell, and reserving it.

use std::collections::HashMap;

use chrono::TimeDelta;
use rust_decimal::Decimal;
use uuid::Uuid;

use super::team_settings;
use crate::{
    domain::{
        error::Result,
        stock_reservations::{
            Holder, HolderKind, StockUnavailable, TillReservation, raised, whole_available,
        },
        team_settings::DEFAULT_TILL_HOLD_HOURS,
        time::UtcTimestamp,
    },
    infrastructure::db::{Tx, stock_reservations},
};

/// Units nobody but `except` claims, per SKU asked for. May be below zero: show zero then.
pub fn company_available(
    tx: &mut Tx<'_>,
    sku_ids: &[Uuid],
    now: UtcTimestamp,
    except: Option<Holder>,
) -> Result<HashMap<Uuid, Decimal>> {
    let team_id = tx.team_id()?;
    let on_hand = stock_reservations::company_on_hand(tx, team_id, sku_ids)?;
    let others = stock_reservations::reserved_by_others(tx, team_id, now, except, Some(sku_ids))?;
    let available = |sku_id: &Uuid| {
        on_hand.get(sku_id).copied().unwrap_or_default()
            - Decimal::from(others.get(sku_id).copied().unwrap_or_default())
    };
    Ok(sku_ids.iter().map(|id| (*id, available(id))).collect())
}

/// Makes the holder's reservations exactly `wanted` (SKU to quantity).
///
/// Units added are checked first, under one lock per SKU taken in order. When one is not
/// available the inner `Err` says which, and nothing was written. Lowering never fails.
pub fn reserve(
    tx: &mut Tx<'_>,
    holder: Holder,
    location_id: Uuid,
    wanted: &HashMap<Uuid, i32>,
    expires_at: Option<UtcTimestamp>,
    now: UtcTimestamp,
) -> Result<Result<(), StockUnavailable>> {
    let team_id = tx.team_id()?;
    let existing = stock_reservations::held_by(tx, team_id, holder)?;
    let raised = raised(wanted, &existing);
    for sku_id in &raised {
        stock_reservations::lock_sku(tx, team_id, *sku_id)?;
    }
    if !raised.is_empty() {
        let available = company_available(tx, &raised, now, Some(holder))?;
        for sku_id in raised {
            if available[&sku_id] < Decimal::from(wanted[&sku_id]) {
                let mut blocking =
                    stock_reservations::blocking(tx, team_id, now, Some(holder), Some(&[sku_id]))?;
                return Ok(Err(StockUnavailable {
                    sku_id,
                    available: whole_available(available[&sku_id]),
                    blocking: blocking.remove(&sku_id),
                }));
            }
        }
    }
    let dropped: Vec<Uuid> = existing
        .values()
        .filter(|row| !wanted.contains_key(&row.sku_id))
        .map(|row| row.id)
        .collect();
    stock_reservations::delete(tx, &dropped)?;
    for (&sku_id, &qty) in wanted {
        match existing.get(&sku_id) {
            Some(row) => stock_reservations::save(tx, row, qty, expires_at)?,
            None => stock_reservations::insert(tx, holder, location_id, (sku_id, qty), expires_at)?,
        }
    }
    Ok(Ok(()))
}

/// What everyone but this basket has reserved, for the till.
pub fn others_at_till(
    tx: &mut Tx<'_>,
    now: UtcTimestamp,
    own_basket_id: Option<Uuid>,
) -> Result<Vec<TillReservation>> {
    let team_id = tx.team_id()?;
    let except = own_basket_id.map(Holder::basket);
    let reserved = stock_reservations::reserved_by_others(tx, team_id, now, except, None)?;
    let mut blocking = stock_reservations::blocking(tx, team_id, now, except, None)?;
    Ok(reserved
        .into_iter()
        .map(|(sku_id, reserved_by_others)| TillReservation {
            sku_id,
            reserved_by_others,
            blocking: blocking.remove(&sku_id),
        })
        .collect())
}

/// How long a basket or a held sale keeps its units.
pub fn hold_time(tx: &mut Tx<'_>) -> Result<TimeDelta> {
    let hours = team_settings::find(tx)?
        .map(|settings| settings.till_hold_hours)
        .filter(|hours| *hours != 0)
        .unwrap_or(DEFAULT_TILL_HOLD_HOURS);
    Ok(TimeDelta::hours(hours.into()))
}

/// Hands all of one holder's reservations to another without ever freeing them. The target's
/// own are replaced. `false`, and no change, when the source holds none.
pub fn hand_over(
    tx: &mut Tx<'_>,
    source: Holder,
    target: Holder,
    expires_at: Option<UtcTimestamp>,
) -> Result<bool> {
    let team_id = tx.team_id()?;
    if stock_reservations::held_by(tx, team_id, source)?.is_empty() {
        return Ok(false);
    }
    stock_reservations::release(tx, team_id, target.kind, &[target.id])?;
    stock_reservations::reassign(tx, team_id, source, target, expires_at)?;
    Ok(true)
}

pub fn release(tx: &mut Tx<'_>, kind: HolderKind, holder_ids: &[Uuid]) -> Result<()> {
    if holder_ids.is_empty() {
        return Ok(());
    }
    let team_id = tx.team_id()?;
    Ok(stock_reservations::release(tx, team_id, kind, holder_ids)?)
}

/// Deletes every expired reservation of the business.
pub fn prune(tx: &mut Tx<'_>, now: UtcTimestamp) -> Result<()> {
    let team_id = tx.team_id()?;
    Ok(stock_reservations::delete_expired(tx, team_id, now)?)
}
