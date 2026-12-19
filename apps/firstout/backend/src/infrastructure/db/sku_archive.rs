//! What archiving a SKU would meet: its stock and the open documents with it.

use diesel::{
    prelude::*,
    sql_types::{Integer, Text, Uuid as SqlUuid},
};
use rust_decimal::Decimal;
use uuid::Uuid;

use super::{
    location_stock,
    schema::{bin_stock, location_stock as stock, locations},
};
use crate::domain::sku_archive::{DocumentLine, StockSnapshot};

pub fn stock(conn: &mut PgConnection, team_id: Uuid, sku_id: Uuid) -> QueryResult<StockSnapshot> {
    let at_locations: Vec<(Uuid, String, Decimal)> = stock::table
        .inner_join(locations::table.on(locations::id.eq(stock::location_id)))
        .filter(stock::team_id.eq(team_id).and(stock::sku_id.eq(sku_id)))
        .order(stock::id)
        .select((stock::id, locations::name, stock::on_hand))
        .load(conn)?;
    let in_bins: Vec<(Uuid, Uuid, Decimal)> = bin_stock::table
        .filter(bin_stock::team_id.eq(team_id))
        .filter(bin_stock::sku_id.eq(sku_id))
        .order(bin_stock::id)
        .select((bin_stock::id, bin_stock::bin_id, bin_stock::on_hand))
        .load(conn)?;
    Ok(StockSnapshot {
        locations: at_locations,
        bins: in_bins,
        on_order: location_stock::on_order(conn, sku_id)?,
    })
}

#[derive(QueryableByName)]
struct DocumentRow {
    #[diesel(sql_type = Integer)]
    kind: i32,
    #[diesel(sql_type = SqlUuid)]
    document_id: Uuid,
    #[diesel(sql_type = Text)]
    state: String,
}

/// Open documents that keep the SKU, one row per line. `kind` follows `DOCUMENT_KINDS`.
/// Imported archive documents are no commitment.
const OPEN_DOCUMENTS: &str = "
SELECT 0 AS kind, d.id AS document_id, concat_ws(' ', d.status, d.updated_at, to_jsonb(l)) AS state
  FROM quotes d JOIN quote_lines l ON l.quote_id = d.id
 WHERE d.team_id = $1 AND l.sku_id = $2 AND d.status IN ('draft', 'sent')
UNION ALL
SELECT 1, d.id, concat_ws(' ', d.status, d.updated_at, to_jsonb(l))
  FROM sales_orders d JOIN sales_order_lines l ON l.sales_order_id = d.id
 WHERE d.team_id = $1 AND l.sku_id = $2 AND NOT d.is_archive
   AND d.status IN ('draft', 'open', 'awaiting_stock')
UNION ALL
SELECT 2, d.id, concat_ws(' ', d.status, d.updated_at, to_jsonb(l))
  FROM laybys d JOIN layby_lines l ON l.layby_id = d.id
 WHERE d.team_id = $1 AND l.sku_id = $2 AND d.status IN ('open', 'ready')
UNION ALL
SELECT 3, d.id, concat_ws(' ', d.status, d.updated_at, to_jsonb(l))
  FROM purchase_orders d JOIN po_lines l ON l.po_id = d.id
 WHERE d.team_id = $1 AND l.sku_id = $2 AND NOT d.is_archive
   AND d.status IN ('pending_approval', 'open', 'on_water', 'landed')
UNION ALL
SELECT 4, d.id, concat_ws(' ', d.status, d.updated_at, to_jsonb(l))
  FROM transfers d JOIN transfer_lines l ON l.transfer_id = d.id
 WHERE d.team_id = $1 AND l.sku_id = $2 AND d.status IN ('draft', 'in_transit')
UNION ALL
SELECT 5, d.id, concat_ws(' ', d.status, d.updated_at, to_jsonb(l))
  FROM deliveries d JOIN delivery_lines l ON l.delivery_id = d.id
 WHERE d.team_id = $1 AND l.sku_id = $2 AND d.status IN ('draft', 'packed', 'loaded')
UNION ALL
SELECT 6, d.id, concat_ws(' ', d.status, d.updated_at, to_jsonb(l))
  FROM stocktakes d JOIN stocktake_lines l ON l.stocktake_id = d.id
 WHERE d.team_id = $1 AND l.sku_id = $2 AND d.status = 'in_progress'
UNION ALL
SELECT 7, d.id, concat_ws(' ', d.status, d.updated_at, to_jsonb(l))
  FROM stock_adjustments d JOIN stock_adjustment_lines l ON l.adjustment_id = d.id
 WHERE d.team_id = $1 AND l.sku_id = $2 AND d.status = 'draft'
UNION ALL
SELECT 8, d.id, concat_ws(' ', d.status, d.updated_at, to_jsonb(l))
  FROM stock_returns d JOIN stock_return_lines l ON l.return_id = d.id
 WHERE d.team_id = $1 AND l.sku_id = $2 AND d.status = 'draft'
UNION ALL
SELECT 9, d.id, concat_ws(' ', d.status, d.updated_at, to_jsonb(l))
  FROM picks d JOIN pick_lines l ON l.pick_id = d.id
 WHERE d.team_id = $1 AND (l.sku_id = $2 OR d.kit_sku_id = $2)
   AND d.status IN ('draft', 'confirmed', 'picking', 'staged')
ORDER BY kind, document_id, state";

pub fn open_documents(
    conn: &mut PgConnection,
    team_id: Uuid,
    sku_id: Uuid,
) -> QueryResult<Vec<DocumentLine>> {
    let rows: Vec<DocumentRow> = diesel::sql_query(OPEN_DOCUMENTS)
        .bind::<SqlUuid, _>(team_id)
        .bind::<SqlUuid, _>(sku_id)
        .load(conn)?;
    Ok(rows
        .into_iter()
        .map(|row| DocumentLine {
            kind: usize::try_from(row.kind).unwrap_or_default(),
            document_id: row.document_id,
            state: row.state,
        })
        .collect())
}
