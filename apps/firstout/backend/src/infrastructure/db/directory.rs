//! `users`, `teams` and `memberships`.
//!
//! These tables have no row-level security: signing in must find a person before any
//! business is known. So every query here says which business it means.

use diesel::{
    dsl::{AsSelect, auto_type, exists},
    pg::Pg,
    prelude::*,
};
use uuid::Uuid;

use super::schema::{memberships, teams, users};
use crate::domain::{
    time::Timestamp,
    users::{Membership, NewStaff, SYSTEM_ROLE, Team, User},
};

#[derive(Queryable, Selectable)]
#[diesel(table_name = users)]
#[diesel(check_for_backend(Pg))]
pub struct UserRow {
    id: Uuid,
    team_id: Uuid,
    email: String,
    display_name: Option<String>,
    role: String,
    is_disabled: bool,
    default_location_id: Option<Uuid>,
    clerk_user_id: Option<String>,
    staff_tab_session_id: Option<String>,
    staff_tab_digest: Option<String>,
}

impl From<UserRow> for User {
    fn from(row: UserRow) -> Self {
        Self {
            id: row.id,
            team_id: row.team_id,
            email: row.email,
            display_name: row.display_name,
            role: row.role,
            is_disabled: row.is_disabled,
            default_location_id: row.default_location_id,
            clerk_user_id: row.clerk_user_id,
            staff_tab_session_id: row.staff_tab_session_id,
            staff_tab_digest: row.staff_tab_digest,
        }
    }
}

#[derive(Queryable, Selectable)]
#[diesel(table_name = memberships)]
#[diesel(check_for_backend(Pg))]
pub struct MembershipRow {
    id: Uuid,
    user_id: Uuid,
    team_id: Uuid,
    role: String,
    is_disabled: bool,
    is_legacy_home: bool,
    default_location_id: Option<Uuid>,
}

impl From<MembershipRow> for Membership {
    fn from(row: MembershipRow) -> Self {
        Self {
            id: row.id,
            user_id: row.user_id,
            team_id: row.team_id,
            role: row.role,
            is_disabled: row.is_disabled,
            is_legacy_home: row.is_legacy_home,
            default_location_id: row.default_location_id,
        }
    }
}

#[derive(Queryable, Selectable)]
#[diesel(table_name = teams)]
#[diesel(check_for_backend(Pg))]
pub struct TeamRow {
    id: Uuid,
    name: String,
    slug: String,
    status: String,
    clerk_org_id: Option<String>,
}

impl From<TeamRow> for Team {
    fn from(row: TeamRow) -> Self {
        Self {
            id: row.id,
            name: row.name,
            slug: row.slug,
            status: row.status,
            clerk_org_id: row.clerk_org_id,
        }
    }
}

// Before sign-in: exact keys only, never a list.

pub fn user_by_id(conn: &mut PgConnection, id: Uuid) -> QueryResult<Option<User>> {
    let found = users::table
        .find(id)
        .select(UserRow::as_select())
        .first(conn)
        .optional()?;
    Ok(found.map(User::from))
}

pub fn user_by_clerk_subject(conn: &mut PgConnection, subject: &str) -> QueryResult<Option<User>> {
    let found = users::table
        .filter(users::clerk_user_id.eq(subject))
        .select(UserRow::as_select())
        .first(conn)
        .optional()?;
    Ok(found.map(User::from))
}

/// The membership and business a session acts in: the one with `clerk_org_id`, or the home
/// business when the caller names none.
pub fn membership_for_session(
    conn: &mut PgConnection,
    user: &User,
    clerk_org_id: Option<&str>,
) -> QueryResult<Option<(Membership, Team)>> {
    let mut query = memberships::table
        .inner_join(teams::table)
        .filter(memberships::user_id.eq(user.id))
        .select((MembershipRow::as_select(), TeamRow::as_select()))
        .into_boxed();
    query = match clerk_org_id {
        Some(org_id) => query.filter(teams::clerk_org_id.eq(org_id.to_owned())),
        None => query.filter(
            memberships::is_legacy_home
                .eq(true)
                .and(memberships::team_id.eq(user.team_id)),
        ),
    };
    let found: Option<(MembershipRow, TeamRow)> = query.first(conn).optional()?;
    Ok(found.map(|(member, team)| (member.into(), team.into())))
}

