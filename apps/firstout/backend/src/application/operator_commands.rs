//! Commands an operator runs by hand, never a request, the startup or a release. See
//! `docs/multitenancy-deploy-runbook.md` and `docs/clerk-only-cutover.md`.
//!
//! Nothing here prints or logs a credential, a password digest or a person.

use std::{collections::HashMap, time::Duration};

use diesel::{Connection, PgConnection};
use uuid::Uuid;

use super::{
    ports::{NewOrganisation, StaffImport},
    release,
};
use crate::{
    config::Config,
    domain::{
        error::{Error, Kind, Result},
        operator_commands::{
            CutoverReadiness, ImportReport, ImportedStaff, StaffAccess, check_remote_identity,
            staff_import_payload, usable_memberships,
        },
        permissions::SLUG_OWNER,
        roles::granted_keys,
        users::{Membership, Team, User},
    },
    infrastructure::db::{Tx, directory, isolation, migrations, operator_commands as rows, roles},
    state::AppState,
};

// Tenant isolation, Python's `tenant_cutover.py`.

/// Turns row-level security on, after proving that the server's own role can work with it.
/// A refusal leaves every table as it was. The caller commits, then checks with
/// `isolation::verify_runtime_role`.
pub fn activate_isolation(
    owner: &mut PgConnection,
    runtime: &mut PgConnection,
    config: &Config,
) -> Result<()> {
    if !config.is_enforced() || config.frontend_proxy_secret.is_empty() {
        return Err(Error::validation(
            "Cutover requires enforced mode and FRONTEND_PROXY_SECRET",
        ));
    }
    isolation::verify_before_activation(owner, runtime)?;
    migrations::activate_isolation(owner)
}

/// The way back, only while the original business is the only one, with traffic stopped.
pub fn deactivate_isolation(owner: &mut PgConnection, config: &Config) -> Result<()> {
    if config.is_enforced() {
        return Err(Error::validation("Rollback requires single_home mode"));
    }
    if !isolation::is_home_only(owner)? {
        return Err(Error::validation(
            "Cannot remove isolation after additional tenants exist",
        ));
    }
    migrations::deactivate_isolation(owner)?;
    isolation::verify_stage(owner, config)
}

/// The whole command for `activate` (or not): one transaction as the owner, then the check
/// through the server's own connection.
pub fn set_isolation(active: bool, migration_url: &str, config: &Config) -> Result<()> {
    let mut owner = release::connect(&release::owner_url(migration_url))?;
    if !active {
        return owner.transaction(|owner| deactivate_isolation(owner, config));
    }
    let mut runtime = release::connect(&config.libpq_url())?;
    owner.transaction(|owner| activate_isolation(owner, &mut runtime, config))?;
    isolation::verify_runtime_role(&mut runtime, true)
}

// The Clerk-only gate, Python's `clerk_only_preflight.py`.

/// Whether retiring every other way to sign in would lock anybody out. Read-only.
pub fn check_cutover(state: &AppState) -> Result<CutoverReadiness> {
    let (mut counts, teams) = state.tx(None, |tx| {
        isolation::verify_portal_directory_grants(tx)?;
        let teams: HashMap<Uuid, Team> = rows::all_teams(tx)?
            .into_iter()
            .map(|team| (team.id, team))
            .collect();
        let mut memberships: HashMap<Uuid, Vec<Membership>> = HashMap::new();
        for member in rows::all_memberships(tx)? {
            memberships.entry(member.user_id).or_default().push(member);
        }
        let mut counts = CutoverReadiness::default();
        for user in rows::enabled_people(tx)? {
            let member_of = memberships.remove(&user.id).unwrap_or_default();
            let usable = usable_memberships(&member_of, &teams);
            if !member_of.is_empty() && usable.is_empty() {
                continue;
            }
            counts.active_staff += 1;
            if check_identity(tx, &user, &member_of, &usable).is_ok() {
                counts.verified_staff += 1;
            } else {
                counts.unready_staff += 1;
            }
        }
        Ok((counts, teams))
    })?;
    // Trade logins are tenant rows: without its business each would look like none.
    for team_id in teams.into_keys() {
        let (enabled, unbound) = state.tx(Some(team_id), |tx| {
            Ok(rows::count_portal_accounts(tx, team_id)?)
        })?;
        counts.enabled_portal_accounts += enabled;
        counts.unbound_portal_accounts += unbound;
    }
    Ok(counts.concluded())
}

