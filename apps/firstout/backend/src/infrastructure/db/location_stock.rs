//! `location_stock` and `sku_stock`. Changing a quantity or a cost goes through
//! `application::stock_movements`.

use std::collections::HashMap;

use diesel::{
    dsl::{auto_type, sum},
    prelude::*,
};
use rust_decimal::Decimal;
use uuid::Uuid;

use super::{
    functions::{hashtextextended, pg_advisory_xact_lock},
    rows::row,
    schema::{location_stock, locations, sku_stock},
};
use crate::domain::{
    location_stock::{LocationStock, SkuStock, StockAtLocation, StockLevel},
    time::Timestamp,
};

row! {
    struct StockRow in location_stock for LocationStock {
        id: Uuid,
        sku_id: Uuid,
        location_id: Uuid,
        on_hand: Decimal,
        unit_cost_zar: Option<Decimal>,
        created_at: Timestamp,
        updated_at: Timestamp,
    }
}

row! {
    struct SkuStockRow in sku_stock for SkuStock {
        id: Uuid,
        sku_id: Uuid,
        on_order: Decimal,
    }
}

/// Rows by SKU ID.
pub type PerSku<T> = HashMap<Uuid, Vec<T>>;

/// Stock rows beside their location.
#[auto_type]
fn placed_stock() -> _ {
    location_stock::table
        .inner_join(locations::table.on(locations::id.eq(location_stock::location_id)))
}

type Placed = (StockRow, String, bool);

fn placed((stock, location_name, location_is_archived): Placed) -> StockAtLocation {
    StockAtLocation {
        stock: stock.into(),
        location_name,
        location_is_archived,
    }
}

pub fn by_sku_and_location(
    conn: &mut PgConnection,
    sku_id: Uuid,
    location_id: Uuid,
) -> QueryResult<Option<LocationStock>> {
    let found = location_stock::table
        .filter(location_stock::sku_id.eq(sku_id))
        .filter(location_stock::location_id.eq(location_id))
        .select(StockRow::as_select())
        .first(conn)
        .optional()?;
    Ok(found.map(LocationStock::from))
}

/// Serialises every change to one SKU at one location: the row, its bins and its cost. The
/// first receipt has no row to lock, so an advisory lock comes first. Returns the row as it
/// is now.
pub fn lock_for_movement(
    conn: &mut PgConnection,
    sku_id: Uuid,
    location_id: Uuid,
) -> QueryResult<Option<LocationStock>> {
    lock_movement_key(conn, sku_id, location_id)?;
    balance_for_update(conn, sku_id, location_id)
}

pub fn lock_movement_key(
    conn: &mut PgConnection,
    sku_id: Uuid,
    location_id: Uuid,
) -> QueryResult<()> {
    let key = format!("firstout:stock:{location_id}:{sku_id}");
    diesel::select(pg_advisory_xact_lock(hashtextextended(key, 0))).execute(conn)?;
    Ok(())
}

/// Read the balance after acquiring the advisory key for this movement.
pub fn balance_for_update(
    conn: &mut PgConnection,
    sku_id: Uuid,
    location_id: Uuid,
) -> QueryResult<Option<LocationStock>> {
    let found = location_stock::table
        .filter(location_stock::sku_id.eq(sku_id))
        .filter(location_stock::location_id.eq(location_id))
        .select(StockRow::as_select())
        .for_update()
        .first(conn)
        .optional()?;
    Ok(found.map(LocationStock::from))
}

pub fn list_by_location(
    conn: &mut PgConnection,
    location_id: Uuid,
) -> QueryResult<Vec<LocationStock>> {
    let rows = location_stock::table
        .filter(location_stock::location_id.eq(location_id))
        .select(StockRow::as_select())
        .load(conn)?;
    Ok(rows.into_iter().map(LocationStock::from).collect())
}

/// Where a SKU is in stock. No order.
pub fn list_by_sku(conn: &mut PgConnection, sku_id: Uuid) -> QueryResult<Vec<StockAtLocation>> {
    let rows: Vec<Placed> = placed_stock()
        .filter(location_stock::sku_id.eq(sku_id))
        .filter(location_stock::on_hand.gt(Decimal::ZERO))
        .select((
            StockRow::as_select(),
            locations::name,
            locations::is_archived,
        ))
        .load(conn)?;
    Ok(rows.into_iter().map(placed).collect())
}