pub fn team_by_id(conn: &mut PgConnection, id: Uuid) -> QueryResult<Option<Team>> {
    let found = teams::table
        .find(id)
        .select(TeamRow::as_select())
        .first(conn)
        .optional()?;
    Ok(found.map(Team::from))
}

pub fn team_by_clerk_org(conn: &mut PgConnection, clerk_org_id: &str) -> QueryResult<Option<Team>> {
    let found = teams::table
        .filter(teams::clerk_org_id.eq(clerk_org_id))
        .select(TeamRow::as_select())
        .first(conn)
        .optional()?;
    Ok(found.map(Team::from))
}

/// The businesses a person may enter now.
pub fn active_memberships(
    conn: &mut PgConnection,
    user_id: Uuid,
) -> QueryResult<Vec<(Membership, Team)>> {
    let rows: Vec<(MembershipRow, TeamRow)> = memberships::table
        .inner_join(teams::table)
        .filter(memberships::user_id.eq(user_id))
        .filter(memberships::is_disabled.eq(false))
        .filter(teams::status.eq("active"))
        .select((MembershipRow::as_select(), TeamRow::as_select()))
        .load(conn)?;
    let entry = |(member, team): (MembershipRow, TeamRow)| (member.into(), team.into());
    Ok(rows.into_iter().map(entry).collect())
}

pub fn active_teams(conn: &mut PgConnection) -> QueryResult<Vec<Team>> {
    let rows = teams::table
        .filter(teams::status.eq("active"))
        .select(TeamRow::as_select())
        .load(conn)?;
    Ok(rows.into_iter().map(Team::from).collect())
}

// Within one business.

/// Serialises changes to staff, roles and invitations of a business.
///
/// `FOR NO KEY UPDATE` leaves foreign key checks free, so accepting an invitation can still
/// insert a user or membership.
pub fn lock_team(conn: &mut PgConnection, team_id: Uuid) -> QueryResult<()> {
    let locked = teams::table
        .find(team_id)
        .select(teams::id)
        .for_no_key_update();
    locked.first::<Uuid>(conn).optional().map(|_| ())
}

/// Keep one membership stable during the photo write.
pub fn lock_staff_membership(
    conn: &mut PgConnection,
    team_id: Uuid,
    user_id: Uuid,
) -> QueryResult<Option<Uuid>> {
    memberships::table
        .filter(memberships::team_id.eq(team_id))
        .filter(memberships::user_id.eq(user_id))
        .select(memberships::user_id)
        .for_share()
        .first(conn)
        .optional()
}

/// The shared form of `lock_team`: readers pass each other and wait for a change.
pub fn lock_team_shared(conn: &mut PgConnection, team_id: Uuid) -> QueryResult<()> {
    let locked = teams::table.find(team_id).select(teams::id).for_share();
    locked.first::<Uuid>(conn).optional().map(|_| ())
}

type Colleague = (UserRow, MembershipRow, TeamRow);

/// A person, their membership of `team_id` and their own home business.
#[auto_type(no_type_alias)]
fn colleagues(team_id: Uuid) -> _ {
    let columns: (
        AsSelect<UserRow, Pg>,
        AsSelect<MembershipRow, Pg>,
        AsSelect<TeamRow, Pg>,
    ) = (
        UserRow::as_select(),
        MembershipRow::as_select(),
        TeamRow::as_select(),
    );
    users::table
        .inner_join(memberships::table.on(memberships::user_id.eq(users::id)))
        .inner_join(teams::table.on(teams::id.eq(users::team_id)))
        .filter(memberships::team_id.eq(team_id))
        .select(columns)
}

fn colleague((user, member, home): Colleague) -> (User, Membership, Team) {
    (user.into(), member.into(), home.into())
}

pub fn colleague_by_id(
    conn: &mut PgConnection,
    team_id: Uuid,
    user_id: Uuid,
) -> QueryResult<Option<(User, Membership, Team)>> {
    let found = colleagues(team_id)
        .filter(users::id.eq(user_id))
        .first(conn)
        .optional()?;
    Ok(found.map(colleague))
}

/// Everyone but the system users, by email.
pub fn list_colleagues(
    conn: &mut PgConnection,
    team_id: Uuid,
) -> QueryResult<Vec<(User, Membership, Team)>> {
    let rows: Vec<Colleague> = colleagues(team_id)
        .filter(users::role.ne(SYSTEM_ROLE))
        .order(users::email)
        .load(conn)?;
    Ok(rows.into_iter().map(colleague).collect())
}

