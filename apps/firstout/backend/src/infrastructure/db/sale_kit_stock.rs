use std::collections::HashMap;

use diesel::{PgConnection, prelude::*};
use rust_decimal::Decimal;
use uuid::Uuid;

use super::schema::{pick_allocations, pick_lines, picks, skus, transfer_lines, transfers};
use crate::domain::{
    sale_kit_stock::{DocumentPickSource, KitPick, PickLine, StagingTransfer, StagingTransferLine},
    time::Timestamp,
};

#[derive(Queryable)]
struct PickRow {
    id: Uuid,
    number: String,
    kit_sku_id: Option<Uuid>,
    kit_qty: Option<i32>,
    status: String,
    staging_location_id: Option<Uuid>,
    invoice_id: Option<Uuid>,
    sales_order_line_id: Option<Uuid>,
}

/// Locks only active picks covering the supplied layby SKU or order line keys.
pub fn lock_document_kit_picks(
    conn: &mut PgConnection,
    source: DocumentPickSource,
    id: Uuid,
    keys: &[Uuid],
) -> QueryResult<Vec<KitPick>> {
    let query = picks::table
        .filter(picks::source_type.eq(source.as_str()))
        .filter(picks::source_id.eq(id))
        .filter(picks::kit_sku_id.is_not_null())
        .filter(picks::status.eq_any(["confirmed", "picking", "staged"]))
        .order(picks::id)
        .select((
            picks::id,
            picks::number,
            picks::kit_sku_id,
            picks::kit_qty,
            picks::status,
            picks::staging_location_id,
            picks::invoice_id,
            picks::sales_order_line_id,
        ));
    let rows = match source {
        DocumentPickSource::Layby => query
            .filter(picks::kit_sku_id.eq_any(keys))
            .for_update()
            .load::<PickRow>(conn)?,
        DocumentPickSource::SalesOrder => query
            .filter(picks::sales_order_line_id.eq_any(keys))
            .for_update()
            .load::<PickRow>(conn)?,
    };
    let ids: Vec<_> = rows.iter().map(|row| row.id).collect();
    let mut lines = lines_for_picks(conn, &ids)?;
    Ok(rows
        .into_iter()
        .map(|row| KitPick {
            id: row.id,
            number: row.number,
            kit_sku_id: row.kit_sku_id,
            kit_qty: row.kit_qty,
            status: row.status,
            staging_location_id: row.staging_location_id,
            invoice_id: row.invoice_id,
            sales_order_line_id: row.sales_order_line_id,
            lines: lines.remove(&row.id).unwrap_or_default(),
        })
        .collect())
}

pub fn lines_for_picks(
    conn: &mut PgConnection,
    ids: &[Uuid],
) -> QueryResult<HashMap<Uuid, Vec<PickLine>>> {
    let rows = pick_lines::table
        .inner_join(skus::table.on(skus::id.eq(pick_lines::sku_id)))
        .filter(pick_lines::pick_id.eq_any(ids))
        .select((
            pick_lines::id,
            pick_lines::pick_id,
            pick_lines::sku_id,
            skus::our_ref,
            pick_lines::qty_needed,
        ))
        .load::<(Uuid, Uuid, Uuid, String, i32)>(conn)?;
    let line_ids: Vec<_> = rows.iter().map(|row| row.0).collect();
    let allocations = pick_allocations::table
        .filter(pick_allocations::pick_line_id.eq_any(line_ids))
        .select((
            pick_allocations::pick_line_id,
            pick_allocations::location_id,
            pick_allocations::qty,
        ))
        .load::<(Uuid, Uuid, i32)>(conn)?;
    let mut by_line: HashMap<_, Vec<_>> = HashMap::new();
    for (line, location, qty) in allocations {
        by_line.entry(line).or_default().push((location, qty));
    }
    let mut by_pick: HashMap<_, Vec<_>> = HashMap::new();
    for (line, pick, sku_id, sku_ref, qty_needed) in rows {
        by_pick.entry(pick).or_default().push(PickLine {
            sku_id,
            sku_ref,
            qty_needed,
            allocations: by_line.remove(&line).unwrap_or_default(),
        });
    }
    Ok(by_pick)
}

#[derive(Queryable)]
struct TransferRow {
    id: Uuid,
    pick_id: Option<Uuid>,
    from_location_id: Uuid,
    to_location_id: Uuid,
    status: String,
}

/// Reads transfers linked by the pick's ID, with their dispatched and received quantities.
pub fn list_by_pick_id(
    conn: &mut PgConnection,
    id: Uuid,
    lock: bool,
) -> QueryResult<Vec<StagingTransfer>> {
    Ok(list_by_pick_ids(conn, &[id], lock)?
        .remove(&id)
        .unwrap_or_default())
}

/// Batch staging data for pick lists and delivery checks. Lock in transfer-ID order.
pub fn list_by_pick_ids(
    conn: &mut PgConnection,
    pick_ids: &[Uuid],
    lock: bool,
) -> QueryResult<HashMap<Uuid, Vec<StagingTransfer>>> {
    if pick_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let query = transfers::table
        .filter(transfers::pick_id.eq_any(pick_ids))
        .select((
            transfers::id,
            transfers::pick_id,
            transfers::from_location_id,
            transfers::to_location_id,
            transfers::status,
        ));
    let rows = if lock {
        query
            .order(transfers::id)
            .for_update()
            .load::<TransferRow>(conn)?
    } else {
        query.load::<TransferRow>(conn)?
    };
    let ids: Vec<_> = rows.iter().map(|row| row.id).collect();
    let lines = transfer_lines::table
        .filter(transfer_lines::transfer_id.eq_any(ids))
        .select((
            transfer_lines::transfer_id,
            transfer_lines::sku_id,
            transfer_lines::qty_dispatched,
            transfer_lines::qty_received,
        ))
        .load::<(Uuid, Uuid, Decimal, Option<Decimal>)>(conn)?;
    let mut by_transfer: HashMap<_, Vec<_>> = HashMap::new();
    for (id, sku_id, qty_dispatched, qty_received) in lines {
        by_transfer
            .entry(id)
            .or_default()
            .push(StagingTransferLine {
                sku_id,
                qty_dispatched,
                qty_received,
            });
    }
    let mut by_pick = HashMap::<_, Vec<_>>::new();
    for row in rows {
        if let Some(pick_id) = row.pick_id {
            by_pick.entry(pick_id).or_default().push(StagingTransfer {
                id: row.id,
                from_location_id: row.from_location_id,
                to_location_id: row.to_location_id,
                status: row.status,
                lines: by_transfer.remove(&row.id).unwrap_or_default(),
            });
        }
    }
    Ok(by_pick)
}

pub fn link_invoice(
    conn: &mut PgConnection,
    pick: Uuid,
    invoice: Uuid,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(picks::table.find(pick))
        .set((picks::invoice_id.eq(invoice), picks::updated_at.eq(now)))
        .execute(conn)?;
    Ok(())
}
