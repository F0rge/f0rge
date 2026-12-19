//! `tenant_provisioning_attempts`, `tenant_invitations` and `clerk_webhook_events`, and the
//! directory queries that signing up needs.

use std::collections::BTreeSet;

use diesel::{dsl::exists, pg::Pg, prelude::*};
use uuid::Uuid;

use super::{
    functions::{hashtextextended, pg_advisory_xact_lock},
    schema::{
        clerk_webhook_events, materials, memberships, sku_categories, tenant_invitations,
        tenant_provisioning_attempts as attempts, users,
    },
};
use crate::domain::{
    tenant_signup::{Invitation, InvitationStatus, NewInvitation, SignupAttempt},
    time::Timestamp,
    users::SYSTEM_ROLE,
};

/// Waits for everyone else who uses the same key, until the transaction ends.
pub fn lock_key(conn: &mut PgConnection, key: &str) -> QueryResult<()> {
    diesel::select(pg_advisory_xact_lock(hashtextextended(key, 0))).execute(conn)?;
    Ok(())
}

// Attempts.

#[derive(Queryable, Selectable)]
#[diesel(table_name = attempts)]
#[diesel(check_for_backend(Pg))]
struct AttemptRow {
    id: Uuid,
    clerk_user_id: String,
    payload_digest: String,
    clerk_org_id: Option<String>,
    result_team_id: Option<Uuid>,
}

impl From<AttemptRow> for SignupAttempt {
    fn from(row: AttemptRow) -> Self {
        Self {
            id: row.id,
            clerk_user_id: row.clerk_user_id,
            payload_digest: row.payload_digest,
            clerk_org_id: row.clerk_org_id,
            result_team_id: row.result_team_id,
        }
    }
}

pub fn lock_attempt_for_slug(
    conn: &mut PgConnection,
    slug: &str,
) -> QueryResult<Option<SignupAttempt>> {
    let found = attempts::table
        .filter(attempts::slug.eq(slug))
        .select(AttemptRow::as_select())
        .for_update()
        .first(conn)
        .optional()?;
    Ok(found.map(SignupAttempt::from))
}

pub fn lock_attempt(conn: &mut PgConnection, id: Uuid) -> QueryResult<SignupAttempt> {
    attempts::table
        .find(id)
        .select(AttemptRow::as_select())
        .for_update()
        .first(conn)
        .map(SignupAttempt::from)
}

pub fn count_attempts(conn: &mut PgConnection, subject: &str) -> QueryResult<i64> {
    attempts::table
        .filter(attempts::clerk_user_id.eq(subject))
        .count()
        .get_result(conn)
}

pub fn insert_attempt(
    conn: &mut PgConnection,
    subject: &str,
    slug: &str,
    digest: &str,
    now: Timestamp,
) -> QueryResult<SignupAttempt> {
    diesel::insert_into(attempts::table)
        .values((
            attempts::id.eq(Uuid::new_v4()),
            attempts::clerk_user_id.eq(subject),
            attempts::slug.eq(slug),
            attempts::payload_digest.eq(digest),
            attempts::created_at.eq(now),
            attempts::updated_at.eq(now),
        ))
        .returning(AttemptRow::as_returning())
        .get_result(conn)
        .map(SignupAttempt::from)
}

