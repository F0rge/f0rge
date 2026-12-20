//! Held sale rows, operation receipts and their ordered validation locks.

use diesel::{PgConnection, pg::Pg, prelude::*};
use serde_json::{Value, from_value, json};
use uuid::Uuid;

use super::{
    customers, locations, picks,
    schema::{
        customers as c, held_sale_operations as op, held_sales as h, locations as l, picks as p,
        skus as s,
    },
    skus,
};
use crate::domain::{
    customers::{Customer, WALK_IN_CUSTOMER_NAME},
    error::{Error, Result},
    held_sales::{HeldSale, Operation, Receipt},
    locations::{Location, LocationType},
    picks::PickRecord,
    skus::Sku,
    time::UtcTimestamp,
};

#[derive(Queryable, Selectable)]
#[diesel(table_name = h)]
#[diesel(check_for_backend(Pg))]
struct Row {
    id: Uuid,
    location_id: Uuid,
    customer_id: Option<Uuid>,
    customer_name: String,
    held_by_name: String,
    held_at: UtcTimestamp,
    expires_at: UtcTimestamp,
    version: i32,
    note: Option<String>,
    note_printed: Option<String>,
    note_internal: Option<String>,
    sales_staff_id: Option<Uuid>,
    quote_id: Option<Uuid>,
    estimated_total_inc_vat: Option<rust_decimal::Decimal>,
    pick_id: Option<Uuid>,
    linked_pick_ids: Value,
    lines: Value,
}

impl TryFrom<Row> for HeldSale {
    type Error = Error;

    fn try_from(row: Row) -> Result<Self> {
        Ok(Self {
            id: row.id,
            reference: Self::reference(row.id),
            location_id: row.location_id,
            customer_id: row.customer_id,
            customer_name: row.customer_name,
            held_by_name: row.held_by_name,
            held_at: row.held_at,
            expires_at: row.expires_at,
            version: row.version,
            note: row.note,
            note_printed: row.note_printed,
            note_internal: row.note_internal,
            sales_staff_id: row.sales_staff_id,
            quote_id: row.quote_id,
            estimated_total_inc_vat: row.estimated_total_inc_vat,
            pick_id: row.pick_id,
            linked_pick_ids: from_value(row.linked_pick_ids).map_err(Error::internal)?,
            lines: from_value(row.lines).map_err(Error::internal)?,
        })
    }
}

pub fn showroom(
    conn: &mut PgConnection,
    team: Uuid,
    id: Uuid,
    lock: bool,
) -> QueryResult<Option<Location>> {
    if lock {
        let locked = l::table
            .find(id)
            .filter(l::team_id.eq(team))
            .filter(l::type_.eq(LocationType::Showroom))
            .select(l::id)
            .for_no_key_update()
            .first::<Uuid>(conn)
            .optional()?;
        if locked.is_none() {
            return Ok(None);
        }
    }
    Ok(
        locations::by_id(conn, team, id)?
            .filter(|location| location.kind == LocationType::Showroom),
    )
}

pub fn customer(
    conn: &mut PgConnection,
    team: Uuid,
    id: Option<Uuid>,
) -> QueryResult<Option<Customer>> {
    let identity = c::table.filter(c::team_id.eq(team)).select(c::id);
    let id = match id {
        Some(id) => identity
            .filter(c::id.eq(id))
            .for_share()
            .first::<Uuid>(conn)
            .optional()?,
        None => identity
            .filter(c::name.eq(WALK_IN_CUSTOMER_NAME))
            .for_share()
            .first::<Uuid>(conn)
            .optional()?,
    };
    match id {
        Some(id) => customers::by_id(conn, team, id),
        None => Ok(None),
    }
}

pub fn shared_skus(conn: &mut PgConnection, team: Uuid, ids: &[Uuid]) -> QueryResult<Vec<Sku>> {
    let locked = s::table
        .filter(s::team_id.eq(team))
        .filter(s::id.eq_any(ids))
        .order(s::id)
        .select(s::id)
        .for_share()
        .load::<Uuid>(conn)?;
    skus::list_by_ids(conn, team, &locked)
}

pub fn shared_picks(
    conn: &mut PgConnection,
    team: Uuid,
    ids: &[Uuid],
) -> QueryResult<Vec<PickRecord>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let locked = p::table
        .filter(p::team_id.eq(team))
        .filter(p::id.eq_any(ids))
        .order(p::id)
        .select(p::id)
        .for_share()
        .load::<Uuid>(conn)?;
    picks::by_ids(conn, &locked)
}

pub fn list(
    conn: &mut PgConnection,
    team: Uuid,
    location: Uuid,
    now: UtcTimestamp,
) -> Result<Vec<HeldSale>> {
    h::table
        .filter(h::team_id.eq(team))
        .filter(h::location_id.eq(location))
        .filter(h::expires_at.gt(now))
        .order((h::expires_at, h::id))
        .select(Row::as_select())
        .load(conn)?
        .into_iter()
        .map(HeldSale::try_from)
        .collect()
}

pub fn get(
    conn: &mut PgConnection,
    team: Uuid,
    location: Uuid,
    id: Uuid,
) -> Result<Option<HeldSale>> {
    h::table
        .find(id)
        .filter(h::team_id.eq(team))
        .filter(h::location_id.eq(location))
        .select(Row::as_select())
        .first(conn)
        .optional()?
        .map(HeldSale::try_from)
        .transpose()
}

