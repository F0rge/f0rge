//! Taking a SKU out of the catalogue and back. Nothing is deleted.

use uuid::Uuid;

use super::skus;
use crate::{
    domain::{
        error::{Error, Result},
        sku_archive::{ArchiveImpact, Surroundings},
        sku_bom::connected,
        skus::Sku,
        time::UtcTimestamp,
    },
    infrastructure::db::{Tx, sku_archive, sku_bom, skus as rows},
};

/// What archiving the SKU would meet, or with `archive` false restoring it. Changes nothing.
///
/// Compare the fingerprint with the one the reviewer saw, after `skus::lock(tx, &[])`.
pub fn impact(tx: &mut Tx<'_>, sku_id: Uuid, archive: bool) -> Result<ArchiveImpact> {
    let sku = skus::find(tx, sku_id)?;
    let team_id = tx.team_id()?;
    let lines = connected(sku_id, sku_bom::list_all(tx, team_id)?);
    let related: Vec<Uuid> = lines
        .iter()
        .flat_map(|line| [line.parent_sku_id, line.component_sku_id])
        .collect();
    let related = rows::list_by_ids(tx, team_id, &related)?;
    let stock = sku_archive::stock(tx, team_id, sku_id)?;
    let documents = sku_archive::open_documents(tx, team_id, sku_id)?;
    let around = Surroundings {
        lines: &lines,
        skus: &related,
        stock: &stock,
        documents: &documents,
        now: UtcTimestamp(tx.now().and_utc()),
        auto_publish: tx.config().ops_commerce_auto_publish_enabled,
    };
    Ok(ArchiveImpact::new(&sku, archive, &around))
}

pub fn set_archived(tx: &mut Tx<'_>, sku_id: Uuid, archived: bool, actor: Uuid) -> Result<()> {
    let before = skus::lock(tx, &[sku_id])?;
    if let Some(reason) = impact(tx, sku_id, archived)?.reason {
        return Err(Error::conflict(reason));
    }
    let now = tx.now();
    for before in before {
        let sku = Sku {
            is_archived: archived,
            archived_at: archived.then_some(now),
            archived_by_id: archived.then_some(actor),
            ..before.clone()
        };
        rows::save(tx, &before, &sku, now)?;
    }
    Ok(())
}
