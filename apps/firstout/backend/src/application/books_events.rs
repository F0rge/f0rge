//! The history of books documents.

use uuid::Uuid;

use crate::{
    domain::{
        books_events::{BooksDocumentType, BooksEvent, BooksEventAction},
        error::Result,
    },
    infrastructure::db::{Tx, books_events},
};

/// Adds one line to a document's history, in the same transaction as the change itself.
/// `note` holds 512 characters at most.
pub fn record(
    tx: &mut Tx<'_>,
    document_type: BooksDocumentType,
    document_id: Uuid,
    action: BooksEventAction,
    actor_user_id: Option<Uuid>,
    note: Option<&str>,
) -> Result<()> {
    let now = tx.now();
    let document = (document_type, document_id);
    Ok(books_events::insert(
        tx,
        document,
        action,
        actor_user_id,
        note,
        now,
    )?)
}

pub fn list(
    tx: &mut Tx<'_>,
    document_type: BooksDocumentType,
    document_id: Uuid,
) -> Result<Vec<BooksEvent>> {
    let team_id = tx.team_id()?;
    Ok(books_events::list_for_document(
        tx,
        team_id,
        document_type,
        document_id,
    )?)
}