fn check_identity(
    tx: &Tx<'_>,
    user: &User,
    memberships: &[Membership],
    usable: &[(&Membership, &Team)],
) -> Result<()> {
    let provider = &tx.ports().identity;
    let subject = user.clerk_user_id.as_deref().filter(|id| !id.is_empty());
    let Some(subject) = subject.filter(|_| !usable.is_empty()) else {
        return Err(Error::validation("Unlinked identity"));
    };
    check_remote_identity(user, memberships, &provider.user(subject)?)?;
    for (_, team) in usable {
        let organisation = team.clerk_org_id.as_deref().unwrap_or_default();
        if organisation.is_empty() || provider.membership(organisation, subject)?.is_none() {
            return Err(Error::validation("Missing canonical membership"));
        }
    }
    Ok(())
}

// Moving staff to Clerk, Python's `staff_import.py` and `clerk_import.py`.

/// Clerk's own limit on a business here.
const MAX_MEMBERS: i64 = 5;
/// More people than this were never reviewed.
const REVIEWED_STAFF: usize = 20;

/// Counts who would be imported; with `commit`, imports them. Safe to repeat: people and the
/// organisation are found again by their immutable IDs, never by email.
pub fn import_staff(
    state: &AppState,
    provider: &dyn StaffImport,
    team_id: Uuid,
    commit: bool,
    sleep: &dyn Fn(Duration),
) -> Result<ImportReport> {
    let config = state.config();
    let everyone = state.tx(None, |tx| {
        let team = directory::team_by_id(tx, team_id)?;
        if !team.is_some_and(|team| team.is_active()) {
            return Err(Error::validation(
                "Select an existing active home organisation",
            ));
        }
        Ok(rows::staff_to_import(tx, team_id)?)
    })?;
    let total = everyone.len();
    let humans: Vec<ImportedStaff> = everyone
        .into_iter()
        .filter(ImportedStaff::is_human)
        .collect();
    let mut report = ImportReport::of(total, &humans, !commit);
    if !commit {
        return Ok(report);
    }
    if !config.clerk_import_enabled || !config.is_enforced() {
        return Err(Error::validation(
            "Explicit staff import requires enforced tenancy and CLERK_IMPORT_ENABLED",
        ));
    }
    if report.unsupported_hash_count > 0 {
        return Err(Error::validation(
            "Unsupported staff hashes; stop cutover and review explicit migration",
        ));
    }
    if humans.len() > REVIEWED_STAFF {
        return Err(Error::validation(
            "Staff count exceeds the reviewed Clerk membership limit; no users were imported",
        ));
    }
    let Some(owner) = humans
        .iter()
        .find(|user| user.role == SLUG_OWNER && !user.is_disabled)
    else {
        return Err(Error::validation("An active home owner is required"));
    };
    let owner_id = match &owner.clerk_user_id {
        Some(known) => known.clone(),
        None => provider.create_user(&staff_import_payload(owner))?,
    };
    if provider.user(&owner_id)?["external_id"] != owner.id.to_string() {
        return Err(Error::conflict(
            "Clerk owner external ID does not match the staff UUID",
        ));
    }
    let max_members = i64::try_from(humans.len())
        .map_err(Error::internal)?
        .max(MAX_MEMBERS);
    let organisation = state.tx(None, |tx| {
        let team = rows::lock_team_to_link(tx, team_id)?;
        if let Some(known) = team.clerk_org_id {
            return Ok(known);
        }
        let marker = format!("firstout-staff-team:{team_id}");
        let created = provider.ensure_organisation(&NewOrganisation {
            name: team.name,
            slug: team.slug,
            created_by: owner_id.clone(),
            operation_id: Uuid::new_v5(&Uuid::NAMESPACE_URL, marker.as_bytes()).to_string(),
            max_members,
        })?;
        let now = tx.now();
        rows::link_team(tx, team_id, &created, now)?;
        Ok(created)
    })?;
    for person in &humans {
        // Each link is committed on its own, so a later failure keeps the earlier ones.
        state.tx(None, |tx| {
            let user = rows::lock_staff_to_import(tx, team_id, person.id)?;
            if let Some(known) = &user.clerk_user_id
                && provider.user(known)?["external_id"] != user.id.to_string()
            {
                return Err(Error::conflict(
                    "Clerk external ID does not match the staff UUID",
                ));
            }
            let subject = import_staff_user(tx.config(), &user, &organisation, provider, sleep)?;
            if user.clerk_user_id.as_ref() != Some(&subject) {
                let now = tx.now();
                rows::link_staff(tx, user.id, &subject, now)?;
            }
            Ok(())
        })?;
        report.imported_count += 1;
    }
    Ok(report)
}

