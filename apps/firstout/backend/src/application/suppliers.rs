//! Suppliers.

use uuid::Uuid;

use crate::{
    domain::{
        error::{Error, Found, Result},
        party_archive::PartyArchiveCounts,
        suppliers::{
            NewSupplier, Supplier, SupplierChange, SupplierSummary, normalize_address,
            normalize_currency, normalize_vat_number,
        },
        text::strip,
    },
    infrastructure::db::{OnIntegrity, Tx, suppliers},
};

fn name_taken() -> Error {
    Error::conflict("A supplier with this name already exists")
}

pub fn list(tx: &mut Tx<'_>, archived: bool) -> Result<Vec<Supplier>> {
    let team_id = tx.team_id()?;
    Ok(suppliers::list(tx, team_id, archived)?)
}

pub fn list_options(tx: &mut Tx<'_>, archived: Option<bool>) -> Result<Vec<SupplierSummary>> {
    let team_id = tx.team_id()?;
    Ok(suppliers::list_summaries(tx, team_id, archived)?)
}

/// In no particular order.
pub fn list_by_ids(tx: &mut Tx<'_>, ids: &[Uuid]) -> Result<Vec<Supplier>> {
    let team_id = tx.team_id()?;
    Ok(suppliers::list_by_ids(tx, team_id, ids)?)
}

pub fn archive_counts(tx: &mut Tx<'_>) -> Result<PartyArchiveCounts> {
    let team_id = tx.team_id()?;
    Ok(suppliers::archive_counts(tx, team_id)?)
}

pub fn get(tx: &mut Tx<'_>, id: Uuid) -> Result<Supplier> {
    let team_id = tx.team_id()?;
    suppliers::by_id(tx, team_id, id)?.found("Supplier not found")
}

pub fn set_archived(tx: &mut Tx<'_>, id: Uuid, is_archived: bool) -> Result<Supplier> {
    let before = get(tx, id)?;
    if before.is_archived == is_archived {
        return Ok(before);
    }
    let supplier = Supplier {
        is_archived,
        ..before.clone()
    };
    let now = tx.now();
    Ok(suppliers::save(tx, &before, &supplier, now)?)
}

pub fn create(tx: &mut Tx<'_>, new: &NewSupplier) -> Result<Supplier> {
    let team_id = tx.team_id()?;
    if suppliers::by_name(tx, team_id, &new.name)?.is_some() {
        return Err(name_taken());
    }
    let now = tx.now();
    let supplier = Supplier {
        id: Uuid::new_v4(),
        name: new.name.clone(),
        default_currency: normalize_currency(new.default_currency.as_deref()),
        vat_number: normalize_vat_number(new.vat_number.as_deref()),
        address: normalize_address(new.address.as_deref()),
        is_archived: false,
        created_at: now,
        updated_at: now,
    };
    // Python does not catch a name another request took since the check above: a 500.
    Ok(suppliers::insert(tx, &supplier)?)
}

pub fn update(tx: &mut Tx<'_>, id: Uuid, change: SupplierChange) -> Result<Supplier> {
    let before = get(tx, id)?;
    if before.is_archived {
        return Err(Error::conflict(
            "Restore the supplier before editing its account",
        ));
    }
    let mut supplier = before.clone();
    if let Some(name) = change.name {
        let name = strip(&name.unwrap_or_default()).to_owned();
        if name.is_empty() {
            return Err(Error::validation("Supplier name is required"));
        }
        let team_id = tx.team_id()?;
        let holder = suppliers::by_name(tx, team_id, &name)?;
        if holder.is_some_and(|holder| holder.id != id) {
            return Err(name_taken());
        }
        supplier.name = name;
    }
    if let Some(currency) = change.default_currency {
        let currency = currency.ok_or_else(|| Error::validation("Currency cannot be cleared"))?;
        supplier.default_currency = currency.to_uppercase();
    }
    if let Some(vat_number) = change.vat_number {
        supplier.vat_number = normalize_vat_number(vat_number.as_deref());
    }
    if let Some(address) = change.address {
        supplier.address = normalize_address(address.as_deref());
    }
    if supplier == before {
        return Ok(supplier);
    }
    let now = tx.now();
    tx.unit_of_work(|tx| Ok(suppliers::save(tx, &before, &supplier, now)?))
        .on_integrity(name_taken)
}
