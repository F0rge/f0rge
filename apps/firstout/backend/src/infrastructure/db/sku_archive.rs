//! What archiving a SKU would meet: its stock and the open documents with it.

use diesel::{
    prelude::*,
    sql_types::{Integer, Text, Timestamp as SqlTimestamp, Uuid as SqlUuid},
};
use rust_decimal::Decimal;
use serde_json::value::RawValue;
use uuid::Uuid;

use super::{
    location_stock,
    schema::{bin_stock, location_stock as stock, locations},
};
use crate::domain::{
    python_text::json_column_text,
    sku_archive::{DocumentLine, StockSnapshot},
    time::Timestamp,
};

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
    status: String,
    #[diesel(sql_type = SqlTimestamp)]
    document_updated_at: Timestamp,
    #[diesel(sql_type = Text)]
    fields: String,
    #[diesel(sql_type = SqlTimestamp)]
    created_at: Timestamp,
    #[diesel(sql_type = SqlTimestamp)]
    updated_at: Timestamp,
}

/// Open documents that keep the SKU, one row per line. `kind` follows `DOCUMENT_KINDS`.
/// Only open commitments count. Keep the line projection in the order of the legacy
/// SQLAlchemy model columns. Cast NUMERIC values to text to preserve their scale in JSON. The array itself is read as text so nested JSON numbers retain their spelling.
const OPEN_DOCUMENTS: &str = "
SELECT 0 AS kind, d.id AS document_id, l.id AS line_id, d.status, d.updated_at AS document_updated_at,
       json_build_array(l.quote_id, l.sku_id, l.qty, l.unit_ex_vat::text, l.discount_percent::text,
                     l.description, l.notes, l.price_warning, l.team_id, l.id)::text AS fields,
       l.created_at, l.updated_at
  FROM quotes d JOIN quote_lines l ON l.quote_id = d.id
 WHERE d.team_id = $1 AND l.sku_id = $2 AND d.status IN ('draft', 'sent')
UNION ALL
SELECT 1, d.id, l.id, d.status, d.updated_at,
       json_build_array(l.sales_order_id, l.sku_id, l.qty, l.unit_ex_vat::text, l.discount_percent::text,
                     l.description, l.notes, l.price_warning, l.fulfillment_promise, l.held_qty,
                     l.hold_location_id, l.hold_unit_cost_zar::text, l.kit_hold, l.team_id, l.id)::text,
       l.created_at, l.updated_at
  FROM sales_orders d JOIN sales_order_lines l ON l.sales_order_id = d.id
 WHERE d.team_id = $1 AND l.sku_id = $2 AND NOT d.is_archive
   AND d.status IN ('draft', 'open', 'awaiting_stock')
UNION ALL
SELECT 2, d.id, l.id, d.status, d.updated_at,
       json_build_array(l.layby_id, l.sku_id, l.qty, l.unit_ex_vat::text, l.hold_unit_cost_zar::text,
                     l.kit_hold, l.team_id, l.id)::text,
       l.created_at, l.updated_at
  FROM laybys d JOIN layby_lines l ON l.layby_id = d.id
 WHERE d.team_id = $1 AND l.sku_id = $2 AND d.status IN ('open', 'ready')
UNION ALL
SELECT 3, d.id, l.id, d.status, d.updated_at,
       json_build_array(l.po_id, l.sku_id, l.supplier_code, l.description, l.notes, l.qty::text,
                     l.factory_unit_amount::text, l.unit_cost_zar::text, l.team_id, l.id)::text,
       l.created_at, l.updated_at
  FROM purchase_orders d JOIN po_lines l ON l.po_id = d.id
 WHERE d.team_id = $1 AND l.sku_id = $2 AND NOT d.is_archive
   AND d.status IN ('pending_approval', 'open', 'on_water', 'landed')
