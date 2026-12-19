//! `portal_access` and `portal_invitations` (no row-level security: every query names the
//! business or an exact secret), and `customer_portal_users` (tenant rows).

use diesel::{pg::Pg, prelude::*};
use uuid::Uuid;

use super::{
    functions::{hashtextextended, pg_advisory_xact_lock},
    schema::{customer_portal_users, customers, portal_access, portal_invitations, teams},
};
use crate::domain::{
    customers::{CustomerStanding, TRADE},
    portal::{NO_PASSWORD, NewPortalAccess, NewPortalInvitation, PortalAccess, PortalInvitation},
    time::Timestamp,
};

#[derive(Queryable, Selectable)]
#[diesel(table_name = portal_access)]
#[diesel(check_for_backend(Pg))]
struct AccessRow {
    id: Uuid,
    clerk_user_id: String,
    organisation_id: Uuid,
    portal_user_id: Uuid,
    customer_id: Uuid,
    customer_name: String,
    email: String,
    revoked_at: Option<Timestamp>,
}

impl From<AccessRow> for PortalAccess {
    fn from(row: AccessRow) -> Self {
        Self {
            id: row.id,
            clerk_user_id: row.clerk_user_id,
            organisation_id: row.organisation_id,
            portal_user_id: row.portal_user_id,
            customer_id: row.customer_id,
            customer_name: row.customer_name,
            email: row.email,
            revoked_at: row.revoked_at,
        }
    }
}

#[derive(Queryable, Selectable)]
#[diesel(table_name = portal_invitations)]
#[diesel(check_for_backend(Pg))]
struct InvitationRow {
    id: Uuid,
    organisation_id: Uuid,
    customer_id: Uuid,
    email: String,
    expires_at: Timestamp,
    used_at: Option<Timestamp>,
    revoked_at: Option<Timestamp>,
}

impl From<InvitationRow> for PortalInvitation {
    fn from(row: InvitationRow) -> Self {
        Self {
            id: row.id,
            organisation_id: row.organisation_id,
            customer_id: row.customer_id,
            email: row.email,
            expires_at: row.expires_at,
            used_at: row.used_at,
            revoked_at: row.revoked_at,
        }
    }
}

// Invitations.

pub fn insert_invitation(
    conn: &mut PgConnection,
    invite: &NewPortalInvitation,
    now: Timestamp,
) -> QueryResult<PortalInvitation> {
    diesel::insert_into(portal_invitations::table)
        .values((
            portal_invitations::id.eq(Uuid::new_v4()),
            portal_invitations::organisation_id.eq(invite.organisation_id),
            portal_invitations::customer_id.eq(invite.customer_id),
            portal_invitations::email.eq(&invite.email),
            portal_invitations::token_hash.eq(&invite.token_hash),
            portal_invitations::expires_at.eq(invite.expires_at),
            portal_invitations::invited_by_user_id.eq(invite.invited_by),
            portal_invitations::created_at.eq(now),
            portal_invitations::updated_at.eq(now),
        ))
        .returning(InvitationRow::as_returning())
        .get_result(conn)
        .map(PortalInvitation::from)
}

pub fn list_invitations(
    conn: &mut PgConnection,
    team_id: Uuid,
    customer_id: Uuid,
) -> QueryResult<Vec<PortalInvitation>> {
    let rows = portal_invitations::table
        .filter(portal_invitations::organisation_id.eq(team_id))
        .filter(portal_invitations::customer_id.eq(customer_id))
        .order(portal_invitations::created_at.desc())
        .select(InvitationRow::as_select())
        .load(conn)?;
    Ok(rows.into_iter().map(PortalInvitation::from).collect())
}

pub fn lock_invitation(
    conn: &mut PgConnection,
    team_id: Uuid,
    customer_id: Uuid,
    id: Uuid,
) -> QueryResult<Option<PortalInvitation>> {
    let found = portal_invitations::table
        .find(id)
        .filter(portal_invitations::organisation_id.eq(team_id))
        .filter(portal_invitations::customer_id.eq(customer_id))
        .select(InvitationRow::as_select())
        .for_update()
        .first(conn)
        .optional()?;
    Ok(found.map(PortalInvitation::from))
}

pub fn lock_invitation_by_token(
    conn: &mut PgConnection,
    token_hash: &str,
) -> QueryResult<Option<PortalInvitation>> {
    let found = portal_invitations::table
        .filter(portal_invitations::token_hash.eq(token_hash))
        .select(InvitationRow::as_select())
        .for_update()
        .first(conn)
        .optional()?;
    Ok(found.map(PortalInvitation::from))
}

