//! `location_bins` and `bin_stock`. A new bin goes in through `locations::insert_bin`.

use diesel::{dsl::sum, prelude::*};
use rust_decimal::Decimal;
use uuid::Uuid;

use super::{
    functions::lower,
    rows::row,
    schema::{bin_stock, location_bins},
};
use crate::domain::{location_bins::LocationBin, stock_movements::BinStock, time::Timestamp};

row! {
    struct BinRow in location_bins for LocationBin {
        id: Uuid,
        location_id: Uuid,
        code: String,
        row_code: String,
        bay: i32,
        level: i32,
        is_default: bool,
        is_archived: bool,
        archived_at: Option<Timestamp>,
    }
}

row! {
    struct BinStockRow in bin_stock for BinStock {
        id: Uuid,
        bin_id: Uuid,
        on_hand: Decimal,
    }
}

pub fn list_by_location(
    conn: &mut PgConnection,
    location_id: Uuid,
) -> QueryResult<Vec<LocationBin>> {
    let rows = location_bins::table
        .filter(location_bins::location_id.eq(location_id))
        .order((location_bins::is_default.desc(), location_bins::code))
        .select(BinRow::as_select())
        .load(conn)?;
    Ok(rows.into_iter().map(LocationBin::from).collect())
}

pub fn by_id(
    conn: &mut PgConnection,
    team_id: Uuid,
    bin_id: Uuid,
) -> QueryResult<Option<LocationBin>> {
    let found = location_bins::table
        .find(bin_id)
        .filter(location_bins::team_id.eq(team_id))
        .select(BinRow::as_select())
        .first(conn)
        .optional()?;
    Ok(found.map(LocationBin::from))
}

pub fn active_default(
    conn: &mut PgConnection,
    location_id: Uuid,
) -> QueryResult<Option<LocationBin>> {
    let found = location_bins::table
        .filter(location_bins::location_id.eq(location_id))
        .filter(location_bins::is_default.eq(true))
        .filter(location_bins::is_archived.eq(false))
        .select(BinRow::as_select())
        .first(conn)
        .optional()?;
    Ok(found.map(LocationBin::from))
}

/// Every bin in this slot: an archived one can share it with an active one.
pub fn in_slot(
    conn: &mut PgConnection,
    location_id: Uuid,
    (row_code, bay, level): (&str, i32, i32),
) -> QueryResult<Vec<LocationBin>> {
    let rows = location_bins::table
        .filter(location_bins::location_id.eq(location_id))
        .filter(location_bins::row_code.eq(row_code))
        .filter(location_bins::bay.eq(bay))
        .filter(location_bins::level.eq(level))
        .select(BinRow::as_select())
        .load(conn)?;
    Ok(rows.into_iter().map(LocationBin::from).collect())
}

pub fn active_code_taken(
    conn: &mut PgConnection,
    location_id: Uuid,
    code: &str,
) -> QueryResult<bool> {
    let same_code = location_bins::table
        .filter(location_bins::location_id.eq(location_id))
        .filter(lower(location_bins::code).eq(code.to_lowercase()))
        .filter(location_bins::is_archived.eq(false));
    diesel::select(diesel::dsl::exists(same_code)).get_result(conn)
}

pub fn has_active(conn: &mut PgConnection, location_id: Uuid) -> QueryResult<bool> {
    let active = location_bins::table
        .filter(location_bins::location_id.eq(location_id))
        .filter(location_bins::is_archived.eq(false));
    diesel::select(diesel::dsl::exists(active)).get_result(conn)
}

/// Writes the fields that differ from `before`, or nothing.
pub fn save(
    conn: &mut PgConnection,
    before: &LocationBin,
    bin: &LocationBin,
    now: Timestamp,
) -> QueryResult<()> {
    if before == bin {
        return Ok(());
    }
    diesel::update(location_bins::table.find(bin.id))
        .set((
            (before.is_default != bin.is_default)
                .then(|| location_bins::is_default.eq(bin.is_default)),
            (before.is_archived != bin.is_archived)
                .then(|| location_bins::is_archived.eq(bin.is_archived)),
            (before.archived_at != bin.archived_at)
                .then(|| location_bins::archived_at.eq(bin.archived_at)),
            location_bins::updated_at.eq(now),
        ))
        .execute(conn)
        .map(|_| ())
}

