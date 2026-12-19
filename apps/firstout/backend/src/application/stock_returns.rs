//! Stock return evidence for callers that already own the transaction.

use uuid::Uuid;

use crate::{
    domain::error::Result,
    infrastructure::db::{Tx, stock_returns as db},
};

/// A storefront refund can use only a completed return tied to the same invoice and credit.
pub fn completed_for_credit(
    tx: &mut Tx<'_>,
    invoice_id: Uuid,
    credit_note_id: Uuid,
) -> Result<Option<Uuid>> {
    let team = tx.team_id()?;
    Ok(db::completed_for_credit(
        tx,
        team,
        invoice_id,
        credit_note_id,
    )?)
}
