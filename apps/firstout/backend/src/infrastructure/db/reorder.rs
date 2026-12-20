//! The stock condition and preferred-supplier ordering terms for reorder.

use std::collections::HashSet;

use diesel::{
    prelude::*,
    sql_types::{Array, BigInt, Bool, Integer, Nullable, Numeric, Text, Uuid as SqlUuid},
};
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::domain::reorder::ReorderRow;

#[derive(QueryableByName)]
struct Row {
    #[diesel(sql_type = SqlUuid)]
    sku_id: Uuid,
    #[diesel(sql_type = Text)]
    our_ref: String,
    #[diesel(sql_type = Text)]
    name: String,
    #[diesel(sql_type = Integer)]
    reorder_min: i32,
    #[diesel(sql_type = Nullable<Integer>)]
    order_up_to: Option<i32>,
    #[diesel(sql_type = Numeric)]
    on_hand: Decimal,
    #[diesel(sql_type = Numeric)]
    on_order: Decimal,
    #[diesel(sql_type = Numeric)]
    need_qty: Decimal,
    #[diesel(sql_type = Nullable<SqlUuid>)]
    preferred_supplier_id: Option<Uuid>,
    #[diesel(sql_type = Nullable<Integer>)]
    min_order_qty: Option<i32>,
    #[diesel(sql_type = Nullable<Integer>)]
    pack_multiple: Option<i32>,
}

pub fn list(conn: &mut PgConnection, sku_ids: Option<&[Uuid]>) -> QueryResult<Vec<ReorderRow>> {
    list_page(conn, sku_ids, None, 0)
}

/// The same suggestions for paged consumers, including the read-only MCP tool.
pub fn list_page(
    conn: &mut PgConnection,
    sku_ids: Option<&[Uuid]>,
    limit: Option<i64>,
    offset: i64,
) -> QueryResult<Vec<ReorderRow>> {
    rows(conn, None, sku_ids, true, limit, offset).map(|rows| {
        rows.into_iter()
            .map(|row| ReorderRow {
                sku_id: row.sku_id,
                our_ref: row.our_ref,
                name: row.name,
                reorder_min: row.reorder_min,
                order_up_to: row.order_up_to,
                on_hand: row.on_hand,
                on_order: row.on_order,
                need_qty: row.need_qty,
                preferred_supplier_id: row.preferred_supplier_id,
                min_order_qty: row.min_order_qty,
                pack_multiple: row.pack_multiple,
            })
            .collect()
    })
}

/// Below the minimum on hand plus on order, including archived or do-not-reorder SKUs.
pub fn below_reorder_min_sku_ids(
    conn: &mut PgConnection,
    team_id: Uuid,
    ids: Option<&[Uuid]>,
) -> QueryResult<HashSet<Uuid>> {
    Ok(rows(conn, Some(team_id), ids, false, None, 0)?
        .into_iter()
        .map(|row| row.sku_id)
        .collect())
}

fn rows(
    conn: &mut PgConnection,
    team_id: Option<Uuid>,
    sku_ids: Option<&[Uuid]>,
    catalogue_only: bool,
    limit: Option<i64>,
    offset: i64,
) -> QueryResult<Vec<Row>> {
    if sku_ids.is_some_and(<[Uuid]>::is_empty) {
        return Ok(Vec::new());
    }
    // Like sku_stock_figures::on_order, count both the shipped counter and open orders.
    // list and list_page run inside a transaction with the verified business set.
    diesel::sql_query("WITH tenant AS (
        SELECT COALESCE($5::uuid, NULLIF(current_setting('app.tenant_id', true), '')::uuid) AS id
    ), on_hand AS (
        SELECT sku_id, sum(on_hand) AS qty FROM location_stock
        WHERE team_id = (SELECT id FROM tenant) GROUP BY sku_id
    ), open_orders AS (
        SELECT l.sku_id, sum(l.qty) AS qty FROM po_lines l
        JOIN purchase_orders p ON p.id = l.po_id AND p.team_id = l.team_id
        WHERE l.team_id = (SELECT id FROM tenant) AND p.status = 'open' AND NOT p.is_archive
          AND l.sku_id IS NOT NULL GROUP BY l.sku_id
    ), figures AS (
        SELECT s.id AS sku_id, s.our_ref, s.name, s.reorder_min, s.order_up_to, s.preferred_supplier_id,
            p.min_order_qty, p.pack_multiple, coalesce(h.qty, 0) AS on_hand,
            coalesce(shipped.on_order, 0) + coalesce(o.qty, 0) AS on_order
        FROM skus s LEFT JOIN on_hand h ON h.sku_id = s.id
        LEFT JOIN sku_stock shipped ON shipped.sku_id = s.id AND shipped.team_id = s.team_id
        LEFT JOIN open_orders o ON o.sku_id = s.id
        LEFT JOIN sku_supplier_prices p ON p.sku_id = s.id AND p.supplier_id = s.preferred_supplier_id
            AND p.team_id = s.team_id
        WHERE s.team_id = (SELECT id FROM tenant) AND s.reorder_min IS NOT NULL AND ($1::uuid[] IS NULL OR s.id = ANY($1))
          AND (NOT $2 OR (NOT s.is_archived AND NOT s.do_not_reorder))
    ) SELECT *, coalesce(order_up_to, reorder_min) - on_hand - on_order AS need_qty
      FROM figures WHERE on_hand + on_order < reorder_min ORDER BY our_ref LIMIT $3 OFFSET $4")
        .bind::<Nullable<Array<SqlUuid>>, _>(sku_ids)
        .bind::<Bool, _>(catalogue_only)
        .bind::<Nullable<BigInt>, _>(limit)
        .bind::<BigInt, _>(offset)
        .bind::<Nullable<SqlUuid>, _>(team_id)
        .load(conn)
}