/// One person: created unless already linked, banned if disabled here, and made a member.
/// Their local role keeps deciding what they may do. Returns the Clerk user ID.
pub fn import_staff_user(
    config: &Config,
    user: &ImportedStaff,
    organisation: &str,
    provider: &dyn StaffImport,
    sleep: &dyn Fn(Duration),
) -> Result<String> {
    if !config.clerk_import_enabled {
        return Err(Error::validation("Clerk import is disabled"));
    }
    user.check_importable()?;
    let subject = match &user.clerk_user_id {
        Some(known) => known.clone(),
        None => create_patiently(&staff_import_payload(user), provider, sleep)?,
    };
    if user.is_disabled {
        provider.ban_user(&subject)?;
    }
    provider.create_membership(organisation, &subject, "org:member")?;
    Ok(subject)
}

/// Five attempts, waiting 1, 2, 4 and 8 seconds while Clerk limits the rate.
fn create_patiently(
    payload: &serde_json::Value,
    provider: &dyn StaffImport,
    sleep: &dyn Fn(Duration),
) -> Result<String> {
    for attempt in 0..4 {
        match provider.create_user(payload) {
            Err(error) if error.is(Kind::RateLimited) => sleep(Duration::from_secs(1 << attempt)),
            answer => return answer,
        }
    }
    provider.create_user(payload)
}

// The access inventory, Python's `staff_inventory.py`.

