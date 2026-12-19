//! `stock_reservations`. A trigger records every change in `stock_reservation_changes`, so
//! write only rows that differ.

use std::collections::HashMap;

use diesel::{dsl::sum, pg::Pg, prelude::*, sql_types::Bool};
use rust_decimal::Decimal;
use uuid::Uuid;

use super::{
    functions::pg_advisory_xact_lock,
    rows::row,
    schema::{location_stock, locations, stock_reservations},
};
use crate::domain::{
    stock_reservations::{
        BlockingReservation, Holder, HolderKind, SELLABLE_TYPES, StockReservation, sku_lock_key,
    },
    time::UtcTimestamp,
};

row! {
    struct ReservationRow in stock_reservations for StockReservation {
        id: Uuid,
        sku_id: Uuid,
        qty: i32,
        location_id: Uuid,
        expires_at: Option<UtcTimestamp>,
    }
}

type Condition = Box<dyn BoxableExpression<stock_reservations::table, Pg, SqlType = Bool>>;

/// Live reservations of this business that `except` does not hold.
fn live(team_id: Uuid, now: UtcTimestamp, except: Option<Holder>) -> Condition {
    let live = stock_reservations::team_id.eq(team_id).and(
        stock_reservations::expires_at
            .is_null()
            .or(stock_reservations::expires_at.assume_not_null().gt(now)),
    );
    match except {
        None => Box::new(live),
        Some(holder) => Box::new(
            live.and(
                stock_reservations::holder_kind
                    .ne(holder.kind)
                    .or(stock_reservations::holder_id.ne(holder.id)),
            ),
        ),
    }
}

/// Serialises everyone who reserves this SKU until the transaction ends.
pub fn lock_sku(conn: &mut PgConnection, team_id: Uuid, sku_id: Uuid) -> QueryResult<()> {
    diesel::select(pg_advisory_xact_lock(sku_lock_key(team_id, sku_id)))
        .execute(conn)
        .map(|_| ())
}

/// Stock at the active locations the company sells from. A SKU without any is not in the map.
/// Python's `positive_only` is the same sum: the database refuses a quantity below zero.
pub fn company_on_hand(
    conn: &mut PgConnection,
    team_id: Uuid,
    sku_ids: &[Uuid],
) -> QueryResult<HashMap<Uuid, Decimal>> {
    let rows: Vec<(Uuid, Option<Decimal>)> = location_stock::table
        .inner_join(locations::table.on(locations::id.eq(location_stock::location_id)))
        .group_by(location_stock::sku_id)
        .filter(location_stock::team_id.eq(team_id))
        .filter(location_stock::sku_id.eq_any(sku_ids))
        .filter(locations::is_archived.eq(false))
        .filter(locations::type_.eq_any(SELLABLE_TYPES))
        .select((location_stock::sku_id, sum(location_stock::on_hand)))
        .load(conn)?;
    Ok(rows
        .into_iter()
        .map(|(sku_id, total)| (sku_id, total.unwrap_or_default()))
        .collect())
}

/// Live reserved units per SKU that `except` does not hold; every SKU for `None`.
pub fn reserved_by_others(
    conn: &mut PgConnection,
    team_id: Uuid,
    now: UtcTimestamp,
    except: Option<Holder>,
    sku_ids: Option<&[Uuid]>,
) -> QueryResult<HashMap<Uuid, i64>> {
    let mut query = stock_reservations::table
        .group_by(stock_reservations::sku_id)
        .filter(live(team_id, now, except))
        .select((stock_reservations::sku_id, sum(stock_reservations::qty)))
        .into_boxed();
    if let Some(ids) = sku_ids {
        query = query.filter(stock_reservations::sku_id.eq_any(ids));
    }
    let rows: Vec<(Uuid, Option<i64>)> = query.load(conn)?;
    Ok(rows
        .into_iter()
        .map(|(sku_id, total)| (sku_id, total.unwrap_or_default()))
        .collect())
}

/// Per SKU the reservation of another holder that frees soonest. One without an end is last.
pub fn blocking(
    conn: &mut PgConnection,
    team_id: Uuid,
    now: UtcTimestamp,
    except: Option<Holder>,
    sku_ids: Option<&[Uuid]>,
) -> QueryResult<HashMap<Uuid, BlockingReservation>> {
    type Row = (Uuid, Uuid, String, HolderKind, Option<UtcTimestamp>);
    let mut reservations = stock_reservations::table
        .filter(live(team_id, now, except))
        .select(stock_reservations::id)
        .into_boxed();
    if let Some(ids) = sku_ids {
        reservations = reservations.filter(stock_reservations::sku_id.eq_any(ids));
    }
    let rows: Vec<Row> = stock_reservations::table
        .inner_join(locations::table.on(locations::id.eq(stock_reservations::location_id)))
        .filter(stock_reservations::id.eq_any(reservations))
        .distinct_on(stock_reservations::sku_id)
        .order((
            stock_reservations::sku_id,
            stock_reservations::expires_at.asc().nulls_last(),
        ))
        .select((
            stock_reservations::sku_id,
            stock_reservations::location_id,
            locations::name,
            stock_reservations::holder_kind,
            stock_reservations::expires_at,
        ))
        .load(conn)?;
    Ok(rows
        .into_iter()
        .map(
            |(sku_id, location_id, location_name, holder_kind, expires_at)| {
                let blocking = BlockingReservation {
                    location_id,
                    location_name,
                    holder_kind,
                    expires_at,
                };
                (sku_id, blocking)
            },
        )
        .collect())
}

