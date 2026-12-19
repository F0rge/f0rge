//! Document numbers.

use crate::{
    domain::{error::Result, numbering::DocumentType},
    infrastructure::db::{Tx, document_sequences},
};

/// The next number, such as `INV-0001`. Others wait for this transaction to end before they
/// get theirs; a rollback gives the number back.
pub fn allocate(tx: &mut Tx<'_>, kind: DocumentType) -> Result<String> {
    ensure_sequences(tx)?;
    let (team_id, now) = (tx.team_id()?, tx.now());
    Ok(document_sequences::take_next(tx, team_id, kind, now)?.next_number())
}

/// Starts a counter for every kind of document that has none.
pub fn ensure_sequences(tx: &mut Tx<'_>) -> Result<()> {
    let (team_id, now) = (tx.team_id()?, tx.now());
    Ok(document_sequences::insert_missing(tx, team_id, now)?)
}
