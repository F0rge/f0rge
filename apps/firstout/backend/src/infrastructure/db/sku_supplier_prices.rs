//! `sku_supplier_prices`.

use diesel::prelude::*;
use rust_decimal::Decimal;
use uuid::Uuid;

use super::{
    rows::row,
    schema::{sku_supplier_prices, suppliers},
};
use crate::domain::{sku_supplier_prices::SupplierPrice, time::Timestamp};

row! {
    struct PriceRow in sku_supplier_prices for SupplierPrice {
        id: Uuid,
        sku_id: Uuid,
        supplier_id: Uuid,
        supplier_sku: Option<String>,
        latest_price: Option<Decimal>,
        fixed_price: Option<Decimal>,
        min_order_qty: Option<i32>,
        pack_multiple: Option<i32>,
        updated_at: Timestamp,
    }
}

/// The prices of a SKU with each supplier's name and whether they are archived. No order.
pub fn list_for_sku(
    conn: &mut PgConnection,
    team_id: Uuid,
    sku_id: Uuid,
) -> QueryResult<Vec<(SupplierPrice, String, bool)>> {
    let rows: Vec<(PriceRow, String, bool)> = sku_supplier_prices::table
        .inner_join(suppliers::table.on(suppliers::id.eq(sku_supplier_prices::supplier_id)))
        .filter(sku_supplier_prices::team_id.eq(team_id))
        .filter(sku_supplier_prices::sku_id.eq(sku_id))
        .select((
            PriceRow::as_select(),
            suppliers::name,
            suppliers::is_archived,
        ))
        .load(conn)?;
    Ok(rows
        .into_iter()
        .map(|(row, name, is_archived)| (row.into(), name, is_archived))
        .collect())
}

/// A supplier has one row per SKU.
pub fn insert(conn: &mut PgConnection, price: &SupplierPrice) -> QueryResult<()> {
    diesel::insert_into(sku_supplier_prices::table)
        .values((
            sku_supplier_prices::id.eq(price.id),
            sku_supplier_prices::sku_id.eq(price.sku_id),
            sku_supplier_prices::supplier_id.eq(price.supplier_id),
            sku_supplier_prices::supplier_sku.eq(&price.supplier_sku),
            sku_supplier_prices::latest_price.eq(price.latest_price),
            sku_supplier_prices::fixed_price.eq(price.fixed_price),
            sku_supplier_prices::min_order_qty.eq(price.min_order_qty),
            sku_supplier_prices::pack_multiple.eq(price.pack_multiple),
            sku_supplier_prices::created_at.eq(price.updated_at),
            sku_supplier_prices::updated_at.eq(price.updated_at),
        ))
        .execute(conn)
        .map(|_| ())
}

/// Writes the fields that differ from `before`, or nothing.
pub fn save(
    conn: &mut PgConnection,
    before: &SupplierPrice,
    price: &SupplierPrice,
    now: Timestamp,
) -> QueryResult<()> {
    if before == price {
        return Ok(());
    }
    diesel::update(sku_supplier_prices::table.find(price.id))
        .set((
            (before.supplier_sku != price.supplier_sku)
                .then(|| sku_supplier_prices::supplier_sku.eq(&price.supplier_sku)),
            (before.latest_price != price.latest_price)
                .then(|| sku_supplier_prices::latest_price.eq(price.latest_price)),
            (before.fixed_price != price.fixed_price)
                .then(|| sku_supplier_prices::fixed_price.eq(price.fixed_price)),
            (before.min_order_qty != price.min_order_qty)
                .then(|| sku_supplier_prices::min_order_qty.eq(price.min_order_qty)),
            (before.pack_multiple != price.pack_multiple)
                .then(|| sku_supplier_prices::pack_multiple.eq(price.pack_multiple)),
            sku_supplier_prices::updated_at.eq(now),
        ))
        .execute(conn)
        .map(|_| ())
}

pub fn delete(conn: &mut PgConnection, ids: &[Uuid]) -> QueryResult<()> {
    if ids.is_empty() {
        return Ok(());
    }
    diesel::delete(sku_supplier_prices::table.filter(sku_supplier_prices::id.eq_any(ids)))
        .execute(conn)
        .map(|_| ())
}

/// The exact supplier-price row updated by a confirmed purchase document.
pub fn for_supplier(
    conn: &mut PgConnection,
    sku_id: Uuid,
    supplier_id: Uuid,
) -> QueryResult<Option<SupplierPrice>> {
    let row = sku_supplier_prices::table
        .filter(sku_supplier_prices::sku_id.eq(sku_id))
        .filter(sku_supplier_prices::supplier_id.eq(supplier_id))
        .select(PriceRow::as_select())
        .first(conn)
        .optional()?;
    Ok(row.map(SupplierPrice::from))
}
