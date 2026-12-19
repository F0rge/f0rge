//! `stocktakes` and `stocktake_lines`.

use std::collections::HashMap;

use diesel::{dsl::auto_type, pg::Pg, prelude::*};
use rust_decimal::Decimal;
use uuid::Uuid;

use super::schema::{locations, skus, stocktake_lines, stocktakes};
use crate::domain::{
    quantity::Quantity,
    stocktakes::{Stocktake, StocktakeLine, StocktakeStatus, variance},
    time::Timestamp,
};

#[derive(Queryable, Selectable)]
#[diesel(table_name = stocktakes)]
#[diesel(check_for_backend(Pg))]
struct StocktakeRow {
    id: Uuid,
    location_id: Uuid,
    status: StocktakeStatus,
    category: Option<String>,
    started_at: Timestamp,
    completed_at: Option<Timestamp>,
}

#[derive(Queryable, Selectable)]
#[diesel(table_name = stocktake_lines)]
#[diesel(check_for_backend(Pg))]
struct LineRow {
    id: Uuid,
    stocktake_id: Uuid,
    sku_id: Uuid,
    expected_qty: Quantity,
    counted_qty: Option<Quantity>,
}

type LineWithSku = (LineRow, String, String, String, Option<String>);

#[auto_type]
fn lines_with_sku() -> _ {
    stocktake_lines::table.inner_join(skus::table.on(skus::id.eq(stocktake_lines::sku_id)))
}

fn line((row, our_ref, our_barcode, name, category): LineWithSku) -> StocktakeLine {
    StocktakeLine {
        id: row.id,
        sku_id: row.sku_id,
        our_ref,
        our_barcode,
        name,
        category,
        expected_qty: row.expected_qty,
        counted_qty: row.counted_qty,
        variance: variance(row.expected_qty, row.counted_qty),
    }
}

fn stocktake(row: StocktakeRow, location_name: String, lines: Vec<StocktakeLine>) -> Stocktake {
    Stocktake {
        id: row.id,
        location_id: row.location_id,
        location_name,
        status: row.status,
        category: row.category,
        started_at: row.started_at,
        completed_at: row.completed_at,
        lines,
    }
}

/// The lines of these counts, each by our reference in code point order.
fn lines_of(
    conn: &mut PgConnection,
    stocktake_ids: &[Uuid],
) -> QueryResult<HashMap<Uuid, Vec<StocktakeLine>>> {
    let rows: Vec<LineWithSku> = lines_with_sku()
        .filter(stocktake_lines::stocktake_id.eq_any(stocktake_ids))
        .select((
            LineRow::as_select(),
            skus::our_ref,
            skus::our_barcode,
            skus::name,
            skus::category,
        ))
        .load(conn)?;
    let mut lines: HashMap<Uuid, Vec<StocktakeLine>> = HashMap::new();
    for row in rows {
        lines.entry(row.0.stocktake_id).or_default().push(line(row));
    }
    for of_one in lines.values_mut() {
        of_one.sort_by(|a, b| a.our_ref.cmp(&b.our_ref));
    }
    Ok(lines)
}

/// Newest first. Without `include_lines` every count comes back with no lines.
pub fn list(
    conn: &mut PgConnection,
    include_lines: bool,
    status: Option<StocktakeStatus>,
    limit: Option<i64>,
) -> QueryResult<Vec<Stocktake>> {
    let mut query = stocktakes::table
        .inner_join(locations::table.on(locations::id.eq(stocktakes::location_id)))
        .order(stocktakes::started_at.desc())
        .select((StocktakeRow::as_select(), locations::name))
        .into_boxed();
    if let Some(status) = status {
        query = query.filter(stocktakes::status.eq(status));
    }
    if let Some(limit) = limit {
        query = query.limit(limit);
    }
    let rows: Vec<(StocktakeRow, String)> = query.load(conn)?;
    let mut lines = if include_lines {
        let ids: Vec<Uuid> = rows.iter().map(|(row, _)| row.id).collect();
        lines_of(conn, &ids)?
    } else {
        HashMap::new()
    };
    Ok(rows
        .into_iter()
        .map(|(row, location_name)| {
            let lines = lines.remove(&row.id).unwrap_or_default();
            stocktake(row, location_name, lines)
        })
        .collect())
}

