//! `books_events`: append only.

use diesel::prelude::*;
use uuid::Uuid;

use super::schema::{books_events, memberships, users};
use crate::domain::{
    books_events::{BooksDocumentType, BooksEvent, BooksEventAction},
    time::Timestamp,
};

pub fn insert(
    conn: &mut PgConnection,
    (document_type, document_id): (BooksDocumentType, Uuid),
    action: BooksEventAction,
    actor_user_id: Option<Uuid>,
    note: Option<&str>,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::insert_into(books_events::table)
        .values((
            books_events::id.eq(Uuid::new_v4()),
            books_events::document_type.eq(document_type),
            books_events::document_id.eq(document_id),
            books_events::action.eq(action),
            books_events::actor_user_id.eq(actor_user_id),
            books_events::note.eq(note),
            books_events::created_at.eq(now),
        ))
        .execute(conn)
        .map(|_| ())
}

/// A document's history, oldest first. Actors are named only while they belong to the
/// business: `users` has no row-level policy.
pub fn list_for_document(
    conn: &mut PgConnection,
    team_id: Uuid,
    document_type: BooksDocumentType,
    document_id: Uuid,
) -> QueryResult<Vec<BooksEvent>> {
    type Row = (
        Uuid,
        BooksDocumentType,
        Uuid,
        BooksEventAction,
        Option<Uuid>,
        Option<String>,
        Option<String>,
        Timestamp,
    );
    let member = memberships::user_id
        .nullable()
        .eq(books_events::actor_user_id)
        .and(memberships::team_id.eq(team_id));
    let rows: Vec<Row> = books_events::table
        .left_join(memberships::table.on(member))
        .left_join(users::table.on(users::id.eq(memberships::user_id)))
        .filter(books_events::document_type.eq(document_type))
        .filter(books_events::document_id.eq(document_id))
        .order((books_events::created_at, books_events::id))
        .select((
            books_events::id,
            books_events::document_type,
            books_events::document_id,
            books_events::action,
            books_events::actor_user_id,
            users::email.nullable(),
            books_events::note,
            books_events::created_at,
        ))
        .load(conn)?;
    let event = |(id, document_type, document_id, action, actor_user_id, actor_email, note, at)| {
        BooksEvent {
            id,
            document_type,
            document_id,
            action,
            actor_user_id,
            actor_email,
            note,
            created_at: at,
        }
    };
    Ok(rows.into_iter().map(event).collect())
}
