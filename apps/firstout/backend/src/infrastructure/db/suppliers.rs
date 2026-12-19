//! `suppliers`: whether one takes new business. Lane i-parties adds the rest.

use diesel::prelude::*;
use uuid::Uuid;

use super::{rows::row, schema::suppliers};
use crate::domain::party_archive::SupplierStanding;

row! {
    struct StandingRow in suppliers for SupplierStanding {
        id: Uuid,
        name: String,
        is_archived: bool,
    }
}

pub fn standing(
    conn: &mut PgConnection,
    team_id: Uuid,
    id: Uuid,
) -> QueryResult<Option<SupplierStanding>> {
    let found = suppliers::table
        .find(id)
        .filter(suppliers::team_id.eq(team_id))
        .select(StandingRow::as_select())
        .first(conn)
        .optional()?;
    Ok(found.map(SupplierStanding::from))
}
