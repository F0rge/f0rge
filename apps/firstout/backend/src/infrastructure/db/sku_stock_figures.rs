//! Per-SKU stock figures shared by the catalogue, reorder, the home page and the SKU overview.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use diesel::{dsl::sum, prelude::*, sql_types::Numeric};
use rust_decimal::Decimal;
use uuid::Uuid;

use super::schema::{
    layby_lines, laybys, po_lines, purchase_orders, sales_order_lines, sales_orders, sku_stock,
};
use crate::domain::{
    quantity::Quantity,
    sku_overview::{ArrivingOrder, ArrivingStatus, HeldDocument, HeldKind},
};

/// Units on order: those on the water and later, and those on open purchase orders.
///
/// The one definition of "On order". `None` means every SKU; a SKU with nothing on order may
/// be missing.
pub fn on_order(
    conn: &mut PgConnection,
    team_id: Uuid,
    sku_ids: Option<&[Uuid]>,
) -> QueryResult<HashMap<Uuid, Decimal>> {
    if sku_ids.is_some_and(<[Uuid]>::is_empty) {
        return Ok(HashMap::new());
    }
    let mut shipped = sku_stock::table
        .filter(sku_stock::team_id.eq(team_id))
        .select((sku_stock::sku_id, sku_stock::on_order))
        .into_boxed();
    let mut ordered = po_lines::table
        .inner_join(purchase_orders::table.on(purchase_orders::id.eq(po_lines::po_id)))
        .group_by(po_lines::sku_id)
        .filter(po_lines::team_id.eq(team_id))
        .filter(purchase_orders::team_id.eq(team_id))
        .filter(purchase_orders::status.eq(ArrivingStatus::Open))
        .filter(purchase_orders::is_archive.eq(false))
        .filter(po_lines::sku_id.is_not_null())
        .select((po_lines::sku_id.assume_not_null(), sum(po_lines::qty)))
        .into_boxed();
    if let Some(sku_ids) = sku_ids {
        shipped = shipped.filter(sku_stock::sku_id.eq_any(sku_ids));
        ordered = ordered.filter(po_lines::sku_id.eq_any(sku_ids));
    }
    let mut totals: HashMap<Uuid, Decimal> = shipped.load(conn)?.into_iter().collect();
    for (sku_id, qty) in ordered.load::<(Uuid, Option<Decimal>)>(conn)? {
        *totals.entry(sku_id).or_default() += qty.unwrap_or_default();
    }
    Ok(totals)
}

/// Stock off the shelf for open sales orders, and then for laybys that hold stock.
///
/// The one definition of "Held". `None` means every SKU; one that holds nothing is missing.
pub fn held_documents(
    conn: &mut PgConnection,
    team_id: Uuid,
    sku_ids: Option<&[Uuid]>,
) -> QueryResult<HashMap<Uuid, Vec<HeldDocument>>> {
    if sku_ids.is_some_and(<[Uuid]>::is_empty) {
        return Ok(HashMap::new());
    }
    type Row = (Uuid, Uuid, String, i32);
    let mut orders = sales_orders::table
        .inner_join(
            sales_order_lines::table.on(sales_order_lines::sales_order_id.eq(sales_orders::id)),
        )
        .filter(sales_orders::team_id.eq(team_id))
        .filter(sales_order_lines::held_qty.gt(0))
        .filter(sales_orders::status.eq_any(["open", "awaiting_stock"]))
        .order(sales_orders::so_number)
        .select((
            sales_order_lines::sku_id,
            sales_orders::id,
            sales_orders::so_number,
            sales_order_lines::held_qty,
        ))
        .into_boxed();
    let mut held_laybys = laybys::table
        .inner_join(layby_lines::table.on(layby_lines::layby_id.eq(laybys::id)))
        .filter(laybys::team_id.eq(team_id))
        .filter(laybys::hold_stock.eq(true))
        .filter(laybys::status.eq_any(["open", "ready"]))
        .order(laybys::layby_number)
        .select((
            layby_lines::sku_id,
            laybys::id,
            laybys::layby_number,
            layby_lines::qty,
        ))
        .into_boxed();
    if let Some(sku_ids) = sku_ids {
        orders = orders.filter(sales_order_lines::sku_id.eq_any(sku_ids));
        held_laybys = held_laybys.filter(layby_lines::sku_id.eq_any(sku_ids));
    }
    let orders: Vec<Row> = orders.load(conn)?;
    let held_laybys: Vec<Row> = held_laybys.load(conn)?;
    let mut found: HashMap<Uuid, Vec<HeldDocument>> = HashMap::new();
    for (kind, rows) in [
        (HeldKind::SalesOrder, orders),
        (HeldKind::Layby, held_laybys),
    ] {
        for (sku_id, id, number, qty) in rows {
            let documents = found.entry(sku_id).or_default();
            // A document can have the SKU on several lines.
            match documents.iter_mut().find(|document| document.id == id) {
                Some(document) => document.qty.0 += Decimal::from(qty),
                None => documents.push(HeldDocument {
                    kind,
                    id,
                    number,
                    qty: Quantity(qty.into()),
                }),
            }
        }
    }
    Ok(found)
}

/// Units held per SKU, from `held_documents`.
pub fn held(
    conn: &mut PgConnection,
    team_id: Uuid,
    sku_ids: Option<&[Uuid]>,
) -> QueryResult<HashMap<Uuid, Decimal>> {
    let documents = held_documents(conn, team_id, sku_ids)?;
    Ok(documents
        .into_iter()
        .map(|(sku_id, held)| (sku_id, held.iter().map(|document| document.qty.0).sum()))
        .collect())
}

/// The purchase orders with the SKU that have not been received, the first to arrive first.
pub fn arriving_orders(
    conn: &mut PgConnection,
    team_id: Uuid,
    sku_id: Uuid,
) -> QueryResult<Vec<ArrivingOrder>> {
    type Row = (
        (Uuid, String, ArrivingStatus, Option<DateTime<Utc>>),
        Option<Decimal>,
    );
    let rows: Vec<Row> = purchase_orders::table
        .inner_join(po_lines::table.on(po_lines::po_id.eq(purchase_orders::id)))
        .group_by(purchase_orders::id)
        .filter(purchase_orders::team_id.eq(team_id))
        .filter(po_lines::sku_id.eq(sku_id))
        .filter(purchase_orders::is_archive.eq(false))
        .filter(purchase_orders::status.eq_any([
            ArrivingStatus::Landed,
            ArrivingStatus::OnWater,
            ArrivingStatus::Open,
        ]))
        .select((
            (
                purchase_orders::id,
                purchase_orders::po_number,
                purchase_orders::status,
                purchase_orders::ordered_at,
            ),
            diesel::dsl::sql::<diesel::sql_types::Nullable<Numeric>>("sum(po_lines.qty)"),
        ))
        .load(conn)?;
    let mut orders: Vec<ArrivingOrder> = rows
        .into_iter()
        .map(|((id, po_number, status, ordered_at), qty)| ArrivingOrder {
            id,
            po_number,
            status,
            ordered_at,
            qty: qty.unwrap_or_default(),
        })
        .collect();
    orders.sort_by(|a, b| a.key().cmp(&b.key()));
    Ok(orders)
}
