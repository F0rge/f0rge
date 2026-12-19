use diesel::prelude::*;
use uuid::Uuid;

use super::{functions::lower, schema::locations};

pub fn active_location(
    conn: &mut PgConnection,
    team: Uuid,
    name: &str,
) -> QueryResult<Option<Uuid>> {
    let mut matches = locations::table
        .filter(locations::team_id.eq(team))
        .filter(locations::is_archived.eq(false))
        .filter(lower(locations::name).eq(name.to_lowercase()))
        .select(locations::id)
        .limit(2)
        .load::<Uuid>(conn)?;
    if matches.len() > 1 {
        return Err(diesel::result::Error::QueryBuilderError(
            "Multiple active locations have the same name".into(),
        ));
    }
    Ok(matches.pop())
}
