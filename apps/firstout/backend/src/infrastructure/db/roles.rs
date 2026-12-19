//! `roles` and `role_permissions`.

use std::collections::{BTreeSet, HashMap};

use diesel::{dsl::exists, pg::Pg, prelude::*};
use uuid::Uuid;

use super::schema::{role_permissions, roles, tenant_invitations};
use crate::domain::{
    permissions::SLUG_OWNER,
    roles::{NewRole, Role},
    time::Timestamp,
};

#[derive(Queryable, Selectable)]
#[diesel(table_name = roles)]
#[diesel(check_for_backend(Pg))]
struct RoleRow {
    id: Uuid,
    slug: String,
    name: String,
    is_system: bool,
    is_owner_preset: bool,
}

/// One query for the keys of all roles, never one per role.
fn with_permissions(conn: &mut PgConnection, rows: Vec<RoleRow>) -> QueryResult<Vec<Role>> {
    let ids: Vec<Uuid> = rows.iter().map(|row| row.id).collect();
    let granted: Vec<(Uuid, String)> = role_permissions::table
        .filter(role_permissions::role_id.eq_any(ids))
        .select((role_permissions::role_id, role_permissions::key))
        .load(conn)?;
    let mut keys: HashMap<Uuid, BTreeSet<String>> = HashMap::new();
    for (role_id, key) in granted {
        keys.entry(role_id).or_default().insert(key);
    }
    let role = |row: RoleRow| Role {
        permissions: keys.remove(&row.id).unwrap_or_default(),
        id: row.id,
        slug: row.slug,
        name: row.name,
        is_system: row.is_system,
        is_owner_preset: row.is_owner_preset,
    };
    Ok(rows.into_iter().map(role).collect())
}

pub fn list(conn: &mut PgConnection, team_id: Uuid) -> QueryResult<Vec<Role>> {
    let rows = roles::table
        .filter(roles::team_id.eq(team_id))
        .order(roles::name)
        .select(RoleRow::as_select())
        .load(conn)?;
    with_permissions(conn, rows)
}

pub fn by_id(conn: &mut PgConnection, team_id: Uuid, id: Uuid) -> QueryResult<Option<Role>> {
    let rows = roles::table
        .filter(roles::team_id.eq(team_id).and(roles::id.eq(id)))
        .select(RoleRow::as_select())
        .load(conn)?;
    Ok(with_permissions(conn, rows)?.pop())
}

pub fn by_slug(conn: &mut PgConnection, team_id: Uuid, slug: &str) -> QueryResult<Option<Role>> {
    let rows = roles::table
        .filter(roles::team_id.eq(team_id).and(roles::slug.eq(slug)))
        .select(RoleRow::as_select())
        .load(conn)?;
    Ok(with_permissions(conn, rows)?.pop())
}

/// The slugs that mean ownership: always `owner`, plus any other role marked as one.
pub fn owner_slugs(conn: &mut PgConnection, team_id: Uuid) -> QueryResult<Vec<String>> {
    let mut slugs: Vec<String> = roles::table
        .filter(
            roles::team_id
                .eq(team_id)
                .and(roles::is_owner_preset.eq(true)),
        )
        .select(roles::slug)
        .load(conn)?;
    if !slugs.iter().any(|slug| slug == SLUG_OWNER) {
        slugs.push(SLUG_OWNER.to_owned());
    }
    Ok(slugs)
}

pub fn insert(conn: &mut PgConnection, role: &NewRole, now: Timestamp) -> QueryResult<Uuid> {
    let id = Uuid::new_v4();
    diesel::insert_into(roles::table)
        .values((
            roles::id.eq(id),
            roles::slug.eq(&role.slug),
            roles::name.eq(&role.name),
            roles::is_system.eq(role.is_system),
            roles::is_owner_preset.eq(role.is_owner_preset),
            roles::created_at.eq(now),
            roles::updated_at.eq(now),
        ))
        .execute(conn)?;
    insert_permissions(conn, id, &role.permissions)?;
    Ok(id)
}

fn insert_permissions(
    conn: &mut PgConnection,
    role_id: Uuid,
    keys: &BTreeSet<String>,
) -> QueryResult<()> {
    let rows: Vec<_> = keys
        .iter()
        .map(|key| {
            (
                role_permissions::role_id.eq(role_id),
                role_permissions::key.eq(key),
            )
        })
        .collect();
    diesel::insert_into(role_permissions::table)
        .values(rows)
        .execute(conn)?;
    Ok(())
}

pub fn replace_permissions(
    conn: &mut PgConnection,
    role_id: Uuid,
    keys: &BTreeSet<String>,
) -> QueryResult<()> {
    diesel::delete(role_permissions::table.filter(role_permissions::role_id.eq(role_id)))
        .execute(conn)?;
    insert_permissions(conn, role_id, keys)
}

/// Writes the fields on the role row that differ from `before`, not its permissions.
pub fn save(
    conn: &mut PgConnection,
    before: &Role,
    role: &Role,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(roles::table.find(role.id))
        .set((
            (before.name != role.name).then(|| roles::name.eq(&role.name)),
            (before.is_system != role.is_system).then(|| roles::is_system.eq(role.is_system)),
            (before.is_owner_preset != role.is_owner_preset)
                .then(|| roles::is_owner_preset.eq(role.is_owner_preset)),
            roles::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}

/// The keys go with it (`ON DELETE CASCADE`).
pub fn delete(conn: &mut PgConnection, id: Uuid) -> QueryResult<()> {
    diesel::delete(roles::table.find(id)).execute(conn)?;
    Ok(())
}

pub fn has_pending_invitation(
    conn: &mut PgConnection,
    team_id: Uuid,
    slug: &str,
) -> QueryResult<bool> {
    let pending = tenant_invitations::table
        .filter(tenant_invitations::team_id.eq(team_id))
        .filter(tenant_invitations::role.eq(slug))
        .filter(tenant_invitations::status.eq("pending"));
    diesel::select(exists(pending)).get_result(conn)
}

/// An invitation was approved for the role as it was, so a changed role revokes it.
pub fn revoke_pending_invitations(
    conn: &mut PgConnection,
    team_id: Uuid,
    slug: &str,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(tenant_invitations::table)
        .filter(tenant_invitations::team_id.eq(team_id))
        .filter(tenant_invitations::role.eq(slug))
        .filter(tenant_invitations::status.eq("pending"))
        .set((
            tenant_invitations::status.eq("revoked"),
            tenant_invitations::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}