pub fn list_colleagues_by_ids(
    conn: &mut PgConnection,
    team_id: Uuid,
    ids: &[Uuid],
) -> QueryResult<Vec<(User, Membership, Team)>> {
    let rows: Vec<Colleague> = colleagues(team_id)
        .filter(users::id.eq_any(ids).and(users::role.ne(SYSTEM_ROLE)))
        .load(conn)?;
    Ok(rows.into_iter().map(colleague).collect())
}

/// The role a colleague holds now, or `None` when they, their membership or the business
/// is no longer active. Read again after `lock_team`, whatever the request loaded before.
pub fn current_role(
    conn: &mut PgConnection,
    team_id: Uuid,
    user_id: Uuid,
) -> QueryResult<Option<String>> {
    let found: Option<(bool, String, String)> = memberships::table
        .inner_join(users::table.on(users::id.eq(memberships::user_id)))
        .inner_join(teams::table.on(teams::id.eq(memberships::team_id)))
        .filter(
            memberships::team_id
                .eq(team_id)
                .and(memberships::user_id.eq(user_id))
                .and(memberships::is_disabled.eq(false))
                .and(users::is_disabled.eq(false))
                .and(users::role.ne(SYSTEM_ROLE))
                .and(teams::status.eq("active")),
        )
        .select((memberships::is_legacy_home, users::role, memberships::role))
        .first(conn)
        .optional()?;
    Ok(found.map(|(home, user_role, member_role)| if home { user_role } else { member_role }))
}

/// How many people hold one of these roles in the business.
pub fn count_holders(
    conn: &mut PgConnection,
    team_id: Uuid,
    roles: &[String],
    active_only: bool,
) -> QueryResult<i64> {
    let mut query = memberships::table
        .inner_join(users::table.on(users::id.eq(memberships::user_id)))
        .filter(memberships::team_id.eq(team_id))
        .filter(
            memberships::is_legacy_home
                .eq(true)
                .and(users::role.eq_any(roles.to_vec()))
                .or(memberships::is_legacy_home
                    .eq(false)
                    .and(memberships::role.eq_any(roles.to_vec()))),
        )
        .count()
        .into_boxed();
    if active_only {
        query = query.filter(
            users::is_disabled
                .eq(false)
                .and(memberships::is_disabled.eq(false)),
        );
    }
    query.get_result(conn)
}