pub fn set_attempt_organisation(
    conn: &mut PgConnection,
    id: Uuid,
    clerk_org_id: &str,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(attempts::table.find(id))
        .set((
            attempts::clerk_org_id.eq(clerk_org_id),
            attempts::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}

pub fn set_attempt_result(
    conn: &mut PgConnection,
    id: Uuid,
    team_id: Uuid,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(attempts::table.find(id))
        .set((
            attempts::result_team_id.eq(team_id),
            attempts::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}

// People and businesses. The email column compares without regard to capitals.

pub fn email_is_known(conn: &mut PgConnection, email: &str) -> QueryResult<bool> {
    let same = users::table.filter(users::email.eq(email));
    diesel::select(exists(same)).get_result(conn)
}

/// Whether someone with this address belongs to the business, also when disabled.
pub fn email_is_member(conn: &mut PgConnection, team_id: Uuid, email: &str) -> QueryResult<bool> {
    let same = memberships::table
        .inner_join(users::table.on(users::id.eq(memberships::user_id)))
        .filter(memberships::team_id.eq(team_id))
        .filter(users::email.eq(email));
    diesel::select(exists(same)).get_result(conn)
}

/// A person Clerk signs in, without a membership yet.
pub struct NewClerkUser<'a> {
    pub team_id: Uuid,
    pub email: &'a str,
    pub clerk_user_id: &'a str,
    pub display_name: &'a str,
    pub role: &'a str,
    pub password_hash: &'a str,
    pub default_location_id: Option<Uuid>,
}

pub fn insert_clerk_user(
    conn: &mut PgConnection,
    user: &NewClerkUser<'_>,
    now: Timestamp,
) -> QueryResult<Uuid> {
    let id = Uuid::new_v4();
    diesel::insert_into(users::table)
        .values((
            users::id.eq(id),
            users::team_id.eq(user.team_id),
            users::email.eq(user.email),
            users::clerk_user_id.eq(user.clerk_user_id),
            users::password_hash.eq(user.password_hash),
            users::display_name.eq(user.display_name),
            users::role.eq(user.role),
            users::is_disabled.eq(false),
            users::default_location_id.eq(user.default_location_id),
            users::created_at.eq(now),
            users::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(id)
}

pub fn count_members(conn: &mut PgConnection, team_id: Uuid) -> QueryResult<i64> {
    memberships::table
        .filter(memberships::team_id.eq(team_id))
        .filter(memberships::is_disabled.eq(false))
        .count()
        .get_result(conn)
}

/// People who can sign in to the business.
pub fn count_active_staff(conn: &mut PgConnection, team_id: Uuid) -> QueryResult<i64> {
    memberships::table
        .inner_join(users::table.on(users::id.eq(memberships::user_id)))
        .filter(memberships::team_id.eq(team_id))
        .filter(memberships::is_disabled.eq(false))
        .filter(users::is_disabled.eq(false))
        .filter(users::role.ne(SYSTEM_ROLE))
        .count()
        .get_result(conn)
}

pub fn lock_membership(
    conn: &mut PgConnection,
    team_id: Uuid,
    user_id: Uuid,
) -> QueryResult<Option<LockedMembership>> {
    let found: Option<(Uuid, bool, bool)> = memberships::table
        .filter(memberships::user_id.eq(user_id))
        .filter(memberships::team_id.eq(team_id))
        .select((
            memberships::id,
            memberships::is_legacy_home,
            memberships::is_disabled,
        ))
        .for_update()
        .first(conn)
        .optional()?;
    Ok(found.map(|(id, is_home, is_disabled)| LockedMembership {
        id,
        is_home,
        is_disabled,
    }))
}

pub struct LockedMembership {
    pub id: Uuid,
    pub is_home: bool,
    pub is_disabled: bool,
}

pub fn disable_membership(conn: &mut PgConnection, id: Uuid, now: Timestamp) -> QueryResult<()> {
    diesel::update(memberships::table.find(id))
        .set((
            memberships::is_disabled.eq(true),
            memberships::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}

// The lists a new business starts with.

pub fn insert_category(
    conn: &mut PgConnection,
    name: &str,
    shop_category: Option<&str>,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::insert_into(sku_categories::table)
        .values((
            sku_categories::id.eq(Uuid::new_v4()),
            sku_categories::name.eq(name),
            sku_categories::shop_category.eq(shop_category),
            sku_categories::is_archived.eq(false),
            sku_categories::created_at.eq(now),
            sku_categories::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}

pub fn insert_material(
    conn: &mut PgConnection,
    name: &str,
    family: &str,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::insert_into(materials::table)
        .values((
            materials::id.eq(Uuid::new_v4()),
            materials::name.eq(name),
            materials::family.eq(family),
            materials::is_archived.eq(false),
            materials::created_at.eq(now),
            materials::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}

// Invitations.

#[derive(Queryable, Selectable)]
#[diesel(table_name = tenant_invitations)]
#[diesel(check_for_backend(Pg))]
struct InvitationRow {
    id: Uuid,
    email: String,
    role: String,
    status: InvitationStatus,
    clerk_invitation_id: Option<String>,
    approved_keys: Option<Vec<Option<String>>>,
    reissued_from_id: Option<Uuid>,
    invited_by_user_id: Uuid,
}

impl From<InvitationRow> for Invitation {
    fn from(row: InvitationRow) -> Self {
        let keys = |keys: Vec<Option<String>>| keys.into_iter().flatten().collect();
        Self {
            id: row.id,
            email: row.email,
            role: row.role,
            status: row.status,
            clerk_invitation_id: row.clerk_invitation_id,
            approved_keys: row.approved_keys.map(keys),
            reissued_from_id: row.reissued_from_id,
            invited_by_user_id: row.invited_by_user_id,
        }
    }
}

/// The newest first.
pub fn list_invitations(conn: &mut PgConnection, team_id: Uuid) -> QueryResult<Vec<Invitation>> {
    let rows = tenant_invitations::table
        .filter(tenant_invitations::team_id.eq(team_id))
        .order(tenant_invitations::created_at.desc())
        .select(InvitationRow::as_select())
        .load(conn)?;
    Ok(rows.into_iter().map(Invitation::from).collect())
}

pub fn lock_invitation(
    conn: &mut PgConnection,
    team_id: Uuid,
    id: Uuid,
) -> QueryResult<Option<Invitation>> {
    let found = tenant_invitations::table
        .filter(tenant_invitations::id.eq(id))
        .filter(tenant_invitations::team_id.eq(team_id))
        .select(InvitationRow::as_select())
        .for_update()
        .first(conn)
        .optional()?;
    Ok(found.map(Invitation::from))
}

pub fn lock_pending_invitation(
    conn: &mut PgConnection,
    team_id: Uuid,
    email: &str,
) -> QueryResult<Option<Invitation>> {
    let found = tenant_invitations::table
        .filter(tenant_invitations::team_id.eq(team_id))
        .filter(tenant_invitations::email.eq(email))
        .filter(tenant_invitations::status.eq(InvitationStatus::Pending))
        .select(InvitationRow::as_select())
        .for_update()
        .first(conn)
        .optional()?;
    Ok(found.map(Invitation::from))
}

/// The pending invitation with this ID, or the one that replaced it.
pub fn lock_pending_successor(
    conn: &mut PgConnection,
    team_id: Uuid,
    email: &str,
    id: Uuid,
) -> QueryResult<Option<Invitation>> {
    let found = tenant_invitations::table
        .filter(
            tenant_invitations::id
                .eq(id)
                .or(tenant_invitations::reissued_from_id.is_not_distinct_from(Some(id))),
        )
        .filter(tenant_invitations::team_id.eq(team_id))
        .filter(tenant_invitations::email.eq(email))
        .filter(tenant_invitations::status.eq(InvitationStatus::Pending))
        .select(InvitationRow::as_select())
        .for_update()
        .first(conn)
        .optional()?;
    Ok(found.map(Invitation::from))
}

/// Withdrawn invitations to this address.
pub fn withdrawn_ids(
    conn: &mut PgConnection,
    team_id: Uuid,
    email: &str,
) -> QueryResult<Vec<Uuid>> {
    tenant_invitations::table
        .filter(tenant_invitations::team_id.eq(team_id))
        .filter(tenant_invitations::email.eq(email))
        .filter(tenant_invitations::status.eq(InvitationStatus::Revoked))
        .select(tenant_invitations::id)
        .load(conn)
}

/// Pending invitations that will add a person at Clerk.
pub fn count_pending(conn: &mut PgConnection, team_id: Uuid) -> QueryResult<i64> {
    tenant_invitations::table
        .filter(tenant_invitations::team_id.eq(team_id))
        .filter(tenant_invitations::status.eq(InvitationStatus::Pending))
        .filter(tenant_invitations::reissued_from_id.is_null())
        .count()
        .get_result(conn)
}

pub fn insert_invitation(
    conn: &mut PgConnection,
    team_id: Uuid,
    invitation: &NewInvitation,
    now: Timestamp,
) -> QueryResult<Uuid> {
    let id = Uuid::new_v4();
    let keys: &BTreeSet<String> = &invitation.approved_keys;
    diesel::insert_into(tenant_invitations::table)
        .values((
            tenant_invitations::id.eq(id),
            tenant_invitations::team_id.eq(team_id),
            tenant_invitations::email.eq(&invitation.email),
            tenant_invitations::role.eq(&invitation.role),
            tenant_invitations::status.eq(InvitationStatus::Pending),
            tenant_invitations::invited_by_user_id.eq(invitation.invited_by_user_id),
            tenant_invitations::approved_keys.eq(keys.iter().collect::<Vec<_>>()),
            tenant_invitations::reissued_from_id.eq(invitation.reissued_from_id),
            tenant_invitations::created_at.eq(now),
            tenant_invitations::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(id)
}

pub fn revoke_invitation(conn: &mut PgConnection, id: Uuid, now: Timestamp) -> QueryResult<()> {
    diesel::update(tenant_invitations::table.find(id))
        .set((
            tenant_invitations::status.eq(InvitationStatus::Revoked),
            tenant_invitations::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}

/// A trigger refuses this from code that does not say it checked the approval.
pub fn accept_invitation(conn: &mut PgConnection, id: Uuid, now: Timestamp) -> QueryResult<()> {
    diesel::sql_query("SELECT set_config('firstout.invitation_approval_writer', '1', true)")
        .execute(conn)?;
    diesel::update(tenant_invitations::table.find(id))
        .set((
            tenant_invitations::status.eq(InvitationStatus::Accepted),
            tenant_invitations::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}

/// How the invitation reached the person: an email from Clerk, or a membership they have.
pub fn set_delivery(
    conn: &mut PgConnection,
    invitation: &Invitation,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(tenant_invitations::table.find(invitation.id))
        .set((
            tenant_invitations::clerk_invitation_id.eq(&invitation.clerk_invitation_id),
            tenant_invitations::reissued_from_id.eq(invitation.reissued_from_id),
            tenant_invitations::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}

// Webhook events.

/// Whether the event is new. Nothing but its ID and type is kept.
pub fn remember_event(
    conn: &mut PgConnection,
    svix_id: &str,
    event_type: &str,
    now: Timestamp,
) -> QueryResult<bool> {
    let added = diesel::insert_into(clerk_webhook_events::table)
        .values((
            clerk_webhook_events::svix_id.eq(svix_id),
            clerk_webhook_events::event_type.eq(event_type),
            clerk_webhook_events::created_at.eq(now),
            clerk_webhook_events::updated_at.eq(now),
        ))
        .on_conflict_do_nothing()
        .execute(conn)?;
    Ok(added == 1)
}
