//! Rules of the commands an operator runs by hand: moving staff to Clerk and proving that
//! nobody lost access. Python's `clerk_import.py`, `staff_import.py` and
//! `staff_inventory.py`.

use std::collections::{BTreeSet, HashMap};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{
    clerk_profile::verified_primary_email,
    error::{Error, Result},
    users::{Membership, SYSTEM_ROLE, Team, User},
};

/// Attributes the shop's orders. Never a person.
const STOREFRONT_ACTOR: &str = "storefront-integration@system.example.com";

/// A person as the import needs them: the only place that loads a password digest.
#[derive(Clone, PartialEq, Eq)]
pub struct ImportedStaff {
    pub id: Uuid,
    pub email: String,
    pub role: String,
    pub password_hash: String,
    pub is_disabled: bool,
    pub clerk_user_id: Option<String>,
}

impl ImportedStaff {
    pub fn is_human(&self) -> bool {
        self.role != SYSTEM_ROLE && self.email != STOREFRONT_ACTOR
    }

    pub fn has_supported_digest(&self) -> bool {
        self.password_hash.starts_with("$2a$") || self.password_hash.starts_with("$2b$")
    }

    /// Why this person cannot be imported.
    pub fn check_importable(&self) -> Result<()> {
        if !self.is_human() {
            return Err(Error::validation(
                "The storefront actor cannot become a Clerk staff user",
            ));
        }
        if !self.has_supported_digest() {
            return Err(Error::validation(
                "Unsupported password digest; stop cutover and review migration",
            ));
        }
        Ok(())
    }
}

/// What creates the person at Clerk. The username comes from the local ID, so it stays the
/// same whatever the person changes. Existing Clerk records are found by `external_id` and
/// never overwritten.
pub fn staff_import_payload(user: &ImportedStaff) -> Value {
    json!({
        "external_id": user.id,
        "username": format!("fo_{}", user.id.simple()),
        "email_address": [user.email],
        "password_digest": user.password_hash,
        "password_hasher": "bcrypt",
        "create_organization_enabled": false,
    })
}

/// Counts only: the report may be kept as evidence. Fields in alphabetical order, as printed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ImportReport {
    pub already_linked_count: usize,
    pub disabled_count: usize,
    pub dry_run: bool,
    pub excluded_system_count: usize,
    pub imported_count: usize,
    pub staff_count: usize,
    pub unsupported_hash_count: usize,
}

impl ImportReport {
    pub fn of(everyone: usize, humans: &[ImportedStaff], dry_run: bool) -> Self {
        let count =
            |test: fn(&ImportedStaff) -> bool| humans.iter().filter(|user| test(user)).count();
        Self {
            already_linked_count: count(|user| user.clerk_user_id.is_some()),
            disabled_count: count(|user| user.is_disabled),
            dry_run,
            excluded_system_count: everyone - humans.len(),
            imported_count: 0,
            staff_count: humans.len(),
            unsupported_hash_count: count(|user| !user.has_supported_digest()),
        }
    }
}

/// Whether everyone can sign in through Clerk alone. Counts only.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct CutoverReadiness {
    pub active_staff: i64,
    pub enabled_portal_accounts: i64,
    pub ready: bool,
    pub unbound_portal_accounts: i64,
    pub unready_staff: i64,
    pub verified_staff: i64,
}

impl CutoverReadiness {
    pub fn concluded(mut self) -> Self {
        self.ready =
            self.active_staff > 0 && self.unready_staff == 0 && self.unbound_portal_accounts == 0;
        self
    }
}

/// The memberships in which a person can work now, each with its business.
pub fn usable_memberships<'a>(
    memberships: &'a [Membership],
    teams: &'a HashMap<Uuid, Team>,
) -> Vec<(&'a Membership, &'a Team)> {
    memberships
        .iter()
        .filter(|member| !member.is_disabled)
        .filter_map(|member| Some((member, teams.get(&member.team_id)?)))
        .filter(|(_, team)| team.is_active())
        .collect()
}

