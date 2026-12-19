//! File and catalogue views of supplier proformas.

use uuid::Uuid;

use super::party_archive::require_active_supplier;
use crate::{
    domain::{
        error::{Error, Found, Result},
        proformas::{NewProforma, ProformaOption, ProformaResponse},
        suppliers::normalize_currency,
    },
    infrastructure::{
        db::{OnIntegrity, Tx, proformas},
        storage::already_exists,
    },
};

pub fn get(tx: &mut Tx<'_>, id: Uuid) -> Result<ProformaResponse> {
    proformas::get(tx, id, false)?.found("Proforma not found")
}

pub fn list(tx: &mut Tx<'_>, archived: bool) -> Result<Vec<ProformaResponse>> {
    Ok(proformas::list(tx, archived)?)
}

/// The proforma projection for record workspace hydration, including archived documents.
pub fn list_by_ids(tx: &mut Tx<'_>, ids: &[Uuid]) -> Result<Vec<ProformaResponse>> {
    Ok(proformas::by_ids(tx, ids)?)
}

pub fn options(tx: &mut Tx<'_>, supplier: Option<Uuid>) -> Result<Vec<ProformaOption>> {
    Ok(proformas::options(tx, supplier)?)
}

pub fn set_archived(tx: &mut Tx<'_>, id: Uuid, archived: bool) -> Result<ProformaResponse> {
    let row = proformas::get(tx, id, true)?.found("Proforma not found")?;
    if row.is_archived != archived {
        let now = *tx.now();
        proformas::set_archived(tx, id, archived, now)?;
    }
    tx.checkpoint()?;
    refresh_written_proforma(tx, id)
}

fn refresh_written_proforma(tx: &mut Tx<'_>, id: Uuid) -> Result<ProformaResponse> {
    proformas::get(tx, id, false)?
        .ok_or_else(|| Error::internal("Written proforma could not be reloaded"))
}

pub fn create(tx: &mut Tx<'_>, new: NewProforma<'_>, data: &[u8]) -> Result<ProformaResponse> {
    require_active_supplier(tx, new.supplier_id)?;
    if data.is_empty() {
        return Err(Error::validation("PDF file is required"));
    }
    let currency = normalize_currency(Some(new.currency));
    let id = file(
        tx,
        NewProforma {
            currency: &currency,
            ..new
        },
        "pdf",
        data,
        false,
    )?;
    tx.checkpoint()?;
    refresh_written_proforma(tx, id)
}

pub(super) fn exists_for_supplier(tx: &mut Tx<'_>, supplier: Uuid, invoice: &str) -> Result<bool> {
    match proformas::matching_invoice_numbers(tx, supplier, invoice)?.as_slice() {
        [] => Ok(false),
        [_] => Ok(true),
        _ => Err(Error::internal(
            "Multiple proformas match the supplier's invoice number",
        )),
    }
}

pub(super) fn duplicate() -> Error {
    Error::conflict("A proforma with this invoice number already exists for this supplier")
}

/// Store the original upload and insert its proforma. Intake has already validated the supplier.
pub(super) fn file(
    tx: &mut Tx<'_>,
    new: NewProforma<'_>,
    ext: &str,
    data: &[u8],
    from_intake: bool,
) -> Result<Uuid> {
    let id = Uuid::new_v4();
    let key = tx
        .ports()
        .storage
        .save(tx.team_id()?, &format!("proformas/{id}.{ext}"), data)
        .map_err(|error| {
            if already_exists(&error) {
                Error::conflict("Proforma file already exists")
            } else {
                error
            }
        })?;
    let now = *tx.now();
    if from_intake {
        tx.unit_of_work(|tx| Ok(proformas::insert(tx, id, &new, &key, now)?))
            .on_integrity(duplicate)?;
    } else {
        // Manual filing flushes before the Python handler's commit-time exception mapping.
        proformas::insert(tx, id, &new, &key, now)?;
        tx.unit_of_work(|_| Ok(())).on_integrity(duplicate)?;
    }
    Ok(id)
}
