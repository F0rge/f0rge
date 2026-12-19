//! Tenant-scoped stock return evidence.

use diesel::{PgConnection, prelude::*};
use uuid::Uuid;

use super::schema::stock_returns as s;

pub fn completed_for_credit(
    conn: &mut PgConnection,
    team: Uuid,
    invoice: Uuid,
    credit: Uuid,
) -> QueryResult<Option<Uuid>> {
    s::table
        .filter(s::team_id.eq(team))
        .filter(s::invoice_id.eq(invoice))
        .filter(s::credit_note_id.eq(credit))
        .filter(s::status.eq("completed"))
        .select(s::id)
        .first(conn)
        .optional()
}
