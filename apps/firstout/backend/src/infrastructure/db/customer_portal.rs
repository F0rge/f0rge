use diesel::{PgConnection, prelude::*};
use uuid::Uuid;

use super::schema::customer_portal_users as users;

/// Reads just the enabled user's binding. Tenant RLS and the explicit team filter both apply.
pub fn enabled_user(
    conn: &mut PgConnection,
    team: Uuid,
    id: Uuid,
) -> QueryResult<Option<(Uuid, String)>> {
    users::table
        .find(id)
        .filter(users::team_id.eq(team))
        .filter(users::is_disabled.eq(false))
        .select((users::customer_id, users::email))
        .first(conn)
        .optional()
}