UNION ALL
SELECT 4, d.id, l.id, d.status, d.updated_at,
       json_build_array(l.transfer_id, l.sku_id, l.qty_dispatched::text, l.qty_received::text, l.from_bin_id,
                     l.to_bin_id, l.unit_cost_zar::text, l.team_id, l.id)::text,
       l.created_at, l.updated_at
  FROM transfers d JOIN transfer_lines l ON l.transfer_id = d.id
 WHERE d.team_id = $1 AND l.sku_id = $2 AND d.status IN ('draft', 'in_transit')
UNION ALL
SELECT 5, d.id, l.id, d.status, d.updated_at,
       json_build_array(l.delivery_id, l.sku_id, l.description, l.qty, l.sort_order, l.team_id, l.id)::text,
       l.created_at, l.updated_at
  FROM deliveries d JOIN delivery_lines l ON l.delivery_id = d.id
 WHERE d.team_id = $1 AND l.sku_id = $2 AND d.status IN ('draft', 'packed', 'loaded')
UNION ALL
SELECT 6, d.id, l.id, d.status, d.updated_at,
       json_build_array(l.stocktake_id, l.sku_id, l.expected_qty::text, l.counted_qty::text, l.team_id, l.id)::text,
       l.created_at, l.updated_at
  FROM stocktakes d JOIN stocktake_lines l ON l.stocktake_id = d.id
 WHERE d.team_id = $1 AND l.sku_id = $2 AND d.status = 'in_progress'
UNION ALL
SELECT 7, d.id, l.id, d.status, d.updated_at,
       json_build_array(l.adjustment_id, l.sku_id, l.qty_delta::text, l.unit_cost_zar::text, l.team_id, l.id)::text,
       l.created_at, l.updated_at
  FROM stock_adjustments d JOIN stock_adjustment_lines l ON l.adjustment_id = d.id
 WHERE d.team_id = $1 AND l.sku_id = $2 AND d.status = 'draft'
UNION ALL
SELECT 8, d.id, l.id, d.status, d.updated_at,
       json_build_array(l.return_id, l.invoice_line_id, l.sku_id, l.qty, l.team_id, l.id)::text,
       l.created_at, l.updated_at
  FROM stock_returns d JOIN stock_return_lines l ON l.return_id = d.id
 WHERE d.team_id = $1 AND l.sku_id = $2 AND d.status = 'draft'
UNION ALL
SELECT 9, d.id, l.id, d.status, d.updated_at,
       json_build_array(l.pick_id, l.sku_id, l.qty_needed, l.team_id, l.id)::text,
       l.created_at, l.updated_at
  FROM picks d JOIN pick_lines l ON l.pick_id = d.id
 WHERE d.team_id = $1 AND (l.sku_id = $2 OR d.kit_sku_id = $2)
   AND d.status IN ('draft', 'confirmed', 'picking', 'staged')
ORDER BY kind, document_id, line_id";

pub fn open_documents(
    conn: &mut PgConnection,
    team_id: Uuid,
    sku_id: Uuid,
) -> QueryResult<Vec<DocumentLine>> {
    let rows: Vec<DocumentRow> = diesel::sql_query(OPEN_DOCUMENTS)
        .bind::<SqlUuid, _>(team_id)
        .bind::<SqlUuid, _>(sku_id)
        .load(conn)?;
    rows.into_iter()
        .map(|row| {
            let kind = usize::try_from(row.kind)
                .map_err(|error| diesel::result::Error::DeserializationError(Box::new(error)))?;
            let json_error = |error| diesel::result::Error::DeserializationError(Box::new(error));
            let fields: Vec<&RawValue> = serde_json::from_str(&row.fields).map_err(json_error)?;
            let mut state = vec![
                row.document_id.to_string(),
                row.status,
                row.document_updated_at.python_text(),
            ];
            for field in fields {
                state.push(json_column_text(field).map_err(json_error)?);
            }
            state.extend([row.created_at.python_text(), row.updated_at.python_text()]);
            Ok(DocumentLine {
                kind,
                document_id: row.document_id,
                state,
            })
        })
        .collect()
}