/// What a holder has reserved, by SKU, also when it has expired.
pub fn held_by(
    conn: &mut PgConnection,
    team_id: Uuid,
    holder: Holder,
) -> QueryResult<HashMap<Uuid, StockReservation>> {
    let rows = stock_reservations::table
        .filter(stock_reservations::team_id.eq(team_id))
        .filter(stock_reservations::holder_kind.eq(holder.kind))
        .filter(stock_reservations::holder_id.eq(holder.id))
        .select(ReservationRow::as_select())
        .load(conn)?;
    Ok(rows
        .into_iter()
        .map(|row| (row.sku_id, row.into()))
        .collect())
}

pub fn insert(
    conn: &mut PgConnection,
    holder: Holder,
    location_id: Uuid,
    (sku_id, qty): (Uuid, i32),
    expires_at: Option<UtcTimestamp>,
) -> QueryResult<()> {
    diesel::insert_into(stock_reservations::table)
        .values((
            stock_reservations::id.eq(Uuid::new_v4()),
            stock_reservations::sku_id.eq(sku_id),
            stock_reservations::qty.eq(qty),
            stock_reservations::holder_kind.eq(holder.kind),
            stock_reservations::holder_id.eq(holder.id),
            stock_reservations::location_id.eq(location_id),
            stock_reservations::expires_at.eq(expires_at),
        ))
        .execute(conn)
        .map(|_| ())
}

/// Writes what differs from `before`, or nothing.
pub fn save(
    conn: &mut PgConnection,
    before: &StockReservation,
    qty: i32,
    expires_at: Option<UtcTimestamp>,
) -> QueryResult<()> {
    if (before.qty, before.expires_at) == (qty, expires_at) {
        return Ok(());
    }
    diesel::update(stock_reservations::table.find(before.id))
        .set((
            (before.qty != qty).then(|| stock_reservations::qty.eq(qty)),
            (before.expires_at != expires_at)
                .then(|| stock_reservations::expires_at.eq(expires_at)),
        ))
        .execute(conn)
        .map(|_| ())
}

pub fn delete(conn: &mut PgConnection, ids: &[Uuid]) -> QueryResult<()> {
    if ids.is_empty() {
        return Ok(());
    }
    diesel::delete(stock_reservations::table.filter(stock_reservations::id.eq_any(ids)))
        .execute(conn)
        .map(|_| ())
}

pub fn delete_expired(
    conn: &mut PgConnection,
    team_id: Uuid,
    now: UtcTimestamp,
) -> QueryResult<()> {
    let expired = stock_reservations::table
        .filter(stock_reservations::team_id.eq(team_id))
        .filter(stock_reservations::expires_at.le(now));
    diesel::delete(expired).execute(conn).map(|_| ())
}

/// Gives every reservation of one holder to another, in place.
pub fn reassign(
    conn: &mut PgConnection,
    team_id: Uuid,
    source: Holder,
    target: Holder,
    expires_at: Option<UtcTimestamp>,
) -> QueryResult<()> {
    let held = stock_reservations::table
        .filter(stock_reservations::team_id.eq(team_id))
        .filter(stock_reservations::holder_kind.eq(source.kind))
        .filter(stock_reservations::holder_id.eq(source.id));
    diesel::update(held)
        .set((
            stock_reservations::holder_kind.eq(target.kind),
            stock_reservations::holder_id.eq(target.id),
            stock_reservations::expires_at.eq(expires_at),
        ))
        .execute(conn)
        .map(|_| ())
}

pub fn release(
    conn: &mut PgConnection,
    team_id: Uuid,
    kind: HolderKind,
    holder_ids: &[Uuid],
) -> QueryResult<()> {
    let held = stock_reservations::table
        .filter(stock_reservations::team_id.eq(team_id))
        .filter(stock_reservations::holder_kind.eq(kind))
        .filter(stock_reservations::holder_id.eq_any(holder_ids));
    diesel::delete(held).execute(conn).map(|_| ())
}
