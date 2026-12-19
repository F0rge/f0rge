use std::collections::{BTreeMap, HashMap};

use diesel::{pg::Pg, prelude::*};
use uuid::Uuid;

use crate::domain::{
    picks::{Allocation, PickOrigin, PickRecord, PickSourceType, PickStatus},
    sale_kit_stock::KitPick,
    text_enum::TextEnum,
    time::Timestamp,
};

use super::{
    sale_kit_stock::lines_for_picks,
    schema::{customers, pick_allocations, pick_lines, picks, skus, transfers},
};

#[derive(Queryable, Selectable)]
#[diesel(table_name = picks)]
#[diesel(check_for_backend(Pg))]
struct PickRow {
    id: Uuid,
    number: String,
    source_type: PickSourceType,
    source_id: Option<Uuid>,
    kit_sku_id: Option<Uuid>,
    kit_qty: Option<i32>,
    status: PickStatus,
    staging_location_id: Option<Uuid>,
    customer_id: Option<Uuid>,
    invoice_id: Option<Uuid>,
    sales_order_line_id: Option<Uuid>,
    created_at: Timestamp,
    updated_at: Timestamp,
}

fn assemble(conn: &mut PgConnection, rows: Vec<PickRow>) -> QueryResult<Vec<PickRecord>> {
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let ids = rows.iter().map(|row| row.id).collect::<Vec<_>>();
    let mut lines = lines_for_picks(conn, &ids)?;
    Ok(rows
        .into_iter()
        .map(|row| PickRecord {
            pick: KitPick {
                id: row.id,
                number: row.number,
                kit_sku_id: row.kit_sku_id,
                kit_qty: row.kit_qty,
                status: row.status.as_str().into(),
                staging_location_id: row.staging_location_id,
                invoice_id: row.invoice_id,
                sales_order_line_id: row.sales_order_line_id,
                lines: lines.remove(&row.id).unwrap_or_default(),
            },
            source_type: row.source_type,
            source_id: row.source_id,
            status: row.status,
            customer_id: row.customer_id,
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
        .collect())
}

pub fn by_id(conn: &mut PgConnection, id: Uuid, lock: bool) -> QueryResult<Option<PickRecord>> {
    let query = picks::table.find(id).select(PickRow::as_select());
    let row = if lock {
        query.for_update().first(conn).optional()?
    } else {
        query.first(conn).optional()?
    };
    Ok(assemble(conn, row.into_iter().collect())?.pop())
}

pub fn lock(conn: &mut PgConnection, id: Uuid) -> QueryResult<Option<Uuid>> {
    picks::table
        .find(id)
        .select(picks::id)
        .for_update()
        .first(conn)
        .optional()
}

pub fn by_ids(conn: &mut PgConnection, ids: &[Uuid]) -> QueryResult<Vec<PickRecord>> {
    let rows = picks::table
        .filter(picks::id.eq_any(ids))
        .select(PickRow::as_select())
        .load(conn)?;
    assemble(conn, rows)
}

pub fn list(
    conn: &mut PgConnection,
    source: Option<PickSourceType>,
    open_only: bool,
    exclude: &[PickStatus],
) -> QueryResult<Vec<PickRecord>> {
    let mut query = picks::table.into_boxed::<Pg>();
    if let Some(source) = source {
        query = query.filter(picks::source_type.eq(source));
    }
    let mut stored = exclude.to_vec();
    if stored.contains(&PickStatus::Staged) && !stored.contains(&PickStatus::Picking) {
        stored.retain(|status| *status != PickStatus::Staged);
        let has_transfer = diesel::dsl::exists(
            transfers::table.filter(transfers::pick_id.eq(picks::id.nullable())),
        );
        query = query.filter(picks::status.ne(PickStatus::Staged).or(has_transfer));
    }
    if !stored.is_empty() {
        query = query.filter(picks::status.ne_all(stored));
    }
    if open_only {
        query = query
            .filter(picks::status.ne(PickStatus::Cancelled))
            .filter(picks::invoice_id.is_null());
    }
    let rows = query
        .order(picks::created_at.desc())
        .select(PickRow::as_select())
        .load(conn)?;
    assemble(conn, rows)
}

/// Lock all active picks relevant to the source before validating its staging.
pub fn lock_delivery_picks(
    conn: &mut PgConnection,
    sku_ids: &[Uuid],
    invoice: Option<Uuid>,
    layby: Option<Uuid>,
    order: Option<Uuid>,
) -> QueryResult<Vec<PickRecord>> {
    if sku_ids.is_empty() {
        return Ok(Vec::new());
    }
    // NULL parameters are used only for the absent source variants.
    use diesel::sql_types::{Nullable, Uuid as SqlUuid};
    let matching = diesel::sql_query(
        "SELECT id FROM picks WHERE kit_sku_id = ANY($1) AND status <> 'cancelled' AND (
            (source_type = 'layby' AND source_id = $3)
            OR (source_type = 'sales_order' AND source_id = $4)
            OR ($2 IS NOT NULL AND (
                invoice_id = $2 OR (source_type = 'invoice' AND source_id = $2)
                OR (source_type = 'layby' AND source_id IN (SELECT id FROM laybys WHERE invoice_id = $2))
                OR (source_type = 'sales_order' AND source_id IN (SELECT id FROM sales_orders WHERE invoice_id = $2))
            ))
            OR sales_order_line_id IN (
                SELECT id FROM sales_order_lines WHERE sales_order_id = $4 OR (
                    $4 IS NULL AND sales_order_id IN (SELECT id FROM sales_orders WHERE invoice_id = $2)
                )
            )
        ) ORDER BY id FOR UPDATE"
    ).bind::<diesel::sql_types::Array<SqlUuid>, _>(sku_ids)
        .bind::<Nullable<SqlUuid>, _>(invoice)
        .bind::<Nullable<SqlUuid>, _>(layby)
        .bind::<Nullable<SqlUuid>, _>(order);
    #[derive(QueryableByName)]
    struct Id {
        #[diesel(sql_type = SqlUuid)]
        id: Uuid,
    }
    let ids = matching
        .load::<Id>(conn)?
        .into_iter()
        .map(|row| row.id)
        .collect::<Vec<_>>();
    by_ids(conn, &ids)
}

pub fn active_for_order_line(conn: &mut PgConnection, id: Uuid) -> QueryResult<bool> {
    diesel::select(diesel::dsl::exists(
        picks::table
            .filter(picks::sales_order_line_id.eq(id))
            .filter(picks::status.ne(PickStatus::Cancelled)),
    ))
    .get_result(conn)
}

pub fn invoice_draft_exists(conn: &mut PgConnection, invoice: Uuid) -> QueryResult<bool> {
    diesel::select(diesel::dsl::exists(
        picks::table
            .filter(picks::invoice_id.eq(invoice))
            .filter(picks::source_type.eq(PickSourceType::Till))
            .filter(picks::kit_sku_id.is_null())
            .filter(picks::status.eq(PickStatus::Draft)),
    ))
    .get_result(conn)
}

pub fn sku_labels(
    conn: &mut PgConnection,
    ids: &[Uuid],
) -> QueryResult<HashMap<Uuid, (String, String)>> {
    skus::table
        .filter(skus::id.eq_any(ids))
        .select((skus::id, skus::our_ref, skus::name))
        .load::<(Uuid, String, String)>(conn)
        .map(|rows| {
            rows.into_iter()
                .map(|(id, code, name)| (id, (code, name)))
                .collect()
        })
}

pub fn customer_names(conn: &mut PgConnection, ids: &[Uuid]) -> QueryResult<HashMap<Uuid, String>> {
    customers::table
        .filter(customers::id.eq_any(ids))
        .select((customers::id, customers::name))
        .load::<(Uuid, String)>(conn)
        .map(|rows| rows.into_iter().collect())
}

pub fn insert(
    conn: &mut PgConnection,
    team: Uuid,
    number: &str,
    origin: &PickOrigin,
    allocations: &[Allocation],
    now: Timestamp,
) -> QueryResult<Uuid> {
    let id = Uuid::new_v4();
    diesel::insert_into(picks::table)
        .values((
            picks::id.eq(id),
            picks::team_id.eq(team),
            picks::number.eq(number),
            picks::source_type.eq(origin.source_type),
            picks::source_id.eq(origin.source_id),
            picks::kit_sku_id.eq(origin.kit_sku_id),
            picks::kit_qty.eq(origin.kit_qty),
            picks::status.eq(PickStatus::Draft),
            picks::customer_id.eq(origin.customer_id),
            picks::invoice_id.eq(origin.invoice_id),
            picks::sales_order_line_id.eq(origin.sales_order_line_id),
            picks::created_at.eq(now),
            picks::updated_at.eq(now),
        ))
        .execute(conn)?;
    for line in allocations {
        let line_id = Uuid::new_v4();
        diesel::insert_into(pick_lines::table)
            .values((
                pick_lines::id.eq(line_id),
                pick_lines::team_id.eq(team),
                pick_lines::pick_id.eq(id),
                pick_lines::sku_id.eq(line.sku_id),
                pick_lines::qty_needed.eq(line.qty_needed),
                pick_lines::created_at.eq(now),
                pick_lines::updated_at.eq(now),
            ))
            .execute(conn)?;
        insert_allocations(conn, team, line_id, &line.allocations, now)?;
    }
    Ok(id)
}

fn insert_allocations(
    conn: &mut PgConnection,
    team: Uuid,
    line: Uuid,
    allocations: &[(Uuid, i32)],
    now: Timestamp,
) -> QueryResult<()> {
    let rows = allocations
        .iter()
        .map(|&(location, qty)| {
            (
                pick_allocations::id.eq(Uuid::new_v4()),
                pick_allocations::team_id.eq(team),
                pick_allocations::pick_line_id.eq(line),
                pick_allocations::location_id.eq(location),
                pick_allocations::qty.eq(qty),
                pick_allocations::created_at.eq(now),
                pick_allocations::updated_at.eq(now),
            )
        })
        .collect::<Vec<_>>();
    diesel::insert_into(pick_allocations::table)
        .values(rows)
        .execute(conn)?;
    Ok(())
}

pub fn replace_allocations(
    conn: &mut PgConnection,
    team: Uuid,
    id: Uuid,
    allocations: &BTreeMap<Uuid, Vec<(Uuid, i32)>>,
    now: Timestamp,
) -> QueryResult<()> {
    let lines = pick_lines::table
        .filter(pick_lines::pick_id.eq(id))
        .select((pick_lines::id, pick_lines::sku_id))
        .load::<(Uuid, Uuid)>(conn)?;
    for (line, sku) in lines {
        diesel::delete(pick_allocations::table.filter(pick_allocations::pick_line_id.eq(line)))
            .execute(conn)?;
        insert_allocations(conn, team, line, &allocations[&sku], now)?;
    }
    Ok(())
}

pub fn save_status(
    conn: &mut PgConnection,
    id: Uuid,
    status: PickStatus,
    location: Option<Uuid>,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(picks::table.find(id))
        .set((
            picks::status.eq(status),
            picks::staging_location_id.eq(location),
            picks::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}
