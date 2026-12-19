//! Bins inside a location.

use std::collections::HashSet;

use uuid::Uuid;

use crate::{
    domain::{
        error::{Error, Found, Result},
        location_bins::{BinChange, LocationBin, grid_bin_code, normalize_row_code},
        locations::{Location, NewBin, floor_bin},
    },
    infrastructure::db::{OnIntegrity, Tx, location_bins, locations},
};

fn slot_taken() -> Error {
    Error::conflict("A bin already exists at this location")
}

fn location(tx: &mut Tx<'_>, id: Uuid) -> Result<Location> {
    let team_id = tx.team_id()?;
    locations::by_id(tx, team_id, id)?.found("Location not found")
}

fn open_location(tx: &mut Tx<'_>, id: Uuid) -> Result<Location> {
    let found = location(tx, id)?;
    if found.is_archived {
        return Err(Error::conflict("Cannot add bins to archived location"));
    }
    Ok(found)
}

/// The bin, when it is in this location.
fn bin_in(tx: &mut Tx<'_>, location_id: Uuid, bin_id: Uuid) -> Result<LocationBin> {
    let team_id = tx.team_id()?;
    location_bins::by_id(tx, team_id, bin_id)?
        .filter(|bin| bin.location_id == location_id)
        .found("Bin not found")
}

/// The default bin first, then by code.
pub fn list(tx: &mut Tx<'_>, location_id: Uuid) -> Result<Vec<LocationBin>> {
    location(tx, location_id)?;
    Ok(location_bins::list_by_location(tx, location_id)?)
}

pub fn create(
    tx: &mut Tx<'_>,
    location_id: Uuid,
    row_code: &str,
    bay: i32,
    level: i32,
) -> Result<LocationBin> {
    open_location(tx, location_id)?;
    let row_code = normalize_row_code(row_code)?;
    let bin = new_bin(location_id, &row_code, bay, level);
    let in_slot = only_bin_in_slot(tx, &bin)?;
    if in_slot.is_some_and(|other| !other.is_archived)
        || location_bins::active_code_taken(tx, location_id, &bin.code)?
    {
        return Err(slot_taken());
    }
    let now = tx.now();
    let id = tx
        .unit_of_work(|tx| Ok(locations::insert_bin(tx, &bin, now)?))
        .on_integrity(slot_taken)?;
    bin_in(tx, location_id, id)
}

/// Adds every bin of the grid that does not exist yet, archived or not. Returns all bins.
pub fn generate_grid(
    tx: &mut Tx<'_>,
    location_id: Uuid,
    rows: &[String],
    bays: i32,
    levels: i32,
) -> Result<Vec<LocationBin>> {
    open_location(tx, location_id)?;
    let rows = rows
        .iter()
        .map(|row| normalize_row_code(row))
        .collect::<Result<Vec<_>>>()?;
    let now = tx.now();
    tx.unit_of_work(|tx| {
        let mut seen = HashSet::new();
        for row_code in rows.iter().filter(|row| seen.insert(*row)) {
            for (bay, level) in
                (1..=bays).flat_map(|bay| (1..=levels).map(move |level| (bay, level)))
            {
                let bin = new_bin(location_id, row_code, bay, level);
                if only_bin_in_slot(tx, &bin)?.is_none() {
                    locations::insert_bin(tx, &bin, now)?;
                }
            }
        }
        Ok(())
    })
    .on_integrity(slot_taken)?;
    list(tx, location_id)
}

fn new_bin(location_id: Uuid, row_code: &str, bay: i32, level: i32) -> NewBin {
    NewBin {
        location_id,
        code: grid_bin_code(row_code, bay, level),
        row_code: row_code.to_owned(),
        bay,
        level,
        is_default: false,
    }
}

/// Python fails with a 500 here once an archived bin's slot was used again, because it then
/// finds two. Kept as it is.
fn only_bin_in_slot(tx: &mut Tx<'_>, bin: &NewBin) -> Result<Option<LocationBin>> {
    let slot = (bin.row_code.as_str(), bin.bay, bin.level);
    let mut found = location_bins::in_slot(tx, bin.location_id, slot)?;
    if found.len() > 1 {
        return Err(Error::internal("Several bins share one slot"));
    }
    Ok(found.pop())
}

pub fn update(
    tx: &mut Tx<'_>,
    location_id: Uuid,
    bin_id: Uuid,
    change: BinChange,
) -> Result<LocationBin> {
    location(tx, location_id)?;
    let mut before = bin_in(tx, location_id, bin_id)?;
    let mut bin = before.clone();
    let now = tx.now();
    match change.is_archived {
        Some(false) => {
            bin.is_archived = false;
            bin.archived_at = None;
        }
        Some(true) => {
            if bin.is_default && !bin.is_archived {
                return Err(Error::conflict(
                    "Cannot archive the default bin without assigning another",
                ));
            }
            bin.is_archived = true;
            bin.archived_at = Some(now);
            bin.is_default = false;
        }
        None => {}
    }
    if change.is_default == Some(false) && bin.is_default {
        return Err(Error::conflict(
            "Cannot clear default without assigning another",
        ));
    }
    if change.is_default == Some(true) {
        if bin.is_archived {
            return Err(Error::conflict("Archived bin cannot become default"));
        }
        // Python writes the change so far before it looks for the old default, outside the
        // step that answers 409: a taken slot is a 500 there.
        location_bins::save(tx, &before, &bin, now)?;
        before = bin.clone();
        bin.is_default = true;
        // One active default per location, so the old one goes first.
        if let Some(old) = location_bins::active_default(tx, location_id)?
            && old.id != bin.id
        {
            let cleared = LocationBin {
                is_default: false,
                ..old.clone()
            };
            location_bins::save(tx, &old, &cleared, now)?;
        }
    }
    tx.unit_of_work(|tx| Ok(location_bins::save(tx, &before, &bin, now)?))
        .on_integrity(slot_taken)?;
    bin_in(tx, location_id, bin_id)
}

/// The bin a movement uses: the one asked for, which must be at the location, or the default
/// bin, which is made when the location has no bin at all.
pub fn resolve_for_movement(
    tx: &mut Tx<'_>,
    location_id: Uuid,
    bin_id: Option<Uuid>,
    incoming: bool,
) -> Result<LocationBin> {
    let Some(bin_id) = bin_id else {
        return ensure_default_bin(tx, location_id);
    };
    let bin = bin_in(tx, location_id, bin_id)?;
    if incoming && bin.is_archived {
        return Err(Error::conflict("Cannot receive into archived bin"));
    }
    Ok(bin)
}

/// The active default bin of a location.
pub fn ensure_default_bin(tx: &mut Tx<'_>, location_id: Uuid) -> Result<LocationBin> {
    if let Some(bin) = location_bins::active_default(tx, location_id)? {
        return Ok(bin);
    }
    if location_bins::has_active(tx, location_id)? {
        return Err(Error::conflict("Location has no default bin"));
    }
    let now = tx.now();
    let id = locations::insert_bin(tx, &floor_bin(location_id), now)?;
    bin_in(tx, location_id, id)
}