pub fn revoke_invitation(conn: &mut PgConnection, id: Uuid, now: Timestamp) -> QueryResult<()> {
    diesel::update(portal_invitations::table.find(id))
        .set((
            portal_invitations::revoked_at.eq(now),
            portal_invitations::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}

pub fn use_invitation(
    conn: &mut PgConnection,
    id: Uuid,
    clerk_user_id: &str,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(portal_invitations::table.find(id))
        .set((
            portal_invitations::used_at.eq(now),
            portal_invitations::accepted_by_clerk_user_id.eq(clerk_user_id),
            portal_invitations::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}

// Access.

/// Two sign-ins of one person at one business wait for each other.
pub fn lock_subject(
    conn: &mut PgConnection,
    clerk_user_id: &str,
    team_id: Uuid,
) -> QueryResult<()> {
    let key = format!("portal:{clerk_user_id}:{team_id}");
    diesel::select(pg_advisory_xact_lock(hashtextextended(key, 0))).execute(conn)?;
    Ok(())
}

pub fn access_for_subject(
    conn: &mut PgConnection,
    id: Uuid,
    clerk_user_id: &str,
) -> QueryResult<Option<PortalAccess>> {
    let found = portal_access::table
        .find(id)
        .filter(portal_access::clerk_user_id.eq(clerk_user_id))
        .filter(portal_access::revoked_at.is_null())
        .select(AccessRow::as_select())
        .first(conn)
        .optional()?;
    Ok(found.map(PortalAccess::from))
}

/// Every active business that approved this person, by business name.
pub fn list_access_for_subject(
    conn: &mut PgConnection,
    clerk_user_id: &str,
) -> QueryResult<Vec<(PortalAccess, String)>> {
    let rows: Vec<(AccessRow, String)> = portal_access::table
        .inner_join(teams::table.on(teams::id.eq(portal_access::organisation_id)))
        .filter(portal_access::clerk_user_id.eq(clerk_user_id))
        .filter(portal_access::revoked_at.is_null())
        .filter(teams::status.eq("active"))
        .order(teams::name)
        .select((AccessRow::as_select(), teams::name))
        .load(conn)?;
    Ok(rows
        .into_iter()
        .map(|(access, name)| (access.into(), name))
        .collect())
}

pub fn list_access_for_customer(
    conn: &mut PgConnection,
    team_id: Uuid,
    customer_id: Uuid,
) -> QueryResult<Vec<PortalAccess>> {
    let rows = portal_access::table
        .filter(portal_access::organisation_id.eq(team_id))
        .filter(portal_access::customer_id.eq(customer_id))
        .select(AccessRow::as_select())
        .load(conn)?;
    Ok(rows.into_iter().map(PortalAccess::from).collect())
}

pub fn lock_access(
    conn: &mut PgConnection,
    team_id: Uuid,
    customer_id: Uuid,
    id: Uuid,
) -> QueryResult<Option<PortalAccess>> {
    let found = portal_access::table
        .find(id)
        .filter(portal_access::organisation_id.eq(team_id))
        .filter(portal_access::customer_id.eq(customer_id))
        .select(AccessRow::as_select())
        .for_update()
        .first(conn)
        .optional()?;
    Ok(found.map(PortalAccess::from))
}

pub fn lock_access_for_subject_in_team(
    conn: &mut PgConnection,
    clerk_user_id: &str,
    team_id: Uuid,
) -> QueryResult<Option<PortalAccess>> {
    let found = portal_access::table
        .filter(portal_access::clerk_user_id.eq(clerk_user_id))
        .filter(portal_access::organisation_id.eq(team_id))
        .select(AccessRow::as_select())
        .for_update()
        .first(conn)
        .optional()?;
    Ok(found.map(PortalAccess::from))
}

pub fn insert_access(
    conn: &mut PgConnection,
    access: &NewPortalAccess,
    portal_user_id: Uuid,
    now: Timestamp,
) -> QueryResult<PortalAccess> {
    diesel::insert_into(portal_access::table)
        .values((
            portal_access::id.eq(Uuid::new_v4()),
            portal_access::clerk_user_id.eq(&access.clerk_user_id),
            portal_access::organisation_id.eq(access.organisation_id),
            portal_access::portal_user_id.eq(portal_user_id),
            portal_access::customer_id.eq(access.customer_id),
            portal_access::customer_name.eq(&access.customer_name),
            portal_access::email.eq(&access.email),
            portal_access::created_at.eq(now),
            portal_access::updated_at.eq(now),
        ))
        .returning(AccessRow::as_returning())
        .get_result(conn)
        .map(PortalAccess::from)
}

pub fn revoke_access(conn: &mut PgConnection, id: Uuid, now: Timestamp) -> QueryResult<()> {
    diesel::update(portal_access::table.find(id))
        .set((
            portal_access::revoked_at.eq(now),
            portal_access::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}

pub fn restore_access(
    conn: &mut PgConnection,
    id: Uuid,
    email: &str,
    now: Timestamp,
) -> QueryResult<PortalAccess> {
    diesel::update(portal_access::table.find(id))
        .set((
            portal_access::revoked_at.eq(None::<Timestamp>),
            portal_access::email.eq(email),
            portal_access::updated_at.eq(now),
        ))
        .returning(AccessRow::as_returning())
        .get_result(conn)
        .map(PortalAccess::from)
}

// The customer's side, inside the tenant.

/// Whether the portal user is disabled, or `None` when it is not this customer's.
pub fn portal_user_disabled(
    conn: &mut PgConnection,
    team_id: Uuid,
    customer_id: Uuid,
    id: Uuid,
) -> QueryResult<Option<bool>> {
    customer_portal_users::table
        .find(id)
        .filter(customer_portal_users::team_id.eq(team_id))
        .filter(customer_portal_users::customer_id.eq(customer_id))
        .select(customer_portal_users::is_disabled)
        .first(conn)
        .optional()
}

pub fn portal_email_taken(
    conn: &mut PgConnection,
    team_id: Uuid,
    email: &str,
) -> QueryResult<bool> {
    let found: Option<Uuid> = customer_portal_users::table
        .filter(customer_portal_users::team_id.eq(team_id))
        .filter(customer_portal_users::email.eq(email))
        .select(customer_portal_users::id)
        .first(conn)
        .optional()?;
    Ok(found.is_some())
}

pub fn insert_portal_user(
    conn: &mut PgConnection,
    customer_id: Uuid,
    email: &str,
    now: Timestamp,
) -> QueryResult<Uuid> {
    let id = Uuid::new_v4();
    diesel::insert_into(customer_portal_users::table)
        .values((
            customer_portal_users::id.eq(id),
            customer_portal_users::customer_id.eq(customer_id),
            customer_portal_users::email.eq(email),
            customer_portal_users::password_hash.eq(NO_PASSWORD),
            customer_portal_users::is_disabled.eq(false),
            customer_portal_users::created_at.eq(now),
            customer_portal_users::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(id)
}

pub fn set_portal_user_disabled(
    conn: &mut PgConnection,
    id: Uuid,
    disabled: bool,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(customer_portal_users::table.find(id))
        .set((
            customer_portal_users::is_disabled.eq(disabled),
            customer_portal_users::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}

type Standing = (Uuid, String, String, bool);

pub fn customer_standing(
    conn: &mut PgConnection,
    team_id: Uuid,
    id: Uuid,
) -> QueryResult<Option<CustomerStanding>> {
    let found: Option<Standing> = customers::table
        .find(id)
        .filter(customers::team_id.eq(team_id))
        .select((
            customers::id,
            customers::name,
            customers::customer_type,
            customers::is_archived,
        ))
        .first(conn)
        .optional()?;
    Ok(
        found.map(|(id, name, customer_type, is_archived)| CustomerStanding {
            id,
            name,
            customer_type,
            is_archived,
        }),
    )
}

/// The trade customer's current name, when their portal user may still sign in.
pub fn active_customer_name(
    conn: &mut PgConnection,
    access: &PortalAccess,
) -> QueryResult<Option<String>> {
    customers::table
        .inner_join(
            customer_portal_users::table.on(customer_portal_users::customer_id.eq(customers::id)),
        )
        .filter(customers::team_id.eq(access.organisation_id))
        .filter(customers::id.eq(access.customer_id))
        .filter(customers::customer_type.eq(TRADE))
        .filter(customer_portal_users::id.eq(access.portal_user_id))
        .filter(customer_portal_users::team_id.eq(access.organisation_id))
        .filter(customer_portal_users::is_disabled.eq(false))
        .select(customers::name)
        .first(conn)
        .optional()
}

/// The walk-in customer of the till seed.
pub fn insert_named_customer_once(
    conn: &mut PgConnection,
    name: &str,
    now: Timestamp,
) -> QueryResult<()> {
    let exists: Option<Uuid> = customers::table
        .filter(customers::name.eq(name))
        .select(customers::id)
        .first(conn)
        .optional()?;
    if exists.is_none() {
        // Every other column has the database default Python's model declares.
        diesel::insert_into(customers::table)
            .values((
                customers::id.eq(Uuid::new_v4()),
                customers::name.eq(name),
                customers::created_at.eq(now),
                customers::updated_at.eq(now),
            ))
            .execute(conn)?;
    }
    Ok(())
}
