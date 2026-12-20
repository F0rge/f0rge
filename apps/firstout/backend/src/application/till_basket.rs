//! Change basket contents and its company-wide reservations in the same transaction.

use std::collections::HashMap;

use uuid::Uuid;

use super::{held_sales, stock_availability};
use crate::{
    domain::{
        error::{Error, Found, Result},
        stock_reservations::{Holder, TillReservation},
        till_basket::{BasketExpired, BasketRow, Cart, TillBasket, shop_clock},
        time::UtcTimestamp,
    },
    infrastructure::db::{
        Tx,
        till_basket::{self as db, OwnedAt},
    },
};

pub fn now(tx: &Tx<'_>) -> UtcTimestamp {
    UtcTimestamp(tx.now().and_utc())
}

pub fn get_or_create(tx: &mut Tx<'_>, location: Uuid) -> Result<TillBasket> {
    held_sales::active_showroom(tx, location, false)?;
    let (team, user) = (tx.team_id()?, tx.user_id()?);
    db::ensure(tx, team, user, location)?;
    let mut row =
        db::owned(tx, team, user, OwnedAt::Location(location), true)?.found("Basket not found")?;
    if let Some(lapsed) = row.due(now(tx)) {
        expire(tx, &mut row, lapsed)?;
    }
    Ok(row.response())
}

pub fn reservations(tx: &mut Tx<'_>, location: Uuid) -> Result<Vec<TillReservation>> {
    held_sales::active_showroom(tx, location, false)?;
    let (team, user) = (tx.team_id()?, tx.user_id()?);
    let own = db::owned(tx, team, user, OwnedAt::Location(location), false)?;
    stock_availability::others_at_till(tx, now(tx), own.map(|row| row.id))
}

pub fn owned(tx: &mut Tx<'_>, id: Uuid, lock: bool) -> Result<BasketRow> {
    let (team, user) = (tx.team_id()?, tx.user_id()?);
    db::owned(tx, team, user, OwnedAt::Id(id), lock)?.found("Basket not found")
}

pub fn at_showroom(tx: &mut Tx<'_>, id: Uuid, location: Uuid) -> Result<BasketRow> {
    let row = owned(tx, id, true)?;
    if row.location_id != location {
        return Err(Error::validation(
            "The basket belongs to a different showroom",
        ));
    }
    Ok(row)
}

pub fn lock_live(
    tx: &mut Tx<'_>,
    id: Uuid,
    location: Uuid,
    started: UtcTimestamp,
) -> Result<BasketRow> {
    let row = at_showroom(tx, id, location)?;
    if let Some(expires_at) = row.due(started) {
        return Err(Error::internal(BasketExpired { id, expires_at }));
    }
    Ok(row)
}

/// Handles only the typed expiry signal after the caller has rolled back its own writes.
pub fn after_rollback<T>(tx: &mut Tx<'_>, result: Result<T>) -> Result<T> {
    if let Err(Error::Internal(cause)) = &result
        && let Some(expired) = cause.downcast_ref::<BasketExpired>()
    {
        let mut row = owned(tx, expired.id, true)?;
        if !row.contents.lines.is_empty() && row.expires_at == Some(expired.expires_at) {
            let refusal = expire_and_describe(tx, &mut row, expired.expires_at)?;
            tx.checkpoint()?;
            return Err(refusal);
        }
        return Err(row.changed());
    }
    result
}

pub fn replace(
    tx: &mut Tx<'_>,
    id: Uuid,
    version: i32,
    operation: Uuid,
    mut cart: Cart,
) -> Result<TillBasket> {
    let mut row = owned(tx, id, true)?;
    let at = now(tx);
    if let Some(lapsed) = row.due(at) {
        let refusal = expire_and_describe(tx, &mut row, lapsed)?;
        tx.checkpoint()?;
        return Err(refusal);
    }
    if row.last_operation_id == Some(operation) {
        return Ok(row.response());
    }
    if row.version != version {
        return Err(row.conflict(
            "basket_version_conflict",
            "The basket changed. Reload it before editing.",
        ));
    }
    prune(tx, at)?;
    held_sales::active_showroom(tx, row.location_id, true)?;
    held_sales::validate_cart(tx, &cart)?;
    let kept = row.contents.kept_quantities();
    for line in &mut cart.lines {
        line.kept_qty = kept.get(&line.line.sku_id).copied();
    }
    set_contents(tx, &mut row, cart, Some(operation))?;
    Ok(row.response())
}

pub fn prune(tx: &mut Tx<'_>, at: UtcTimestamp) -> Result<()> {
    stock_availability::prune(tx, at)?;
    held_sales::prune_expired(tx, at)?;
    let team = tx.team_id()?;
    Ok(db::empty_expired(tx, team, at)?)
}

pub fn set_contents(
    tx: &mut Tx<'_>,
    row: &mut BasketRow,
    cart: Cart,
    operation: Option<Uuid>,
) -> Result<()> {
    let at = now(tx);
    let team = tx.team_id()?;
    let expires = if cart.lines.is_empty() {
        None
    } else {
        Some(UtcTimestamp(at.0 + stock_availability::hold_time(tx)?))
    };
    let mut wanted = HashMap::new();
    for stored in &cart.lines {
        *wanted.entry(stored.line.sku_id).or_insert(0) += stored.line.qty;
    }
    if !wanted.is_empty() {
        let ids: Vec<_> = wanted.keys().copied().collect();
        for id in db::reservation_exempt(tx, team, &ids)? {
            wanted.remove(&id);
        }
    }
    stock_availability::reserve(
        tx,
        Holder::basket(row.id),
        row.location_id,
        &wanted,
        expires,
        at,
    )?
    .map_err(|blocked| row.stock_conflict(blocked))?;
    row.contents = cart;
    row.last_operation_id = operation;
    row.version += 1;
    row.updated_at = at;
    row.expires_at = expires;
    row.expired_at = None;
    Ok(db::save(tx, team, row)?)
}

fn expire(tx: &mut Tx<'_>, row: &mut BasketRow, lapsed: UtcTimestamp) -> Result<()> {
    set_contents(tx, row, Cart::default(), None)?;
    row.expired_at = Some(lapsed);
    let team = tx.team_id()?;
    Ok(db::save(tx, team, row)?)
}

fn expire_and_describe(
    tx: &mut Tx<'_>,
    row: &mut BasketRow,
    lapsed: UtcTimestamp,
) -> Result<Error> {
    expire(tx, row, lapsed)?;
    Ok(row.conflict(
        "basket_expired",
        format!(
            "This sale expired at {}. Add the items again.",
            shop_clock(lapsed)
        ),
    ))
}
