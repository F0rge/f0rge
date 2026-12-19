//! `stock_adjustments` and `stock_adjustment_lines`.

use std::collections::HashMap;

use diesel::{pg::Pg, prelude::*};
use rust_decimal::Decimal;
use uuid::Uuid;

use super::schema::{locations, skus, stock_adjustment_lines as lines, stock_adjustments};
use crate::domain::{
    stock_adjustments::{Adjustment, AdjustmentLine, StockAdjustmentReason, StockAdjustmentStatus},
    time::Timestamp,
};

#[derive(Queryable, Selectable)]
#[diesel(table_name = stock_adjustments)]
#[diesel(check_for_backend(Pg))]
struct AdjustmentRow {
    id: Uuid,
    location_id: Uuid,
    reason: StockAdjustmentReason,
    notes: Option<String>,
    status: StockAdjustmentStatus,
    created_at: Timestamp,
    updated_at: Timestamp,
}

#[derive(Queryable, Selectable)]
#[diesel(table_name = lines)]
#[diesel(check_for_backend(Pg))]
struct LineRow {
    id: Uuid,
    adjustment_id: Uuid,
    sku_id: Uuid,
    qty_delta: Decimal,
    unit_cost_zar: Option<Decimal>,
}

fn adjustment((row, location_name): (AdjustmentRow, String)) -> Adjustment {
    Adjustment {
        id: row.id,
        location_id: row.location_id,
        location_name,
        reason: row.reason,
        notes: row.notes,
        status: row.status,
        created_at: row.created_at,
        updated_at: row.updated_at,
    }
}

/// Newest first.
pub fn list(conn: &mut PgConnection) -> QueryResult<Vec<Adjustment>> {
    let rows: Vec<(AdjustmentRow, String)> = stock_adjustments::table
        .inner_join(locations::table.on(locations::id.eq(stock_adjustments::location_id)))
        .order(stock_adjustments::created_at.desc())
        .select((AdjustmentRow::as_select(), locations::name))
        .load(conn)?;
    Ok(rows.into_iter().map(adjustment).collect())
}

pub fn by_id(conn: &mut PgConnection, id: Uuid) -> QueryResult<Option<Adjustment>> {
    let found = stock_adjustments::table
        .inner_join(locations::table.on(locations::id.eq(stock_adjustments::location_id)))
        .filter(stock_adjustments::id.eq(id))
        .select((AdjustmentRow::as_select(), locations::name))
        .first(conn)
        .optional()?;
    Ok(found.map(adjustment))
}

/// Locks the adjustment until the transaction ends, then reads it.
pub fn lock(conn: &mut PgConnection, id: Uuid) -> QueryResult<Option<Adjustment>> {
    let row = stock_adjustments::table
        .find(id)
        .select(stock_adjustments::id)
        .for_update();
    match row.first::<Uuid>(conn).optional()? {
        Some(id) => by_id(conn, id),
        None => Ok(None),
    }
}

/// Keep the same line scan as the legacy relationship. In particular a separate SKU
/// lookup must not reorder the effects of mixed count corrections.
pub fn lines_of(
    conn: &mut PgConnection,
    adjustment_ids: &[Uuid],
) -> QueryResult<HashMap<Uuid, Vec<AdjustmentLine>>> {
    let rows = lines::table
        .filter(lines::adjustment_id.eq_any(adjustment_ids))
        .select(LineRow::as_select())
        .load(conn)?;
    let sku_ids: Vec<_> = rows.iter().map(|row| row.sku_id).collect();
    let labels: HashMap<_, _> = skus::table
        .filter(skus::id.eq_any(sku_ids))
        .select((skus::id, (skus::our_ref, skus::name, skus::category)))
        .load::<(Uuid, (String, String, Option<String>))>(conn)?
        .into_iter()
        .collect();
    let mut found: HashMap<Uuid, Vec<AdjustmentLine>> = HashMap::new();
    for row in rows {
        let Some((our_ref, name, category)) = labels.get(&row.sku_id).cloned() else {
            continue;
        };
        let line = AdjustmentLine {
            id: row.id,
            adjustment_id: row.adjustment_id,
            sku_id: row.sku_id,
            our_ref,
            name,
            category,
            qty_delta: row.qty_delta,
            unit_cost_zar: row.unit_cost_zar,
        };
        found.entry(line.adjustment_id).or_default().push(line);
    }
    Ok(found)
}

pub fn insert(
    conn: &mut PgConnection,
    (id, location_id): (Uuid, Uuid),
    reason: StockAdjustmentReason,
    notes: Option<&str>,
    user_id: Uuid,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::insert_into(stock_adjustments::table)
        .values((
            stock_adjustments::id.eq(id),
            stock_adjustments::location_id.eq(location_id),
            stock_adjustments::reason.eq(reason),
            stock_adjustments::notes.eq(notes),
            stock_adjustments::status.eq(StockAdjustmentStatus::Draft),
            stock_adjustments::created_by_user_id.eq(user_id),
            stock_adjustments::created_at.eq(now),
            stock_adjustments::updated_at.eq(now),
        ))
        .execute(conn)
        .map(|_| ())
}

pub fn set_status(
    conn: &mut PgConnection,
    id: Uuid,
    status: StockAdjustmentStatus,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(stock_adjustments::table.find(id))
        .set((
            stock_adjustments::status.eq(status),
            stock_adjustments::updated_at.eq(now),
        ))
        .execute(conn)
        .map(|_| ())
}

pub fn insert_line(
    conn: &mut PgConnection,
    line: &AdjustmentLine,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::insert_into(lines::table)
        .values((
            lines::id.eq(line.id),
            lines::adjustment_id.eq(line.adjustment_id),
            lines::sku_id.eq(line.sku_id),
            lines::qty_delta.eq(line.qty_delta),
            lines::unit_cost_zar.eq(line.unit_cost_zar),
            lines::created_at.eq(now),
            lines::updated_at.eq(now),
        ))
        .execute(conn)
        .map(|_| ())
}

/// Writes the quantity and cost that differ from `before`, or nothing.
pub fn save_line(
    conn: &mut PgConnection,
    before: &AdjustmentLine,
    line: &AdjustmentLine,
    now: Timestamp,
) -> QueryResult<()> {
    if before == line {
        return Ok(());
    }
    diesel::update(lines::table.find(line.id))
        .set((
            (before.qty_delta != line.qty_delta).then(|| lines::qty_delta.eq(line.qty_delta)),
            (before.unit_cost_zar != line.unit_cost_zar)
                .then(|| lines::unit_cost_zar.eq(line.unit_cost_zar)),
            lines::updated_at.eq(now),
        ))
        .execute(conn)
        .map(|_| ())
}

pub fn delete_line(conn: &mut PgConnection, id: Uuid) -> QueryResult<()> {
    diesel::delete(lines::table.find(id))
        .execute(conn)
        .map(|_| ())
}
