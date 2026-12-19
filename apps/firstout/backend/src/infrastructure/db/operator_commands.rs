//! Reads and links across every business, for an operator's commands only. No request may
//! call these.

use diesel::{
    dsl::{exists, not},
    pg::Pg,
    prelude::*,
};
use uuid::Uuid;

use super::{
    directory::{MembershipRow, TeamRow, UserRow},
    schema::{customer_portal_users, memberships, portal_access, teams, users},
};
use crate::domain::{
    operator_commands::ImportedStaff,
    time::Timestamp,
    users::{Membership, SYSTEM_ROLE, Team, User},
};

pub fn all_teams(conn: &mut PgConnection) -> QueryResult<Vec<Team>> {
    let rows = teams::table.select(TeamRow::as_select()).load(conn)?;
    Ok(rows.into_iter().map(Team::from).collect())
}

/// Every person who is not disabled, except the system users.
pub fn enabled_people(conn: &mut PgConnection) -> QueryResult<Vec<User>> {
    let rows = users::table
        .filter(
            users::is_disabled
                .eq(false)
                .and(users::role.ne(SYSTEM_ROLE)),
        )
        .select(UserRow::as_select())
        .load(conn)?;
    Ok(rows.into_iter().map(User::from).collect())
}

pub fn all_memberships(conn: &mut PgConnection) -> QueryResult<Vec<Membership>> {
    let rows = memberships::table
        .select(MembershipRow::as_select())
        .load(conn)?;
    Ok(rows.into_iter().map(Membership::from).collect())
}

/// The enabled trade logins of one business, and how many of them nobody at Clerk can use.
pub fn count_portal_accounts(conn: &mut PgConnection, team_id: Uuid) -> QueryResult<(i64, i64)> {
    let enabled = customer_portal_users::table.filter(
        customer_portal_users::team_id
            .eq(team_id)
            .and(customer_portal_users::is_disabled.eq(false)),
    );
    let binding = portal_access::table.filter(
        portal_access::organisation_id
            .eq(team_id)
            .and(portal_access::portal_user_id.eq(customer_portal_users::id))
            .and(portal_access::customer_id.eq(customer_portal_users::customer_id))
            .and(portal_access::revoked_at.is_null()),
    );
    let unbound = enabled.filter(not(exists(binding)));
    Ok((
        enabled.count().get_result(conn)?,
        unbound.count().get_result(conn)?,
    ))
}

// Importing staff.

#[derive(Queryable, Selectable)]
#[diesel(table_name = users)]
#[diesel(check_for_backend(Pg))]
struct ImportedRow {
    id: Uuid,
    email: String,
    role: String,
    password_hash: String,
    is_disabled: bool,
    clerk_user_id: Option<String>,
}

impl From<ImportedRow> for ImportedStaff {
    fn from(row: ImportedRow) -> Self {
        Self {
            id: row.id,
            email: row.email,
            role: row.role,
            password_hash: row.password_hash,
            is_disabled: row.is_disabled,
            clerk_user_id: row.clerk_user_id,
        }
    }
}

pub fn staff_to_import(conn: &mut PgConnection, team_id: Uuid) -> QueryResult<Vec<ImportedStaff>> {
    let rows = users::table
        .filter(users::team_id.eq(team_id))
        .order(users::id)
        .select(ImportedRow::as_select())
        .load(conn)?;
    Ok(rows.into_iter().map(ImportedStaff::from).collect())
}

pub fn lock_staff_to_import(
    conn: &mut PgConnection,
    team_id: Uuid,
    user_id: Uuid,
) -> QueryResult<ImportedStaff> {
    let row = users::table
        .filter(users::id.eq(user_id).and(users::team_id.eq(team_id)))
        .select(ImportedRow::as_select())
        .for_update()
        .first(conn)?;
    Ok(row.into())
}

pub fn link_staff(
    conn: &mut PgConnection,
    user_id: Uuid,
    subject: &str,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(users::table.find(user_id))
        .set((users::clerk_user_id.eq(subject), users::updated_at.eq(now)))
        .execute(conn)?;
    Ok(())
}

pub fn lock_team_to_link(conn: &mut PgConnection, team_id: Uuid) -> QueryResult<Team> {
    let row = teams::table
        .find(team_id)
        .select(TeamRow::as_select())
        .for_update()
        .first(conn)?;
    Ok(row.into())
}

pub fn link_team(
    conn: &mut PgConnection,
    team_id: Uuid,
    clerk_org_id: &str,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(teams::table.find(team_id))
        .set((
            teams::clerk_org_id.eq(clerk_org_id),
            teams::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}

/// A person, their token version and the name of their own business.
pub fn everyone(conn: &mut PgConnection) -> QueryResult<Vec<(User, i32, String)>> {
    let rows: Vec<(UserRow, i32, String)> = users::table
        .inner_join(teams::table.on(teams::id.eq(users::team_id)))
        .order(users::id)
        .select((UserRow::as_select(), users::token_version, teams::name))
        .load(conn)?;
    Ok(rows
        .into_iter()
        .map(|(user, version, team)| (user.into(), version, team))
        .collect())
}
