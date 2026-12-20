use std::collections::BTreeMap;

use diesel::{pg::Pg, prelude::*};
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::domain::{
    quantity::Quantity,
    time::Timestamp,
    transfers::{TransferDraft, TransferLineResponse, TransferResponse, TransferStatus},
};

use super::schema::{locations, skus, transfer_lines, transfers, users};

#[derive(Queryable, Selectable)]
#[diesel(table_name = transfers)]
#[diesel(check_for_backend(Pg))]
struct TransferRow {
    id: Uuid,
    transfer_number: String,
    status: TransferStatus,
    from_location_id: Uuid,
    to_location_id: Uuid,
    notes: Option<String>,
    created_by_user_id: Uuid,
    dispatched_at: Option<Timestamp>,
    dispatched_by_user_id: Option<Uuid>,
    received_at: Option<Timestamp>,
    received_by_user_id: Option<Uuid>,
    received_display_name: Option<String>,
    pick_id: Option<Uuid>,
    created_at: Timestamp,
    updated_at: Timestamp,
}

#[derive(Queryable)]
struct LineRow {
    transfer_id: Uuid,
    id: Uuid,
    sku_id: Uuid,
    sku_our_ref: String,
    sku_name: String,
    qty_dispatched: Decimal,
    qty_received: Option<Decimal>,
    from_bin_id: Option<Uuid>,
    to_bin_id: Option<Uuid>,
    unit_cost_zar: Option<Decimal>,
}

fn assemble(conn: &mut PgConnection, rows: Vec<TransferRow>) -> QueryResult<Vec<TransferResponse>> {
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let ids = rows.iter().map(|row| row.id).collect::<Vec<_>>();
    let location_ids = rows
        .iter()
        .flat_map(|row| [row.from_location_id, row.to_location_id])
        .collect::<Vec<_>>();
    let names = locations::table
        .filter(locations::id.eq_any(location_ids))
        .select((locations::id, locations::name))
        .load::<(Uuid, String)>(conn)?
        .into_iter()
        .collect::<BTreeMap<_, _>>();
    let lines = transfer_lines::table
        .inner_join(skus::table.on(skus::id.eq(transfer_lines::sku_id)))
        .filter(transfer_lines::transfer_id.eq_any(ids))
        .select((
            transfer_lines::transfer_id,
            transfer_lines::id,
            transfer_lines::sku_id,
            skus::our_ref,
            skus::name,
            transfer_lines::qty_dispatched,
            transfer_lines::qty_received,
            transfer_lines::from_bin_id,
            transfer_lines::to_bin_id,
            transfer_lines::unit_cost_zar,
        ))
        .load::<LineRow>(conn)?;
    let mut by_transfer = BTreeMap::<_, Vec<_>>::new();
    for row in lines {
        by_transfer
            .entry(row.transfer_id)
            .or_default()
            .push(TransferLineResponse {
                id: row.id,
                sku_id: row.sku_id,
                sku_our_ref: row.sku_our_ref,
                sku_name: row.sku_name,
                qty_dispatched: Quantity(row.qty_dispatched),
                qty_received: row.qty_received.map(Quantity),
                from_bin_id: row.from_bin_id,
                to_bin_id: row.to_bin_id,
                unit_cost_zar: row.unit_cost_zar,
            });
    }
    rows.into_iter()
        .map(|row| {
            let name = |id| {
                names
                    .get(&id)
                    .cloned()
                    .ok_or(diesel::result::Error::NotFound)
            };
            Ok(TransferResponse {
                id: row.id,
                transfer_number: row.transfer_number,
                status: row.status,
                from_location_id: row.from_location_id,
                from_location_name: name(row.from_location_id)?,
                to_location_id: row.to_location_id,
                to_location_name: name(row.to_location_id)?,
                notes: row.notes,
                created_by_user_id: row.created_by_user_id,
                dispatched_at: row.dispatched_at,
                dispatched_by_user_id: row.dispatched_by_user_id,
                received_at: row.received_at,
                received_by_user_id: row.received_by_user_id,
                received_display_name: row.received_display_name,
                pick_id: row.pick_id,
                lines: by_transfer.remove(&row.id).unwrap_or_default(),
                created_at: row.created_at,
                updated_at: row.updated_at,
            })
        })
        .collect()
}

pub fn by_id(
    conn: &mut PgConnection,
    team: Uuid,
    id: Uuid,
    lock: bool,
) -> QueryResult<Option<TransferResponse>> {
    let query = transfers::table
        .filter(transfers::id.eq(id))
        .filter(transfers::team_id.eq(team))
        .select(TransferRow::as_select());
    let row = if lock {
        query.for_update().first(conn).optional()?
    } else {
        query.first(conn).optional()?
    };
    Ok(assemble(conn, row.into_iter().collect())?.pop())
}

