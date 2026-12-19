//! `document_sequences`. The table has no default business: every query names it.

use diesel::prelude::*;
use uuid::Uuid;

use super::{rows::row, schema::document_sequences};
use crate::domain::{
    numbering::{DEFAULT_PADDING, DocumentSequence, DocumentType},
    text_enum::TextEnum,
    time::Timestamp,
};

row! {
    struct SequenceRow in document_sequences for DocumentSequence {
        doc_type: DocumentType,
        prefix: String,
        padding: i32,
        next_value: i64,
    }
}

/// Adds the counters the business does not have yet.
pub fn insert_missing(conn: &mut PgConnection, team_id: Uuid, now: Timestamp) -> QueryResult<()> {
    let rows: Vec<_> = DocumentType::ALL
        .iter()
        .map(|kind| {
            (
                document_sequences::id.eq(Uuid::new_v4()),
                document_sequences::team_id.eq(team_id),
                document_sequences::doc_type.eq(*kind),
                document_sequences::prefix.eq(kind.default_prefix()),
                document_sequences::padding.eq(DEFAULT_PADDING),
                document_sequences::next_value.eq(1),
                document_sequences::created_at.eq(now),
                document_sequences::updated_at.eq(now),
            )
        })
        .collect();
    diesel::insert_into(document_sequences::table)
        .values(rows)
        .on_conflict((document_sequences::team_id, document_sequences::doc_type))
        .do_nothing()
        .execute(conn)?;
    Ok(())
}

/// Moves the counter on and returns it as it was before. The row stays locked until the
/// transaction ends, so numbers have no gaps and no doubles.
pub fn take_next(
    conn: &mut PgConnection,
    team_id: Uuid,
    kind: DocumentType,
    now: Timestamp,
) -> QueryResult<DocumentSequence> {
    let of_kind = document_sequences::table
        .filter(document_sequences::team_id.eq(team_id))
        .filter(document_sequences::doc_type.eq(kind));
    let mut taken: DocumentSequence = diesel::update(of_kind)
        .set((
            document_sequences::next_value.eq(document_sequences::next_value + 1),
            document_sequences::updated_at.eq(now),
        ))
        .returning(SequenceRow::as_returning())
        .get_result(conn)?
        .into();
    taken.next_value -= 1;
    Ok(taken)
}

pub fn list(conn: &mut PgConnection, team_id: Uuid) -> QueryResult<Vec<DocumentSequence>> {
    let rows = document_sequences::table
        .filter(document_sequences::team_id.eq(team_id))
        .order(document_sequences::doc_type)
        .select(SequenceRow::as_select())
        .load(conn)?;
    Ok(rows.into_iter().map(DocumentSequence::from).collect())
}

/// Writes the prefix and padding that differ from `before`. The counter itself never: another
/// document may have moved it on.
pub fn save_format(
    conn: &mut PgConnection,
    team_id: Uuid,
    before: &DocumentSequence,
    after: &DocumentSequence,
    now: Timestamp,
) -> QueryResult<()> {
    if before == after {
        return Ok(());
    }
    diesel::update(document_sequences::table)
        .filter(document_sequences::team_id.eq(team_id))
        .filter(document_sequences::doc_type.eq(after.doc_type))
        .set((
            (before.prefix != after.prefix).then(|| document_sequences::prefix.eq(&after.prefix)),
            (before.padding != after.padding)
                .then(|| document_sequences::padding.eq(after.padding)),
            document_sequences::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}