pub fn live_ids(
    conn: &mut PgConnection,
    team: Uuid,
    location: Uuid,
    now: UtcTimestamp,
) -> QueryResult<Vec<Uuid>> {
    h::table
        .filter(h::team_id.eq(team))
        .filter(h::location_id.eq(location))
        .filter(h::expires_at.gt(now))
        .select(h::id)
        .load(conn)
}

pub fn delete_expired(
    conn: &mut PgConnection,
    team: Uuid,
    now: UtcTimestamp,
) -> QueryResult<Vec<Uuid>> {
    diesel::delete(
        h::table
            .filter(h::team_id.eq(team))
            .filter(h::expires_at.le(now)),
    )
    .returning(h::id)
    .get_results(conn)
}

pub fn delete(
    conn: &mut PgConnection,
    team: Uuid,
    location: Uuid,
    ids: &[Uuid],
) -> QueryResult<()> {
    diesel::delete(
        h::table
            .filter(h::team_id.eq(team))
            .filter(h::location_id.eq(location))
            .filter(h::id.eq_any(ids)),
    )
    .execute(conn)?;
    Ok(())
}

pub fn insert(conn: &mut PgConnection, team: Uuid, sale: &HeldSale) -> Result<()> {
    let lines: Vec<_> = sale
        .lines
        .iter()
        .map(|line| {
            let mut stored = json!(line);
            stored["kept_qty"] = json!(line.kept_qty);
            stored
        })
        .collect();
    diesel::insert_into(h::table)
        .values((
            h::id.eq(sale.id),
            h::team_id.eq(team),
            h::location_id.eq(sale.location_id),
            h::customer_id.eq(sale.customer_id),
            h::customer_name.eq(&sale.customer_name),
            h::held_by_name.eq(&sale.held_by_name),
            h::held_at.eq(sale.held_at),
            h::expires_at.eq(sale.expires_at),
            h::version.eq(sale.version),
            h::note.eq(&sale.note),
            h::note_printed.eq(&sale.note_printed),
            h::note_internal.eq(&sale.note_internal),
            h::sales_staff_id.eq(sale.sales_staff_id),
            h::quote_id.eq(sale.quote_id),
            h::estimated_total_inc_vat.eq(sale.estimated_total_inc_vat),
            h::pick_id.eq(sale.pick_id),
            h::linked_pick_ids.eq(json!(&sale.linked_pick_ids)),
            h::lines.eq(json!(lines)),
        ))
        .execute(conn)
        .map_err(|error| {
            if matches!(
                error,
                diesel::result::Error::DatabaseError(
                    diesel::result::DatabaseErrorKind::UniqueViolation,
                    _
                )
            ) {
                Error::conflict("This held-sale ID is already in use")
            } else {
                error.into()
            }
        })?;
    Ok(())
}

pub fn update_note(conn: &mut PgConnection, team: Uuid, sale: &HeldSale) -> QueryResult<()> {
    diesel::update(h::table.find(sale.id).filter(h::team_id.eq(team)))
        .set((h::note.eq(&sale.note), h::version.eq(sale.version)))
        .execute(conn)?;
    Ok(())
}

pub fn receipt(
    conn: &mut PgConnection,
    team: Uuid,
    key: Operation,
    now: UtcTimestamp,
) -> QueryResult<Option<Receipt>> {
    let row = op::table
        .filter(op::team_id.eq(team))
        .filter(op::location_id.eq(key.location_id))
        .filter(op::actor_id.eq(key.actor_id))
        .filter(op::action.eq(key.action))
        .filter(op::operation_id.eq(key.id))
        .filter(op::expires_at.gt(now))
        .select((op::request_hash, op::held_sale_id, op::held_current_id))
        .first::<(String, Uuid, Option<Uuid>)>(conn)
        .optional()?;
    Ok(
        row.map(|(request_hash, held_sale_id, held_current_id)| Receipt {
            request_hash,
            held_sale_id,
            held_current_id,
        }),
    )
}

pub fn record(
    conn: &mut PgConnection,
    team: Uuid,
    key: Operation,
    receipt: &Receipt,
    until: UtcTimestamp,
) -> QueryResult<()> {
    diesel::insert_into(op::table)
        .values((
            op::id.eq(Uuid::new_v4()),
            op::team_id.eq(team),
            op::location_id.eq(key.location_id),
            op::actor_id.eq(key.actor_id),
            op::action.eq(key.action),
            op::operation_id.eq(key.id),
            op::request_hash.eq(&receipt.request_hash),
            op::held_sale_id.eq(receipt.held_sale_id),
            op::held_current_id.eq(receipt.held_current_id),
            op::expires_at.eq(until),
        ))
        .execute(conn)?;
    Ok(())
}

pub fn prune_receipts(
    conn: &mut PgConnection,
    team: Uuid,
    location: Uuid,
    now: UtcTimestamp,
) -> QueryResult<()> {
    diesel::delete(
        op::table
            .filter(op::team_id.eq(team))
            .filter(op::location_id.eq(location))
            .filter(op::expires_at.le(now)),
    )
    .execute(conn)?;
    Ok(())
}
