//! The business's settings row. Lane i-company adds changing it.

use rust_decimal::Decimal;

use super::numbering;
use crate::{
    domain::{
        error::Result,
        team_settings::{DEFAULT_VAT_RATE, TeamSettings},
    },
    infrastructure::db::{Tx, team_settings},
};

/// `None` until someone needed the row: every value is then its default.
pub fn find(tx: &mut Tx<'_>) -> Result<Option<TeamSettings>> {
    let team_id = tx.team_id()?;
    Ok(team_settings::by_team(tx, team_id)?)
}

/// The settings row and initialized document sequences.
pub fn get_or_create(tx: &mut Tx<'_>) -> Result<TeamSettings> {
    let settings = get_or_create_defaults(tx)?;
    numbering::ensure_sequences(tx)?;
    Ok(settings)
}

/// The settings row, created with its defaults when missing.
///
/// Creating it commits the transaction up to here, as the Python does, and ends its locks.
/// Call it before taking a lock or writing anything.
pub(super) fn get_or_create_defaults(tx: &mut Tx<'_>) -> Result<TeamSettings> {
    let settings = match find(tx)? {
        Some(settings) => settings,
        None => {
            let (team_id, now) = (tx.team_id()?, tx.now());
            let created = team_settings::insert_default(tx, team_id, now)?;
            tx.checkpoint()?;
            created
        }
    };
    Ok(settings)
}

/// The VAT rate for anything priced today. Read only, and never creates the row.
pub fn current_vat_rate(tx: &mut Tx<'_>) -> Result<Decimal> {
    Ok(find(tx)?.map_or(DEFAULT_VAT_RATE, |settings| settings.vat_rate))
}
