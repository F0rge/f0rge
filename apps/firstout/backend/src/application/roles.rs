//! Custom roles, and the seeding of the built-in ones.

use std::collections::BTreeSet;

use uuid::Uuid;

use super::permissions;
use crate::{
    domain::{
        error::{Error, Found, Result},
        permissions::{ROLE_PRESETS, SLUG_OWNER, slugify_role_name, validate_permission_keys},
        roles::{NewRole, Role},
        text::strip,
    },
    infrastructure::db::{Tx, directory, roles},
};

pub fn list(tx: &mut Tx<'_>) -> Result<Vec<Role>> {
    let team_id = tx.team_id()?;
    Ok(roles::list(tx, team_id)?)
}

pub fn create(tx: &mut Tx<'_>, name: &str, keys: &[String]) -> Result<Role> {
    let team_id = tx.team_id()?;
    let actor_role = lock_and_recheck(tx)?;
    let keys = validated_keys(keys)?;
    permissions::require_delegable_permissions(tx, &actor_role, &keys, None)?;
    let role = NewRole {
        slug: unique_slug(tx, team_id, name)?,
        name: strip(name).to_owned(),
        is_system: false,
        is_owner_preset: false,
        permissions: keys,
    };
    let now = tx.now();
    let id = roles::insert(tx, &role, now)?;
    roles::by_id(tx, team_id, id)?.found("Role not found")
}

/// `None` leaves the name or the permissions as they are.
pub fn update(
    tx: &mut Tx<'_>,
    id: Uuid,
    name: Option<&str>,
    keys: Option<&[String]>,
) -> Result<Role> {
    let team_id = tx.team_id()?;
    let actor_role = lock_and_recheck(tx)?;
    let role = roles::by_id(tx, team_id, id)?.found("Role not found")?;
    if role.is_system {
        return Err(Error::conflict("Cannot modify a system role"));
    }
    let keys = keys.map(validated_keys).transpose()?;
    let mut touched = role.permissions.clone();
    touched.extend(keys.iter().flatten().cloned());
    permissions::require_delegable_permissions(tx, &actor_role, &touched, Some(&role.slug))?;

    let now = tx.now();
    let name = name.map(strip);
    if let Some(name) = name.filter(|name| *name != role.name) {
        let renamed = Role {
            name: name.to_owned(),
            ..role.clone()
        };
        roles::save(tx, &role, &renamed, now)?;
    }
    if let Some(keys) = keys.filter(|keys| *keys != role.permissions) {
        roles::revoke_pending_invitations(tx, team_id, &role.slug, now)?;
        roles::replace_permissions(tx, role.id, &keys)?;
    }
    roles::by_id(tx, team_id, id)?.found("Role not found")
}

pub fn delete(tx: &mut Tx<'_>, id: Uuid) -> Result<()> {
    let team_id = tx.team_id()?;
    let actor_role = lock_and_recheck(tx)?;
    let role = roles::by_id(tx, team_id, id)?.found("Role not found")?;
    if let Some(reason) = deletion_block_reason(tx, &role)? {
        return Err(Error::conflict(reason));
    }
    permissions::require_delegable_permissions(
        tx,
        &actor_role,
        &role.permissions,
        Some(&role.slug),
    )?;
    Ok(roles::delete(tx, role.id)?)
}

/// Why a role must stay, or `None` when it may go.
pub fn deletion_block_reason(tx: &mut Tx<'_>, role: &Role) -> Result<Option<&'static str>> {
    let team_id = tx.team_id()?;
    if role.is_system {
        return Ok(Some("Cannot delete a system role"));
    }
    if directory::count_holders(tx, team_id, std::slice::from_ref(&role.slug), false)? > 0 {
        return Ok(Some("Cannot delete a role that is still assigned to staff"));
    }
    if roles::has_pending_invitation(tx, team_id, &role.slug)? {
        return Ok(Some(
            "Cannot delete a role used by a pending staff invitation",
        ));
    }
    Ok(None)
}

/// Staff assignments and invitations take the same lock, so the checks stay true.
fn lock_and_recheck(tx: &mut Tx<'_>) -> Result<String> {
    let (team_id, actor_id) = (tx.team_id()?, tx.user_id()?);
    directory::lock_team(tx, team_id)?;
    permissions::require_staff_manager_role(tx, actor_id)
}

fn validated_keys(keys: &[String]) -> Result<BTreeSet<String>> {
    validate_permission_keys(keys).map_err(Error::validation)
}

fn unique_slug(tx: &mut Tx<'_>, team_id: Uuid, name: &str) -> Result<String> {
    let mut slug = slugify_role_name(name, None);
    let mut suffix = 2;
    while roles::by_slug(tx, team_id, &slug)?.is_some() {
        slug = slugify_role_name(name, Some(suffix));
        suffix += 1;
    }
    Ok(slug)
}

/// Creates the built-in roles and adds keys a release introduced. Never takes a key away.
pub fn seed(tx: &mut Tx<'_>) -> Result<()> {
    let team_id = tx.team_id()?;
    directory::lock_team(tx, team_id)?;
    for preset in &ROLE_PRESETS {
        let now = tx.now();
        let is_owner = preset.slug == SLUG_OWNER;
        let mut desired: BTreeSet<String> =
            preset.keys.iter().map(|key| (*key).to_owned()).collect();
        let Some(role) = roles::by_slug(tx, team_id, preset.slug)? else {
            let role = NewRole {
                slug: preset.slug.to_owned(),
                name: preset.name.to_owned(),
                is_system: true,
                is_owner_preset: is_owner,
                permissions: desired,
            };
            roles::insert(tx, &role, now)?;
            continue;
        };
        desired.extend(role.permissions.iter().cloned());
        let owner_changed = role.is_owner_preset != is_owner;
        if owner_changed || role.name != preset.name || !role.is_system {
            let reset = Role {
                name: preset.name.to_owned(),
                is_system: true,
                is_owner_preset: is_owner,
                ..role.clone()
            };
            roles::save(tx, &role, &reset, now)?;
        }
        if owner_changed || role.permissions != desired {
            roles::revoke_pending_invitations(tx, team_id, &role.slug, now)?;
        }
        if role.permissions != desired {
            roles::replace_permissions(tx, role.id, &desired)?;
        }
    }
    Ok(())
}
