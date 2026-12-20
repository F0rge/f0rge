//! `locations` and the insert of a `location_bins` row.

use diesel::{pg::Pg, prelude::*};
use uuid::Uuid;

use super::{
    functions::lower,
    schema::{location_bins, locations},
};
use crate::domain::{
    locations::{Location, LocationType, NewBin},
    time::Timestamp,
};

#[derive(Queryable, Selectable)]
#[diesel(table_name = locations)]
#[diesel(check_for_backend(Pg))]
struct LocationRow {
    id: Uuid,
    name: String,
    type_: LocationType,
    is_archived: bool,
    archived_at: Option<Timestamp>,
    created_at: Timestamp,
    updated_at: Timestamp,
}

impl From<LocationRow> for Location {
    fn from(row: LocationRow) -> Self {
        Self {
            id: row.id,
            name: row.name,
            kind: row.type_,
            is_archived: row.is_archived,
            archived_at: row.archived_at,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

pub fn list(conn: &mut PgConnection) -> QueryResult<Vec<Location>> {
    let rows = locations::table
        .order(locations::name)
        .select(LocationRow::as_select())
        .load(conn)?;
    Ok(rows.into_iter().map(Location::from).collect())
}

pub fn by_id(conn: &mut PgConnection, team_id: Uuid, id: Uuid) -> QueryResult<Option<Location>> {
    let found = locations::table
        .filter(locations::id.eq(id).and(locations::team_id.eq(team_id)))
        .select(LocationRow::as_select())
        .first(conn)
        .optional()?;
    Ok(found.map(Location::from))
}

pub fn count(conn: &mut PgConnection) -> QueryResult<i64> {
    locations::table.count().get_result(conn)
}

/// Whether another active location has this name, whatever its capitals.
pub fn active_name_taken(
    conn: &mut PgConnection,
    name: &str,
    except: Option<Uuid>,
) -> QueryResult<bool> {
    let mut same_name = locations::table
        .filter(lower(locations::name).eq(name.to_lowercase()))
        .filter(locations::is_archived.eq(false))
        .select(locations::id)
        .into_boxed();
    if let Some(id) = except {
        same_name = same_name.filter(locations::id.ne(id));
    }
    Ok(same_name.first::<Uuid>(conn).optional()?.is_some())
}

pub fn active_id_by_name_and_type(
    conn: &mut PgConnection,
    (name, kind): (&str, LocationType),
) -> QueryResult<Option<Uuid>> {
    locations::table
        .filter(lower(locations::name).eq(name.to_lowercase()))
        .filter(locations::type_.eq(kind))
        .filter(locations::is_archived.eq(false))
        .select(locations::id)
        .first(conn)
        .optional()
}

pub fn insert(
    conn: &mut PgConnection,
    name: &str,
    kind: LocationType,
    now: Timestamp,
) -> QueryResult<Location> {
    diesel::insert_into(locations::table)
        .values((
            locations::id.eq(Uuid::new_v4()),
            locations::name.eq(name),
            locations::type_.eq(kind),
            locations::is_archived.eq(false),
            locations::created_at.eq(now),
            locations::updated_at.eq(now),
        ))
        .returning(LocationRow::as_returning())
        .get_result(conn)
        .map(Location::from)
}

/// Writes the fields that differ from `before`, and no other: the row may have changed since
/// it was read. Call it only when one differs, because it moves `updated_at`.
pub fn save(
    conn: &mut PgConnection,
    before: &Location,
    location: &Location,
    now: Timestamp,
) -> QueryResult<Location> {
    diesel::update(locations::table.find(location.id))
        .set((
            (before.name != location.name).then(|| locations::name.eq(&location.name)),
            (before.is_archived != location.is_archived)
                .then(|| locations::is_archived.eq(location.is_archived)),
            (before.archived_at != location.archived_at)
                .then(|| locations::archived_at.eq(location.archived_at)),
            locations::updated_at.eq(now),
        ))
        .returning(LocationRow::as_returning())
        .get_result(conn)
        .map(Location::from)
}

pub fn insert_bin(conn: &mut PgConnection, bin: &NewBin, now: Timestamp) -> QueryResult<Uuid> {
    let id = Uuid::new_v4();
    diesel::insert_into(location_bins::table)
        .values((
            location_bins::id.eq(id),
            location_bins::location_id.eq(bin.location_id),
            location_bins::code.eq(&bin.code),
            location_bins::row_code.eq(&bin.row_code),
            location_bins::bay.eq(bin.bay),
            location_bins::level.eq(bin.level),
            location_bins::is_default.eq(bin.is_default),
            location_bins::is_archived.eq(false),
            location_bins::created_at.eq(now),
            location_bins::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(id)
}

/// Holds a location's stock still for the rest of the transaction. Whether it exists.
///
/// Movements share the lock with each other. Starting a count waits for them, so the
/// quantities it takes down are final.
pub fn lock_for_stocktake(
    conn: &mut PgConnection,
    team_id: Uuid,
    id: Uuid,
    starting: bool,
) -> QueryResult<bool> {
    let location = locations::table
        .filter(locations::id.eq(id).and(locations::team_id.eq(team_id)))
        .select(locations::id);
    let locked: Option<Uuid> = if starting {
        location.for_no_key_update().first(conn).optional()?
    } else {
        location.for_share().first(conn).optional()?
    };
    Ok(locked.is_some())
}
