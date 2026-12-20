//! Narrow till reads that do not need to load the surrounding catalogue.

use diesel::{PgConnection, prelude::*};
use uuid::Uuid;

use super::{customers, schema::customers as c};
use crate::domain::customers::{Customer, WALK_IN_CUSTOMER_NAME};

pub fn walk_in_customer(conn: &mut PgConnection, team_id: Uuid) -> QueryResult<Option<Customer>> {
    let id = c::table
        .filter(c::team_id.eq(team_id))
        .filter(c::name.eq(WALK_IN_CUSTOMER_NAME))
        .select(c::id)
        .first::<Uuid>(conn)
        .optional()?;
    match id {
        Some(id) => customers::by_id(conn, team_id, id),
        None => Ok(None),
    }
}