/// Every row above zero, with its location. No order.
pub fn list_with_on_hand(conn: &mut PgConnection) -> QueryResult<Vec<StockAtLocation>> {
    let rows: Vec<Placed> = placed_stock()
        .filter(location_stock::on_hand.gt(Decimal::ZERO))
        .select((
            StockRow::as_select(),
            locations::name,
            locations::is_archived,
        ))
        .load(conn)?;
    Ok(rows.into_iter().map(placed).collect())
}

/// Rows of these SKUs at every location, also empty ones.
pub fn list_for_skus(
    conn: &mut PgConnection,
    sku_ids: &[Uuid],
) -> QueryResult<Vec<StockAtLocation>> {
    if sku_ids.is_empty() {
        return Ok(Vec::new());
    }
    let rows: Vec<Placed> = placed_stock()
        .filter(location_stock::sku_id.eq_any(sku_ids))
        .select((
            StockRow::as_select(),
            locations::name,
            locations::is_archived,
        ))
        .load(conn)?;
    Ok(rows.into_iter().map(placed).collect())
}

/// Every row above zero, a SKU's rows together, its locations by name in code point order.
pub fn list_levels(
    conn: &mut PgConnection,
    team_id: Uuid,
    sku_id: Option<Uuid>,
) -> QueryResult<Vec<StockLevel>> {
    let mut query = placed_stock()
        .filter(location_stock::team_id.eq(team_id))
        .filter(location_stock::on_hand.gt(Decimal::ZERO))
        .select((
            location_stock::sku_id,
            location_stock::location_id,
            locations::name,
            location_stock::on_hand,
            location_stock::unit_cost_zar,
        ))
        .into_boxed();
    if let Some(sku_id) = sku_id {
        query = query.filter(location_stock::sku_id.eq(sku_id));
    }
    let rows: Vec<(Uuid, Uuid, String, Decimal, Option<Decimal>)> = query.load(conn)?;
    let mut levels: Vec<StockLevel> = rows
        .into_iter()
        .map(
            |(sku_id, location_id, location_name, on_hand, unit_cost_zar)| StockLevel {
                sku_id,
                location_id,
                location_name,
                on_hand,
                unit_cost_zar,
            },
        )
        .collect();
    // Here and not in SQL: Rust compares names by code point, PostgreSQL by language.
    levels.sort_by(|a, b| (a.sku_id, &a.location_name).cmp(&(b.sku_id, &b.location_name)));
    Ok(levels)
}

/// Total on hand per SKU. A SKU without stock is not in the map.
pub fn catalogue_on_hand(
    conn: &mut PgConnection,
    team_id: Uuid,
    sku_ids: Option<&[Uuid]>,
) -> QueryResult<HashMap<Uuid, Decimal>> {
    if sku_ids.is_some_and(<[Uuid]>::is_empty) {
        return Ok(HashMap::new());
    }
    let mut query = placed_stock()
        .group_by(location_stock::sku_id)
        .filter(location_stock::team_id.eq(team_id))
        .filter(locations::team_id.eq(team_id))
        .filter(location_stock::on_hand.gt(Decimal::ZERO))
        .select((location_stock::sku_id, sum(location_stock::on_hand)))
        .into_boxed();
    if let Some(ids) = sku_ids {
        query = query.filter(location_stock::sku_id.eq_any(ids));
    }
    let rows: Vec<(Uuid, Option<Decimal>)> = query.load(conn)?;
    Ok(rows
        .into_iter()
        .map(|(sku_id, total)| (sku_id, total.unwrap_or_default()))
        .collect())
}

/// Location, its name and the quantity there, by name, per SKU with stock.
pub fn on_hand_locations(
    conn: &mut PgConnection,
    team_id: Uuid,
    sku_ids: Option<&[Uuid]>,
) -> QueryResult<PerSku<(Uuid, String, Decimal)>> {
    if sku_ids.is_some_and(<[Uuid]>::is_empty) {
        return Ok(HashMap::new());
    }
    let mut query = placed_stock()
        .filter(location_stock::team_id.eq(team_id))
        .filter(locations::team_id.eq(team_id))
        .filter(location_stock::on_hand.gt(Decimal::ZERO))
        .order((locations::name, locations::id))
        .select((
            location_stock::sku_id,
            (locations::id, locations::name, location_stock::on_hand),
        ))
        .into_boxed();
    if let Some(ids) = sku_ids {
        query = query.filter(location_stock::sku_id.eq_any(ids));
    }
    let rows: Vec<(Uuid, (Uuid, String, Decimal))> = query.load(conn)?;
    Ok(grouped(rows))
}

