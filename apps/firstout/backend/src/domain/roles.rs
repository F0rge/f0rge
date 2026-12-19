//! Roles: named bundles of permission keys.

use std::collections::BTreeSet;

use uuid::Uuid;

use super::permissions::{PERMISSION_CATALOG, SLUG_OWNER};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Role {
    pub id: Uuid,
    pub slug: String,
    pub name: String,
    pub is_system: bool,
    pub is_owner_preset: bool,
    /// The stored keys, sorted.
    pub permissions: BTreeSet<String>,
}

#[derive(Debug, Clone)]
pub struct NewRole {
    pub slug: String,
    pub name: String,
    pub is_system: bool,
    pub is_owner_preset: bool,
    pub permissions: BTreeSet<String>,
}

/// What a role slug grants. The owner holds every key whatever is stored; an unknown role
/// holds none.
pub fn granted_keys(slug: &str, role: Option<&Role>) -> BTreeSet<String> {
    if slug == SLUG_OWNER || role.is_some_and(|role| role.is_owner_preset) {
        return PERMISSION_CATALOG
            .iter()
            .map(|key| (*key).to_owned())
            .collect();
    }
    role.map(|role| role.permissions.clone())
        .unwrap_or_default()
}
