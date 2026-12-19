//! Permission checks inside use cases, and who may hand out which permissions.
//!
//! For "may this caller see costs?" use `tx.may(STOCK_COST_VIEW)`: no query. The functions
//! here read the current state again, for code that has just taken the business lock.

use std::collections::BTreeSet;

use uuid::Uuid;

use crate::{
    domain::{
        error::{Error, Result},
        permissions::USERS_MANAGE,
        roles::granted_keys,
    },
    infrastructure::db::{Tx, directory, roles},
};

/// The keys a role slug grants now.
pub fn role_keys(tx: &mut Tx<'_>, slug: &str) -> Result<BTreeSet<String>> {
    let team_id = tx.team_id()?;
    let role = roles::by_slug(tx, team_id, slug)?;
    Ok(granted_keys(slug, role.as_ref()))
}

/// The keys of any colleague, empty when they cannot act. For the caller, use `tx.may`.
pub fn keys_for_user(tx: &mut Tx<'_>, user_id: Uuid) -> Result<BTreeSet<String>> {
    let team_id = tx.team_id()?;
    let Some((user, member, _)) = directory::colleague_by_id(tx, team_id, user_id)? else {
        return Ok(BTreeSet::new());
    };
    if user.is_disabled || member.is_disabled {
        return Ok(BTreeSet::new());
    }
    role_keys(tx, member.role_of(&user))
}

/// The caller's role, checked again after `lock_team`: it may have been taken away while
/// the request waited.
pub fn require_staff_manager_role(tx: &mut Tx<'_>, user_id: Uuid) -> Result<String> {
    let team_id = tx.team_id()?;
    if let Some(slug) = directory::current_role(tx, team_id, user_id)?
        && role_keys(tx, &slug)?.contains(USERS_MANAGE)
    {
        return Ok(slug);
    }
    Err(Error::forbidden("Staff management permission is required"))
}

/// Nobody but an owner gives a permission they do not hold, or edits the role they hold.
pub fn require_delegable_permissions(
    tx: &mut Tx<'_>,
    actor_role: &str,
    keys: &BTreeSet<String>,
    edited_role: Option<&str>,
) -> Result<()> {
    if is_owner_role(tx, actor_role)? {
        return Ok(());
    }
    if edited_role == Some(actor_role) {
        return Err(Error::forbidden("Only an owner can edit the role you hold"));
    }
    if !role_keys(tx, actor_role)?.is_superset(keys) {
        return Err(Error::forbidden("You can only grant permissions you hold"));
    }
    Ok(())
}

pub fn require_delegable_role(tx: &mut Tx<'_>, actor_role: &str, target_role: &str) -> Result<()> {
    let keys = role_keys(tx, target_role)?;
    require_delegable_permissions(tx, actor_role, &keys, None)
}

/// The keys an invitation to `invite_role` is approved for.
pub fn require_invitation_role(
    tx: &mut Tx<'_>,
    actor_role: &str,
    invite_role: &str,
) -> Result<BTreeSet<String>> {
    if is_owner_role(tx, invite_role)? && !is_owner_role(tx, actor_role)? {
        return Err(Error::forbidden(
            "Only an owner can manage another owner's invitation",
        ));
    }
    let keys = role_keys(tx, invite_role)?;
    require_delegable_permissions(tx, actor_role, &keys, None)?;
    Ok(keys)
}

/// Whether the person who approved an invitation could still approve the same one. Call it
/// under the business lock.
pub fn invitation_approval_is_current(
    tx: &mut Tx<'_>,
    inviter_id: Uuid,
    role_slug: &str,
    approved_keys: Option<&BTreeSet<String>>,
) -> Result<bool> {
    let team_id = tx.team_id()?;
    let Some(approved_keys) = approved_keys else {
        return Ok(false);
    };
    if roles::by_slug(tx, team_id, role_slug)?.is_none() {
        return Ok(false);
    }
    let current = require_staff_manager_role(tx, inviter_id)
        .and_then(|actor_role| require_invitation_role(tx, &actor_role, role_slug));
    match current {
        Ok(keys) => Ok(keys == *approved_keys),
        Err(refusal) if refusal.is(crate::domain::error::Kind::Forbidden) => Ok(false),
        Err(error) => Err(error),
    }
}

/// Whether a colleague is active now and holds one of `keys`. No keys: active is enough.
pub fn current_member_has_any(tx: &mut Tx<'_>, user_id: Uuid, keys: &[&str]) -> Result<bool> {
    let team_id = tx.team_id()?;
    let Some(slug) = directory::current_role(tx, team_id, user_id)? else {
        return Ok(false);
    };
    if keys.is_empty() {
        return Ok(true);
    }
    let held = role_keys(tx, &slug)?;
    Ok(keys.iter().any(|key| held.contains(*key)))
}

pub fn is_owner_role(tx: &mut Tx<'_>, slug: &str) -> Result<bool> {
    let team_id = tx.team_id()?;
    Ok(roles::owner_slugs(tx, team_id)?
        .iter()
        .any(|owner| owner == slug))
}