/// Whether the Clerk record is this person's and works. The memberships are checked apart.
pub fn check_remote_identity(
    user: &User,
    memberships: &[Membership],
    remote: &Value,
) -> Result<()> {
    verified_primary_email(remote)?;
    let is_imported = memberships.iter().any(|member| member.is_legacy_home);
    let has_password = remote["password_enabled"].as_bool() == Some(true);
    if is_imported && !(remote["external_id"] == json!(user.id) && has_password) {
        return Err(Error::validation("Imported identity mismatch"));
    }
    Ok(())
}

/// One colleague's access, for comparing before and after a migration. Never a digest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StaffAccess {
    pub id: Uuid,
    pub email: String,
    pub display_name: Option<String>,
    pub role: String,
    pub is_disabled: bool,
    pub token_version: i32,
    pub default_location_id: Option<Uuid>,
    pub team_id: Uuid,
    pub team_name: String,
    pub permissions: BTreeSet<String>,
}

/// Every way somebody's access shrank or moved. A new permission is no fault.
pub fn compare_access(before: &[StaffAccess], after: &[StaffAccess]) -> Vec<String> {
    let mut faults = Vec::new();
    for old in before {
        let id = old.id;
        let Some(new) = after.iter().find(|row| row.id == id) else {
            faults.push(format!("Missing staff {id}"));
            continue;
        };
        let changed = [
            ("team_id", new.team_id != old.team_id),
            ("is_disabled", new.is_disabled != old.is_disabled),
            ("token_version", new.token_version != old.token_version),
            (
                "default_location_id",
                new.default_location_id != old.default_location_id,
            ),
        ];
        faults.extend(
            changed
                .iter()
                .filter(|(_, changed)| *changed)
                .map(|(field, _)| format!("Changed {field} for {id}")),
        );
        if !old.permissions.is_subset(&new.permissions) {
            faults.push(format!("Reduced permissions for {id}"));
        }
    }
    faults
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_staff_import_username_is_stable_when_profile_changes() {
        let mut user = ImportedStaff {
            id: "42cda4d1-c635-4fa8-8313-b249848ec80c".parse().unwrap(),
            email: "before@example.com".into(),
            role: "buyer".into(),
            password_hash: "synthetic-bcrypt-digest".into(),
            is_disabled: false,
            clerk_user_id: None,
        };
        let first = staff_import_payload(&user);
        user.email = "after@example.com".into();
        let second = staff_import_payload(&user);
        assert_eq!(first["username"], "fo_42cda4d1c6354fa88313b249848ec80c");
        assert_eq!(second["username"], first["username"]);
        assert_eq!(first["username"].as_str().unwrap().len(), 35);
        for payload in [&first, &second] {
            assert_eq!(payload["external_id"], user.id.to_string());
            assert_eq!(payload["password_digest"], user.password_hash);
        }
        assert_eq!(first["email_address"], json!(["before@example.com"]));
        assert_eq!(second["email_address"], json!(["after@example.com"]));
        assert_eq!(first["create_organization_enabled"], false);
    }

    #[test]
    fn test_permission_inventory_comparison_never_exposes_hashes() {
        let before = StaffAccess {
            id: Uuid::nil(),
            email: "synthetic@example.com".into(),
            display_name: None,
            role: "custom".into(),
            is_disabled: false,
            token_version: 7,
            default_location_id: None,
            team_id: Uuid::nil(),
            team_name: "Home".into(),
            permissions: BTreeSet::from(["custom.existing".to_owned()]),
        };
        let compare = |change: fn(&mut StaffAccess)| {
            let mut after = before.clone();
            change(&mut after);
            compare_access(std::slice::from_ref(&before), &[after])
        };
        assert!(compare(|after| assert!(after.permissions.insert("new.grant".into()))).is_empty());
        let id = before.id;
        assert_eq!(
            compare(|after| after.permissions.clear()),
            [format!("Reduced permissions for {id}")]
        );
        assert_eq!(
            compare(|after| after.token_version = 8),
            [format!("Changed token_version for {id}")]
        );
        assert_eq!(
            compare_access(std::slice::from_ref(&before), &[]),
            [format!("Missing staff {id}")]
        );
        // The record has no field that could carry a digest.
        assert!(!serde_json::to_string(&before).unwrap().contains("hash"));
    }
}