pub fn list(
    conn: &mut PgConnection,
    status: Option<TransferStatus>,
    to_location_id: Option<Uuid>,
) -> QueryResult<Vec<TransferResponse>> {
    let mut query = transfers::table.into_boxed::<Pg>();
    if let Some(status) = status {
        query = query.filter(transfers::status.eq(status));
    }
    if let Some(location) = to_location_id {
        query = query.filter(transfers::to_location_id.eq(location));
    }
    let rows = query
        .order(transfers::created_at.desc())
        .select(TransferRow::as_select())
        .load(conn)?;
    assemble(conn, rows)
}

pub fn by_ids(conn: &mut PgConnection, ids: &[Uuid]) -> QueryResult<Vec<TransferResponse>> {
    let rows = transfers::table
        .filter(transfers::id.eq_any(ids))
        .select(TransferRow::as_select())
        .load(conn)?;
    assemble(conn, rows)
}

pub fn insert(
    conn: &mut PgConnection,
    team: Uuid,
    user: Uuid,
    number: &str,
    draft: TransferDraft,
    now: Timestamp,
) -> QueryResult<Uuid> {
    let id = Uuid::new_v4();
    diesel::insert_into(transfers::table)
        .values((
            transfers::id.eq(id),
            transfers::team_id.eq(team),
            transfers::transfer_number.eq(number),
            transfers::status.eq(TransferStatus::Draft),
            transfers::from_location_id.eq(draft.from_location_id),
            transfers::to_location_id.eq(draft.to_location_id),
            transfers::created_by_user_id.eq(user),
            transfers::pick_id.eq(draft.pick_id),
            transfers::notes.eq(draft.notes),
            transfers::created_at.eq(now),
            transfers::updated_at.eq(now),
        ))
        .execute(conn)?;
    let lines = draft
        .lines
        .into_iter()
        .map(|line| {
            (
                transfer_lines::id.eq(Uuid::new_v4()),
                transfer_lines::team_id.eq(team),
                transfer_lines::transfer_id.eq(id),
                transfer_lines::sku_id.eq(line.sku_id),
                transfer_lines::qty_dispatched.eq(line.qty),
                transfer_lines::from_bin_id.eq(line.from_bin_id),
                transfer_lines::to_bin_id.eq(line.to_bin_id),
                transfer_lines::created_at.eq(now),
                transfer_lines::updated_at.eq(now),
            )
        })
        .collect::<Vec<_>>();
    diesel::insert_into(transfer_lines::table)
        .values(lines)
        .execute(conn)?;
    Ok(id)
}

pub fn save_dispatch_cost(
    conn: &mut PgConnection,
    line: Uuid,
    cost: Decimal,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(transfer_lines::table.find(line))
        .set((
            transfer_lines::unit_cost_zar.eq(cost),
            transfer_lines::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}

pub fn save_received_qty(
    conn: &mut PgConnection,
    line: Uuid,
    qty: Decimal,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(transfer_lines::table.find(line))
        .set((
            transfer_lines::qty_received.eq(qty),
            transfer_lines::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}

pub fn mark_dispatched(
    conn: &mut PgConnection,
    id: Uuid,
    user: Uuid,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(transfers::table.find(id))
        .set((
            transfers::status.eq(TransferStatus::InTransit),
            transfers::dispatched_at.eq(now),
            transfers::dispatched_by_user_id.eq(user),
            transfers::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}

pub fn mark_received(
    conn: &mut PgConnection,
    id: Uuid,
    user: Uuid,
    name: String,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(transfers::table.find(id))
        .set((
            transfers::status.eq(TransferStatus::Received),
            transfers::received_at.eq(now),
            transfers::received_by_user_id.eq(user),
            transfers::received_display_name.eq(name),
            transfers::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}

pub fn mark_cancelled(conn: &mut PgConnection, id: Uuid, now: Timestamp) -> QueryResult<()> {
    diesel::update(transfers::table.find(id))
        .set((
            transfers::status.eq(TransferStatus::Cancelled),
            transfers::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}

pub fn display_name(conn: &mut PgConnection, id: Uuid) -> QueryResult<Option<String>> {
    let row = users::table
        .find(id)
        .select((users::display_name, users::email))
        .first::<(Option<String>, String)>(conn)
        .optional()?;
    Ok(row.map(|(display, email)| display.filter(|name| !name.is_empty()).unwrap_or(email)))
}

pub fn sku_exists(conn: &mut PgConnection, id: Uuid) -> QueryResult<bool> {
    diesel::select(diesel::dsl::exists(skus::table.find(id))).get_result(conn)
}
