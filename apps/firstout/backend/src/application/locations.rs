//! Shops and warehouses.

use uuid::Uuid;

use crate::{
    domain::{
        error::{Error, Found, Result},
        locations::{Location, LocationChange, LocationType, SEED_LOCATIONS, floor_bin},
    },
    infrastructure::db::{OnIntegrity, Tx, locations},
};

fn name_taken() -> Error {
    Error::conflict("A location with this name already exists")
}

pub fn list(tx: &mut Tx<'_>) -> Result<Vec<Location>> {
    Ok(locations::list(tx)?)
}

pub fn create(tx: &mut Tx<'_>, name: &str, kind: LocationType) -> Result<Location> {
    ensure_name_free(tx, name, None)?;
    // Another request may take the name after the check above.
    tx.unit_of_work(|tx| insert_with_floor_bin(tx, name, kind))
        .on_integrity(name_taken)
}

pub fn update(tx: &mut Tx<'_>, id: Uuid, change: &LocationChange) -> Result<Location> {
    let team_id = tx.team_id()?;
    let before = locations::by_id(tx, team_id, id)?.found("Location not found")?;
    let mut location = before.clone();
    if let Some(name) = &change.name {
        ensure_name_free(tx, name, Some(id))?;
        location.name.clone_from(name);
    }
    match change.is_archived {
        Some(true) => {
            location.is_archived = true;
            location.archived_at = Some(tx.now());
        }
        Some(false) => {
            ensure_name_free(tx, &location.name, Some(id))?;
            location.is_archived = false;
            location.archived_at = None;
        }
        None => {}
    }
    if location == before {
        return Ok(location);
    }
    let now = tx.now();
    tx.unit_of_work(|tx| Ok(locations::save(tx, &before, &location, now)?))
        .on_integrity(name_taken)
}

fn ensure_name_free(tx: &mut Tx<'_>, name: &str, except: Option<Uuid>) -> Result<()> {
    if locations::active_name_taken(tx, name, except)? {
        return Err(name_taken());
    }
    Ok(())
}

fn insert_with_floor_bin(tx: &mut Tx<'_>, name: &str, kind: LocationType) -> Result<Location> {
    let now = tx.now();
    let location = locations::insert(tx, name, kind, now)?;
    locations::insert_bin(tx, &floor_bin(location.id), now)?;
    Ok(location)
}

/// The home business's two locations, when it has none.
pub fn seed_if_empty(tx: &mut Tx<'_>) -> Result<()> {
    if locations::count(tx)? == 0 {
        for (name, kind) in SEED_LOCATIONS {
            insert_with_floor_bin(tx, name, kind)?;
        }
    }
    Ok(())
}

/// A default location a person may be given: one that exists and is not archived.
pub fn check_default(tx: &mut Tx<'_>, id: Option<Uuid>) -> Result<Option<Uuid>> {
    let team_id = tx.team_id()?;
    if let Some(id) = id
        && locations::by_id(tx, team_id, id)?
            .found("Location not found")?
            .is_archived
    {
        return Err(Error::validation("Location is archived"));
    }
    Ok(id)
}