/// Quantity and unit cost per location with stock, for `sku_level_unit_cost`.
pub fn on_hand_cost_pairs(
    conn: &mut PgConnection,
    sku_ids: &[Uuid],
) -> QueryResult<PerSku<(Decimal, Option<Decimal>)>> {
    if sku_ids.is_empty() {
        return Ok(HashMap::new());
    }
    // `eq_any` sends the IDs as one array, so a whole catalogue fits in one query.
    let rows: Vec<(Uuid, (Decimal, Option<Decimal>))> = location_stock::table
        .filter(location_stock::sku_id.eq_any(sku_ids))
        .filter(location_stock::on_hand.gt(Decimal::ZERO))
        .select((
            location_stock::sku_id,
            (location_stock::on_hand, location_stock::unit_cost_zar),
        ))
        .load(conn)?;
    Ok(grouped(rows))
}

fn grouped<T>(rows: Vec<(Uuid, T)>) -> PerSku<T> {
    let mut groups: PerSku<T> = HashMap::new();
    for (sku_id, row) in rows {
        groups.entry(sku_id).or_default().push(row);
    }
    groups
}

/// Units on order for a SKU, without a lock.
pub fn on_order(conn: &mut PgConnection, sku_id: Uuid) -> QueryResult<Option<SkuStock>> {
    let found = sku_stock::table
        .filter(sku_stock::sku_id.eq(sku_id))
        .select(SkuStockRow::as_select())
        .first(conn)
        .optional()?;
    Ok(found.map(SkuStock::from))
}

/// Every SKU with units on order.
pub fn list_on_order(conn: &mut PgConnection) -> QueryResult<Vec<SkuStock>> {
    let rows = sku_stock::table
        .filter(sku_stock::on_order.gt(Decimal::ZERO))
        .select(SkuStockRow::as_select())
        .load(conn)?;
    Ok(rows.into_iter().map(SkuStock::from).collect())
}

/// The first stock of a SKU at a location.
pub fn insert(
    conn: &mut PgConnection,
    (sku_id, location_id): (Uuid, Uuid),
    on_hand: Decimal,
    unit_cost_zar: Option<Decimal>,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::insert_into(location_stock::table)
        .values((
            location_stock::id.eq(Uuid::new_v4()),
            location_stock::sku_id.eq(sku_id),
            location_stock::location_id.eq(location_id),
            location_stock::on_hand.eq(on_hand),
            location_stock::unit_cost_zar.eq(unit_cost_zar),
            location_stock::created_at.eq(now),
            location_stock::updated_at.eq(now),
        ))
        .execute(conn)
        .map(|_| ())
}

/// Writes the quantity and the cost where they differ from `before`, or nothing. The caller
/// holds the lock of `lock_for_movement` since it read `before`.
pub fn save(
    conn: &mut PgConnection,
    before: &LocationStock,
    on_hand: Decimal,
    unit_cost_zar: Option<Decimal>,
    now: Timestamp,
) -> QueryResult<()> {
    if (before.on_hand, before.unit_cost_zar) == (on_hand, unit_cost_zar) {
        return Ok(());
    }
    diesel::update(location_stock::table.find(before.id))
        .set((
            (before.on_hand != on_hand).then(|| location_stock::on_hand.eq(on_hand)),
            (before.unit_cost_zar != unit_cost_zar)
                .then(|| location_stock::unit_cost_zar.eq(unit_cost_zar)),
            location_stock::updated_at.eq(now),
        ))
        .execute(conn)
        .map(|_| ())
}

/// The first units on order for a SKU.
pub fn insert_on_order(
    conn: &mut PgConnection,
    sku_id: Uuid,
    on_order: Decimal,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::insert_into(sku_stock::table)
        .values((
            sku_stock::id.eq(Uuid::new_v4()),
            sku_stock::sku_id.eq(sku_id),
            sku_stock::on_order.eq(on_order),
            sku_stock::created_at.eq(now),
            sku_stock::updated_at.eq(now),
        ))
        .execute(conn)
        .map(|_| ())
}

pub fn save_on_order(
    conn: &mut PgConnection,
    id: Uuid,
    on_order: Decimal,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(sku_stock::table.find(id))
        .set((
            sku_stock::on_order.eq(on_order),
            sku_stock::updated_at.eq(now),
        ))
        .execute(conn)
        .map(|_| ())
}