pub fn by_id(conn: &mut PgConnection, id: Uuid) -> QueryResult<Option<Stocktake>> {
    let found: Option<(StocktakeRow, String)> = stocktakes::table
        .inner_join(locations::table.on(locations::id.eq(stocktakes::location_id)))
        .filter(stocktakes::id.eq(id))
        .select((StocktakeRow::as_select(), locations::name))
        .first(conn)
        .optional()?;
    let Some((row, location_name)) = found else {
        return Ok(None);
    };
    let lines = lines_of(conn, &[id])?.remove(&id).unwrap_or_default();
    Ok(Some(stocktake(row, location_name, lines)))
}

/// Locks the count and returns its status as it is now.
pub fn lock(conn: &mut PgConnection, id: Uuid) -> QueryResult<Option<StocktakeStatus>> {
    stocktakes::table
        .find(id)
        .select(stocktakes::status)
        .for_update()
        .first(conn)
        .optional()
}

pub fn exists(conn: &mut PgConnection, id: Uuid) -> QueryResult<bool> {
    diesel::select(diesel::dsl::exists(stocktakes::table.find(id))).get_result(conn)
}

pub fn under_way_at(conn: &mut PgConnection, location_id: Uuid) -> QueryResult<bool> {
    let under_way = stocktakes::table
        .filter(stocktakes::location_id.eq(location_id))
        .filter(stocktakes::status.eq(StocktakeStatus::InProgress));
    diesel::select(diesel::dsl::exists(under_way)).get_result(conn)
}

/// A line by its ID or by the SKU's barcode.
#[derive(Debug, Clone, Copy)]
pub enum LineKey<'a> {
    Id(Uuid),
    Barcode(&'a str),
}

pub fn line_of(
    conn: &mut PgConnection,
    stocktake_id: Uuid,
    key: LineKey<'_>,
) -> QueryResult<Option<StocktakeLine>> {
    let mut query = lines_with_sku()
        .filter(stocktake_lines::stocktake_id.eq(stocktake_id))
        .select((
            LineRow::as_select(),
            skus::our_ref,
            skus::our_barcode,
            skus::name,
            skus::category,
        ))
        .into_boxed();
    query = match key {
        LineKey::Id(id) => query.filter(stocktake_lines::id.eq(id)),
        LineKey::Barcode(barcode) => query.filter(skus::our_barcode.eq(barcode.to_owned())),
    };
    let found: Option<LineWithSku> = query.first(conn).optional()?;
    Ok(found.map(line))
}

pub fn insert(
    conn: &mut PgConnection,
    location_id: Uuid,
    category: Option<&str>,
    created_by_user_id: Uuid,
    now: Timestamp,
) -> QueryResult<Uuid> {
    let id = Uuid::new_v4();
    diesel::insert_into(stocktakes::table)
        .values((
            stocktakes::id.eq(id),
            stocktakes::location_id.eq(location_id),
            stocktakes::status.eq(StocktakeStatus::InProgress),
            stocktakes::category.eq(category),
            stocktakes::started_at.eq(now),
            stocktakes::created_by_user_id.eq(created_by_user_id),
            stocktakes::created_at.eq(now),
            stocktakes::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(id)
}

/// One line per SKU with the quantity expected there.
pub fn insert_lines(
    conn: &mut PgConnection,
    stocktake_id: Uuid,
    expected: &[(Uuid, Decimal)],
    now: Timestamp,
) -> QueryResult<()> {
    // PostgreSQL takes 65,535 parameters per statement, six per line here.
    for part in expected.chunks(10_000) {
        let rows: Vec<_> = part
            .iter()
            .map(|(sku_id, qty)| {
                (
                    stocktake_lines::id.eq(Uuid::new_v4()),
                    stocktake_lines::stocktake_id.eq(stocktake_id),
                    stocktake_lines::sku_id.eq(*sku_id),
                    stocktake_lines::expected_qty.eq(*qty),
                    stocktake_lines::created_at.eq(now),
                    stocktake_lines::updated_at.eq(now),
                )
            })
            .collect();
        diesel::insert_into(stocktake_lines::table)
            .values(rows)
            .execute(conn)?;
    }
    Ok(())
}

pub fn save_count(
    conn: &mut PgConnection,
    line_id: Uuid,
    counted_qty: Option<Quantity>,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(stocktake_lines::table.find(line_id))
        .set((
            stocktake_lines::counted_qty.eq(counted_qty),
            stocktake_lines::updated_at.eq(now),
        ))
        .execute(conn)
        .map(|_| ())
}

pub fn finish(
    conn: &mut PgConnection,
    id: Uuid,
    status: StocktakeStatus,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(stocktakes::table.find(id))
        .set((
            stocktakes::status.eq(status),
            stocktakes::completed_at.eq(now),
            stocktakes::updated_at.eq(now),
        ))
        .execute(conn)
        .map(|_| ())
}