/// What one bin holds of a SKU. The caller has locked the SKU at this location.
pub fn stock_in_bin(
    conn: &mut PgConnection,
    sku_id: Uuid,
    bin_id: Uuid,
) -> QueryResult<Option<BinStock>> {
    let found = bin_stock::table
        .filter(bin_stock::sku_id.eq(sku_id))
        .filter(bin_stock::bin_id.eq(bin_id))
        .select(BinStockRow::as_select())
        .first(conn)
        .optional()?;
    Ok(found.map(BinStock::from))
}

/// Everything the location's bins hold of a SKU, archived bins included.
pub fn stock_at_location(
    conn: &mut PgConnection,
    sku_id: Uuid,
    location_id: Uuid,
) -> QueryResult<Decimal> {
    let total: Option<Decimal> = bin_stock::table
        .inner_join(location_bins::table.on(location_bins::id.eq(bin_stock::bin_id)))
        .filter(bin_stock::sku_id.eq(sku_id))
        .filter(location_bins::location_id.eq(location_id))
        .select(sum(bin_stock::on_hand))
        .first(conn)?;
    Ok(total.unwrap_or_default())
}

/// The bins stock leaves from, in order: the active default bin, then the others by code.
/// Archived bins too, because their stock still counts at the location.
pub fn list_for_outgoing(
    conn: &mut PgConnection,
    team_id: Uuid,
    sku_id: Uuid,
    location_id: Uuid,
) -> QueryResult<Vec<BinStock>> {
    let is_active_default = location_bins::is_default.and(location_bins::is_archived.eq(false));
    let rows = bin_stock::table
        .inner_join(
            location_bins::table.on(location_bins::id
                .eq(bin_stock::bin_id)
                .and(location_bins::team_id.eq(bin_stock::team_id))),
        )
        .filter(bin_stock::team_id.eq(team_id))
        .filter(bin_stock::sku_id.eq(sku_id))
        .filter(bin_stock::on_hand.gt(Decimal::ZERO))
        .filter(location_bins::location_id.eq(location_id))
        .order((
            is_active_default.desc(),
            location_bins::code,
            location_bins::id,
        ))
        .select(BinStockRow::as_select())
        .load(conn)?;
    Ok(rows.into_iter().map(BinStock::from).collect())
}

/// A bin that holds some of a SKU.
#[derive(Debug, Clone, PartialEq)]
pub struct StockedBin {
    pub sku_id: Uuid,
    pub location_id: Uuid,
    pub bin_id: Uuid,
    pub code: String,
    pub on_hand: Decimal,
}

/// Every bin holding one of these SKUs. No order.
pub fn list_stocked(conn: &mut PgConnection, sku_ids: &[Uuid]) -> QueryResult<Vec<StockedBin>> {
    if sku_ids.is_empty() {
        return Ok(Vec::new());
    }
    let rows: Vec<(Uuid, Uuid, Uuid, String, Decimal)> = bin_stock::table
        .inner_join(location_bins::table.on(location_bins::id.eq(bin_stock::bin_id)))
        .filter(bin_stock::sku_id.eq_any(sku_ids))
        .filter(bin_stock::on_hand.gt(Decimal::ZERO))
        .select((
            bin_stock::sku_id,
            location_bins::location_id,
            bin_stock::bin_id,
            location_bins::code,
            bin_stock::on_hand,
        ))
        .load(conn)?;
    Ok(rows
        .into_iter()
        .map(|(sku_id, location_id, bin_id, code, on_hand)| StockedBin {
            sku_id,
            location_id,
            bin_id,
            code,
            on_hand,
        })
        .collect())
}

pub fn insert_stock(
    conn: &mut PgConnection,
    sku_id: Uuid,
    bin_id: Uuid,
    on_hand: Decimal,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::insert_into(bin_stock::table)
        .values((
            bin_stock::id.eq(Uuid::new_v4()),
            bin_stock::sku_id.eq(sku_id),
            bin_stock::bin_id.eq(bin_id),
            bin_stock::on_hand.eq(on_hand),
            bin_stock::created_at.eq(now),
            bin_stock::updated_at.eq(now),
        ))
        .execute(conn)
        .map(|_| ())
}

pub fn save_stock(
    conn: &mut PgConnection,
    id: Uuid,
    on_hand: Decimal,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(bin_stock::table.find(id))
        .set((
            bin_stock::on_hand.eq(on_hand),
            bin_stock::updated_at.eq(now),
        ))
        .execute(conn)
        .map(|_| ())
}
