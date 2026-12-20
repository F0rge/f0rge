//! Persistence for the caller's one open basket per showroom.

use diesel::{PgConnection, pg::Pg, prelude::*};
use serde_json::{Value, from_value, json};
use uuid::Uuid;

use super::schema::{sku_bom_lines, skus, till_baskets as b};
use crate::domain::{
    error::{Error, Result},
    till_basket::{BasketRow, Cart},
    time::UtcTimestamp,
};

#[derive(Queryable, Selectable)]
#[diesel(table_name = b)]
#[diesel(check_for_backend(Pg))]
struct Row {
    id: Uuid,
    location_id: Uuid,
    customer_id: Option<Uuid>,
    note: Option<String>,
    note_printed: Option<String>,
    note_internal: Option<String>,
    sales_staff_id: Option<Uuid>,
    quote_id: Option<Uuid>,
    pick_id: Option<Uuid>,
    linked_pick_ids: Value,
    lines: Value,
    version: i32,
    last_operation_id: Option<Uuid>,
    updated_at: UtcTimestamp,
    expires_at: Option<UtcTimestamp>,
    expired_at: Option<UtcTimestamp>,
}

impl TryFrom<Row> for BasketRow {
    type Error = Error;

    fn try_from(row: Row) -> Result<Self> {
        Ok(Self {
            id: row.id,
            location_id: row.location_id,
            contents: Cart {
                customer_id: row.customer_id,
                note: row.note,
                note_printed: row.note_printed,
                note_internal: row.note_internal,
                sales_staff_id: row.sales_staff_id,
                quote_id: row.quote_id,
                pick_id: row.pick_id,
                linked_pick_ids: from_value(row.linked_pick_ids).map_err(Error::internal)?,
                lines: from_value(row.lines).map_err(Error::internal)?,
            },
            version: row.version,
            last_operation_id: row.last_operation_id,
            updated_at: row.updated_at,
            expires_at: row.expires_at,
            expired_at: row.expired_at,
        })
    }
}

pub enum OwnedAt {
    Id(Uuid),
    Location(Uuid),
}

pub fn owned(
    conn: &mut PgConnection,
    team: Uuid,
    user: Uuid,
    at: OwnedAt,
    lock: bool,
) -> Result<Option<BasketRow>> {
    let filter = b::table
        .filter(b::team_id.eq(team))
        .filter(b::user_id.eq(user));
    let found = match (at, lock) {
        (OwnedAt::Id(id), true) => filter
            .filter(b::id.eq(id))
            .select(Row::as_select())
            .for_update()
            .first(conn)
            .optional()?,
        (OwnedAt::Id(id), false) => filter
            .filter(b::id.eq(id))
            .select(Row::as_select())
            .first(conn)
            .optional()?,
        (OwnedAt::Location(id), true) => filter
            .filter(b::location_id.eq(id))
            .select(Row::as_select())
            .for_update()
            .first(conn)
            .optional()?,
        (OwnedAt::Location(id), false) => filter
            .filter(b::location_id.eq(id))
            .select(Row::as_select())
            .first(conn)
            .optional()?,
    };
    found.map(BasketRow::try_from).transpose()
}

pub fn ensure(conn: &mut PgConnection, team: Uuid, user: Uuid, location: Uuid) -> QueryResult<()> {
    diesel::insert_into(b::table)
        .values((
            b::id.eq(Uuid::new_v4()),
            b::team_id.eq(team),
            b::user_id.eq(user),
            b::location_id.eq(location),
            b::linked_pick_ids.eq(json!({})),
            b::lines.eq(json!([])),
        ))
        .on_conflict((b::team_id, b::location_id, b::user_id))
        .do_nothing()
        .execute(conn)?;
    Ok(())
}

pub fn save(conn: &mut PgConnection, team: Uuid, row: &BasketRow) -> QueryResult<()> {
    let cart = &row.contents;
    diesel::update(b::table.find(row.id).filter(b::team_id.eq(team)))
        .set((
            b::customer_id.eq(cart.customer_id),
            b::note.eq(&cart.note),
            b::note_printed.eq(&cart.note_printed),
            b::note_internal.eq(&cart.note_internal),
            b::sales_staff_id.eq(cart.sales_staff_id),
            b::quote_id.eq(cart.quote_id),
            b::pick_id.eq(cart.pick_id),
            b::linked_pick_ids.eq(json!(&cart.linked_pick_ids)),
            b::lines.eq(json!(&cart.lines)),
            b::version.eq(row.version),
            b::last_operation_id.eq(row.last_operation_id),
            b::updated_at.eq(row.updated_at),
            b::expires_at.eq(row.expires_at),
            b::expired_at.eq(row.expired_at),
        ))
        .execute(conn)?;
    Ok(())
}

pub fn empty_expired(conn: &mut PgConnection, team: Uuid, now: UtcTimestamp) -> QueryResult<()> {
    diesel::sql_query(
        "UPDATE till_baskets
            SET expired_at = expires_at, expires_at = NULL, lines = '[]', customer_id = NULL,
                note = NULL, note_printed = NULL, note_internal = NULL, sales_staff_id = NULL,
                quote_id = NULL, pick_id = NULL, linked_pick_ids = '{}', last_operation_id = NULL,
                version = version + 1, updated_at = $2
          WHERE id IN (SELECT id FROM till_baskets
                        WHERE team_id = $1 AND expires_at <= $2 AND jsonb_array_length(lines) > 0
                        ORDER BY id FOR UPDATE SKIP LOCKED)",
    )
    .bind::<diesel::sql_types::Uuid, _>(team)
    .bind::<diesel::sql_types::Timestamptz, _>(now)
    .execute(conn)?;
    Ok(())
}

pub fn reservation_exempt(
    conn: &mut PgConnection,
    team: Uuid,
    ids: &[Uuid],
) -> QueryResult<Vec<Uuid>> {
    let mut exempt = skus::table
        .filter(skus::team_id.eq(team))
        .filter(skus::id.eq_any(ids))
        .filter(skus::till_no_stock_required.eq(true))
        .select(skus::id)
        .load(conn)?;
    exempt.extend(
        sku_bom_lines::table
            .filter(sku_bom_lines::team_id.eq(team))
            .filter(sku_bom_lines::parent_sku_id.eq_any(ids))
            .select(sku_bom_lines::parent_sku_id)
            .load::<Uuid>(conn)?,
    );
    Ok(exempt)
}