/// Writes the fields staff administration changed on a person, and no other: `before` may
/// be older than the row.
pub fn save_user(
    conn: &mut PgConnection,
    before: &User,
    user: &User,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(users::table.find(user.id))
        .set((
            (before.display_name != user.display_name)
                .then(|| users::display_name.eq(&user.display_name)),
            (before.role != user.role).then(|| users::role.eq(&user.role)),
            (before.default_location_id != user.default_location_id)
                .then(|| users::default_location_id.eq(user.default_location_id)),
            users::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}

/// Writes the changed fields only, like `save_user`.
pub fn save_membership(
    conn: &mut PgConnection,
    before: &Membership,
    member: &Membership,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(memberships::table.find(member.id))
        .set((
            (before.role != member.role).then(|| memberships::role.eq(&member.role)),
            (before.is_disabled != member.is_disabled)
                .then(|| memberships::is_disabled.eq(member.is_disabled)),
            (before.default_location_id != member.default_location_id)
                .then(|| memberships::default_location_id.eq(member.default_location_id)),
            memberships::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}

pub fn insert_membership(
    conn: &mut PgConnection,
    member: &Membership,
    source: &str,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::insert_into(memberships::table)
        .values((
            memberships::id.eq(member.id),
            memberships::user_id.eq(member.user_id),
            memberships::team_id.eq(member.team_id),
            memberships::role.eq(&member.role),
            memberships::permission_source.eq(source),
            memberships::is_disabled.eq(member.is_disabled),
            memberships::is_legacy_home.eq(member.is_legacy_home),
            memberships::default_location_id.eq(member.default_location_id),
            memberships::created_at.eq(now),
            memberships::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}

/// A person whose home is `staff.team_id`, with the membership that goes with it.
pub fn insert_home_staff(
    conn: &mut PgConnection,
    staff: &NewStaff,
    now: Timestamp,
) -> QueryResult<Uuid> {
    let user_id = Uuid::new_v4();
    diesel::insert_into(users::table)
        .values((
            users::id.eq(user_id),
            users::team_id.eq(staff.team_id),
            users::email.eq(&staff.email),
            users::password_hash.eq(&staff.password_hash),
            users::display_name.eq(&staff.display_name),
            users::role.eq(&staff.role),
            users::is_disabled.eq(staff.is_disabled),
            users::default_location_id.eq(staff.default_location_id),
            users::created_at.eq(now),
            users::updated_at.eq(now),
        ))
        .execute(conn)?;
    let member = Membership {
        id: Uuid::new_v4(),
        user_id,
        team_id: staff.team_id,
        role: staff.role.clone(),
        is_disabled: staff.is_disabled,
        is_legacy_home: true,
        default_location_id: staff.default_location_id,
    };
    insert_membership(conn, &member, "legacy", now)?;
    Ok(user_id)
}

// Seeding.

pub fn any_user_exists(conn: &mut PgConnection) -> QueryResult<bool> {
    diesel::select(exists(users::table.select(users::id))).get_result(conn)
}

pub fn first_team(conn: &mut PgConnection) -> QueryResult<Option<Team>> {
    let found = teams::table
        .select(TeamRow::as_select())
        .first(conn)
        .optional()?;
    Ok(found.map(Team::from))
}

pub fn team_by_slug(conn: &mut PgConnection, slug: &str) -> QueryResult<Option<Team>> {
    let found = teams::table
        .filter(teams::slug.eq(slug))
        .select(TeamRow::as_select())
        .first(conn)
        .optional()?;
    Ok(found.map(Team::from))
}

pub fn insert_team(
    conn: &mut PgConnection,
    name: &str,
    slug: &str,
    clerk_org_id: Option<&str>,
    now: Timestamp,
) -> QueryResult<Team> {
    diesel::insert_into(teams::table)
        .values((
            teams::id.eq(Uuid::new_v4()),
            teams::name.eq(name),
            teams::slug.eq(slug),
            teams::status.eq("active"),
            teams::clerk_org_id.eq(clerk_org_id),
            teams::storefront_curated_catalogue.eq(false),
            teams::created_at.eq(now),
            teams::updated_at.eq(now),
        ))
        .returning(TeamRow::as_returning())
        .get_result(conn)
        .map(Team::from)
}

pub fn user_by_email(conn: &mut PgConnection, email: &str) -> QueryResult<Option<User>> {
    let found = users::table
        .filter(users::email.eq(email))
        .select(UserRow::as_select())
        .first(conn)
        .optional()?;
    Ok(found.map(User::from))
}

/// Gives till staff of the home business without a default location this one.
pub fn fill_till_default(
    conn: &mut PgConnection,
    team_id: Uuid,
    role: &str,
    location_id: Uuid,
    now: Timestamp,
) -> QueryResult<usize> {
    let members = memberships::table
        .filter(memberships::team_id.eq(team_id))
        .select(memberships::user_id);
    diesel::update(users::table)
        .filter(users::team_id.eq(team_id))
        .filter(users::role.eq(role))
        .filter(users::default_location_id.is_null())
        .filter(users::id.eq_any(members))
        .set((
            users::default_location_id.eq(location_id),
            users::updated_at.eq(now),
        ))
        .execute(conn)
}

// The active browser tab.

/// The tab that owns the account, with its row locked. The inner `None` means no such
/// active person.
pub fn lock_staff_tab(
    conn: &mut PgConnection,
    user_id: Uuid,
) -> QueryResult<Option<(Option<String>, Option<String>)>> {
    users::table
        .find(user_id)
        .filter(users::is_disabled.eq(false))
        .select((users::staff_tab_session_id, users::staff_tab_digest))
        .for_update()
        .first(conn)
        .optional()
}

/// Keeps an active person's tab and status stable while allowing foreign key checks.
pub fn lock_active_staff_for_photo(
    conn: &mut PgConnection,
    user_id: Uuid,
) -> QueryResult<Option<Uuid>> {
    users::table
        .find(user_id)
        .filter(users::is_disabled.eq(false))
        .select(users::id)
        .for_share()
        .first(conn)
        .optional()
}

/// Leaves `updated_at` alone: a tab is not a change to the person.
pub fn save_staff_tab(
    conn: &mut PgConnection,
    user_id: Uuid,
    session_id: &str,
    digest: Option<&str>,
) -> QueryResult<()> {
    diesel::update(users::table.find(user_id))
        .set((
            users::staff_tab_session_id.eq(session_id),
            users::staff_tab_digest.eq(digest),
        ))
        .execute(conn)?;
    Ok(())
}
