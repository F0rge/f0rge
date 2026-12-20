//! `unit_cost_audit`.

use std::collections::HashMap;

use diesel::{pg::Pg, prelude::*};
use rust_decimal::Decimal;
use uuid::Uuid;

use super::schema::{locations, unit_cost_audit, users};
use crate::domain::{
    cost_audit::{CostChange, UnitCostAuditResponse, UnitCostAuditSource},
    sku_overview::{SkuActivityEntry, source_label},
    time::{Timestamp, UtcTimestamp},
};

#[derive(Queryable, Selectable)]
#[diesel(table_name = unit_cost_audit)]
#[diesel(check_for_backend(Pg))]
struct AuditRow {
    id: Uuid,
    sku_id: Uuid,
    location_id: Option<Uuid>,
    po_id: Option<Uuid>,
    old_cost_zar: Option<Decimal>,
    new_cost_zar: Decimal,
    changed_by_user_id: Uuid,
    source: UnitCostAuditSource,
    note: Option<String>,
    created_at: UtcTimestamp,
}

pub fn insert(
    conn: &mut PgConnection,
    change: &CostChange<'_>,
    now: Timestamp,
) -> QueryResult<Uuid> {
    let id = Uuid::new_v4();
    let now = UtcTimestamp(now.and_utc());
    diesel::insert_into(unit_cost_audit::table)
        .values((
            unit_cost_audit::id.eq(id),
            unit_cost_audit::sku_id.eq(change.sku_id),
            unit_cost_audit::location_id.eq(change.location_id),
            unit_cost_audit::po_id.eq(change.order_line.map(|line| line.po_id)),
            unit_cost_audit::po_line_id.eq(change.order_line.map(|line| line.po_line_id)),
            unit_cost_audit::old_cost_zar.eq(change.old_cost_zar),
            unit_cost_audit::new_cost_zar.eq(change.new_cost_zar),
            unit_cost_audit::changed_by_user_id.eq(change.changed_by_user_id),
            unit_cost_audit::source.eq(change.source),
            unit_cost_audit::note.eq(change.note),
            unit_cost_audit::created_at.eq(now),
            unit_cost_audit::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(id)
}

/// Newest first. `users` has no policy, but only people who changed a cost here are joined.
pub fn list_for_sku(
    conn: &mut PgConnection,
    sku_id: Uuid,
    location_id: Option<Uuid>,
) -> QueryResult<Vec<UnitCostAuditResponse>> {
    let mut query = unit_cost_audit::table
        .inner_join(users::table.on(users::id.eq(unit_cost_audit::changed_by_user_id)))
        .left_join(locations::table.on(unit_cost_audit::location_id.eq(locations::id.nullable())))
        .filter(unit_cost_audit::sku_id.eq(sku_id))
        .order(unit_cost_audit::created_at.desc())
        .select((
            AuditRow::as_select(),
            locations::name.nullable(),
            users::email,
            users::display_name,
        ))
        .into_boxed();
    if let Some(location_id) = location_id {
        query = query.filter(unit_cost_audit::location_id.eq(location_id));
    }
    let rows: Vec<(AuditRow, Option<String>, String, Option<String>)> = query.load(conn)?;
    Ok(rows
        .into_iter()
        .map(
            |(row, location_name, email, display_name)| UnitCostAuditResponse {
                id: row.id,
                sku_id: row.sku_id,
                location_id: row.location_id,
                location_name,
                po_id: row.po_id,
                old_cost_zar: row.old_cost_zar,
                new_cost_zar: row.new_cost_zar,
                changed_by_user_id: row.changed_by_user_id,
                changed_by_email: email,
                changed_by_display_name: display_name,
                source: row.source,
                note: row.note,
                created_at: row.created_at.to_string(),
            },
        )
        .collect())
}

/// The newest entries of a SKU for its overview, with costs.
pub fn latest_for_sku(
    conn: &mut PgConnection,
    team_id: Uuid,
    sku_id: Uuid,
    limit: i64,
) -> QueryResult<Vec<SkuActivityEntry>> {
    let rows: Vec<(AuditRow, Option<String>)> = unit_cost_audit::table
        .left_join(locations::table.on(unit_cost_audit::location_id.eq(locations::id.nullable())))
        .filter(unit_cost_audit::team_id.eq(team_id))
        .filter(unit_cost_audit::sku_id.eq(sku_id))
        .order((
            unit_cost_audit::created_at.desc(),
            unit_cost_audit::id.desc(),
        ))
        .limit(limit)
        .select((AuditRow::as_select(), locations::name.nullable()))
        .load(conn)?;
    Ok(rows
        .into_iter()
        .map(|(row, location_name)| SkuActivityEntry {
            id: row.id,
            source: row.source,
            source_label: source_label(row.source),
            location_id: row.location_id,
            location_name,
            created_at: row.created_at,
            note: row.note,
            old_cost_zar: row.old_cost_zar,
            new_cost_zar: Some(row.new_cost_zar),
        })
        .collect())
}

/// The last cost a purchase gave each SKU, landed or received. A SKU never bought is not in
/// the map.
pub fn latest_landed_costs(
    conn: &mut PgConnection,
    sku_ids: &[Uuid],
) -> QueryResult<HashMap<Uuid, Decimal>> {
    if sku_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows: Vec<(Uuid, Decimal)> = unit_cost_audit::table
        .filter(unit_cost_audit::sku_id.eq_any(sku_ids))
        .filter(
            unit_cost_audit::source
                .eq_any([UnitCostAuditSource::Land, UnitCostAuditSource::Receive]),
        )
        .distinct_on(unit_cost_audit::sku_id)
        .order((unit_cost_audit::sku_id, unit_cost_audit::created_at.desc()))
        .select((unit_cost_audit::sku_id, unit_cost_audit::new_cost_zar))
        .load(conn)?;
    Ok(rows.into_iter().collect())
}
