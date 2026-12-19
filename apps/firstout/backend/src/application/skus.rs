//! Products as other documents use them. Lane i-skus adds creating and editing.

use uuid::Uuid;

use crate::{
    domain::{error::Result, skus::Sku},
    infrastructure::db::{Tx, skus},
};

/// The lock order for archiving, kit changes and new business: the business's row first, then
/// the SKUs by ID. The first lock also covers kit lines that do not exist yet.
///
/// With no IDs it takes the first lock only. Returns the SKUs as they are now; use these, not
/// ones read before the lock.
pub fn lock(tx: &mut Tx<'_>, ids: &[Uuid]) -> Result<Vec<Sku>> {
    let team_id = tx.team_id()?;
    skus::lock_catalogue(tx, team_id)?;
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    Ok(skus::lock_by_ids(tx, team_id, ids)?)
}