/// Everybody's role and permissions in their home business.
pub fn staff_inventory(state: &AppState) -> Result<Vec<StaffAccess>> {
    let people = state.tx(None, |tx| {
        let people = rows::everyone(tx)?;
        let homes: Vec<Uuid> = rows::all_memberships(tx)?
            .into_iter()
            .filter(|member| member.is_legacy_home)
            .map(|member| member.user_id)
            .collect();
        if !people.iter().all(|(user, ..)| homes.contains(&user.id)) {
            return Err(Error::validation(
                "Staff inventory has missing legacy home memberships",
            ));
        }
        Ok(people)
    })?;
    people
        .into_iter()
        .map(|(user, token_version, team_name)| {
            let role = state.tx(Some(user.team_id), |tx| {
                Ok(roles::by_slug(tx, user.team_id, &user.role)?)
            })?;
            Ok(StaffAccess {
                permissions: granted_keys(&user.role, role.as_ref()),
                id: user.id,
                email: user.email,
                display_name: user.display_name,
                role: user.role,
                is_disabled: user.is_disabled,
                token_version,
                default_location_id: user.default_location_id,
                team_id: user.team_id,
                team_name,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, collections::VecDeque, sync::Mutex};

    use serde_json::Value;

    use super::*;
    use crate::infrastructure::passwords::hash_password;

    /// Records calls; `create_user` gives the queued answers.
    #[derive(Default)]
    struct Provider {
        answers: Mutex<VecDeque<Result<String>>>,
        payloads: Mutex<Vec<Value>>,
        calls: Mutex<Vec<String>>,
    }

    impl Provider {
        fn called(&self, call: String) -> Result<()> {
            self.calls.lock().unwrap().push(call);
            Ok(())
        }
    }

    impl StaffImport for Provider {
        fn create_user(&self, payload: &Value) -> Result<String> {
            self.payloads.lock().unwrap().push(payload.clone());
            self.answers.lock().unwrap().pop_front().unwrap()
        }
        fn user(&self, _: &str) -> Result<Value> {
            unreachable!("the import of one person does not read")
        }
        fn ensure_organisation(&self, _: &NewOrganisation) -> Result<String> {
            unreachable!("nor make organisations")
        }
        fn ban_user(&self, subject: &str) -> Result<()> {
            self.called(format!("ban {subject}"))
        }
        fn create_membership(&self, org_id: &str, subject: &str, role: &str) -> Result<()> {
            self.called(format!("member {org_id} {subject} {role}"))
        }
    }

    fn config(clerk_import_enabled: bool) -> Config {
        Config {
            clerk_import_enabled,
            ..Config::default()
        }
    }

    fn staff(password: &str) -> ImportedStaff {
        ImportedStaff {
            id: Uuid::new_v4(),
            email: "synthetic@example.com".into(),
            role: "buyer".into(),
            password_hash: hash_password(password).unwrap(),
            is_disabled: false,
            clerk_user_id: None,
        }
    }

    #[test]
    fn test_import_disabled_and_digest_preserved() {
        let user = ImportedStaff {
            is_disabled: true,
            ..staff("synthetic-password")
        };
        let provider = Provider::default();
        let slept = RefCell::new(Vec::new());
        let sleep = |time| slept.borrow_mut().push(time);
        let import =
            |enabled| import_staff_user(&config(enabled), &user, "org_fake", &provider, &sleep);

        assert!(import(false).is_err());
        assert!(provider.payloads.lock().unwrap().is_empty());

        provider
            .answers
            .lock()
            .unwrap()
            .extend([Err(Error::rate_limited()), Ok("user_fake".to_owned())]);
        assert_eq!(import(true).unwrap(), "user_fake");
        let payloads = provider.payloads.lock().unwrap();
        let [first, payload] = payloads.as_slice() else {
            panic!("{} attempts", payloads.len());
        };
        assert_eq!(first, payload);
        assert_eq!(payload["external_id"], user.id.to_string());
        assert_eq!(payload["username"], format!("fo_{}", user.id.simple()));
        assert_eq!(payload["password_hasher"], "bcrypt");
        let digest = payload["password_digest"].as_str().unwrap();
        assert!(bcrypt::verify("synthetic-password", digest).unwrap());
        assert_eq!(
            *provider.calls.lock().unwrap(),
            ["ban user_fake", "member org_fake user_fake org:member"]
        );
        assert_eq!(*slept.borrow(), [Duration::from_secs(1)]);
    }

    #[test]
    fn a_lasting_rate_limit_ends_the_import_of_one_person() {
        let provider = Provider::default();
        let limited = (0..5).map(|_| Err(Error::rate_limited()));
        provider.answers.lock().unwrap().extend(limited);
        let slept = RefCell::new(Vec::new());
        let sleep = |time: Duration| slept.borrow_mut().push(time.as_secs());
        let refused = import_staff_user(&config(true), &staff("x"), "org", &provider, &sleep);
        assert!(refused.unwrap_err().is(Kind::RateLimited));
        assert_eq!(*slept.borrow(), [1, 2, 4, 8]);
        assert!(provider.calls.lock().unwrap().is_empty());
    }

    #[test]
    fn test_already_linked_staff_does_not_replace_provider_username() {
        let user = ImportedStaff {
            clerk_user_id: Some("user_already_linked".into()),
            ..staff("existing-password")
        };
        let provider = Provider::default();
        let sleep = |_| panic!("nothing to wait for");
        let subject = import_staff_user(&config(true), &user, "org_existing", &provider, &sleep);
        assert_eq!(subject.unwrap(), "user_already_linked");
        assert!(provider.payloads.lock().unwrap().is_empty());
        assert_eq!(
            *provider.calls.lock().unwrap(),
            ["member org_existing user_already_linked org:member"]
        );
    }

    #[test]
    fn neither_system_users_nor_foreign_digests_are_imported() {
        let refused = |user: ImportedStaff| {
            let sleep = |_| panic!("nothing to wait for");
            import_staff_user(&config(true), &user, "org", &Provider::default(), &sleep)
                .unwrap_err()
                .to_string()
        };
        let system = ImportedStaff {
            role: "system".into(),
            ..staff("x")
        };
        assert!(refused(system).contains("storefront actor"));
        let foreign = ImportedStaff {
            password_hash: "!clerk-only".into(),
            ..staff("x")
        };
        assert!(refused(foreign).contains("Unsupported password digest"));
    }
}
