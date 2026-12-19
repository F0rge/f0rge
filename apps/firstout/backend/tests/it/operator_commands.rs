//! The operator's commands on a real database, with Clerk faked. Their rules are tested in
//! `src/domain/operator_commands.rs` and `src/application/operator_commands.rs`.

use std::{
    collections::HashMap,
    process::{Command, Output},
    sync::Mutex,
    time::Duration,
};

use firstout_backend::{
    application::{
        operator_commands::{check_cutover, import_staff, staff_inventory},
        ports::{NewOrganisation, StaffImport},
    },
    domain::{error::Result, operator_commands::compare_access},
};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::TestApp;

fn no_wait(_: Duration) {
    panic!("nothing to wait for");
}

/// Everybody who is not a system user, and who they are at Clerk.
fn link_everyone(app: &TestApp) -> Vec<(Uuid, String)> {
    let people = app.rows(
        "SELECT id, email FROM users WHERE NOT is_disabled AND role <> 'system' ORDER BY email",
        &[],
    );
    let organisation = {
        let id = people[0]["id"].as_str().unwrap().parse().unwrap();
        app.link_to_clerk(id);
        app.clerk_org_id()
    };
    people
        .iter()
        .map(|person| {
            let id: Uuid = person["id"].as_str().unwrap().parse().unwrap();
            app.link_to_clerk(id);
            let subject = format!("user_test_{}", id.simple());
            let mut clerk = app.fakes().clerk.records();
            clerk.users.insert(
                subject.clone(),
                json!({
                    "id": subject,
                    "external_id": id,
                    "password_enabled": true,
                    "primary_email_address_id": "verified",
                    "email_addresses": [{
                        "id": "verified",
                        "email_address": person["email"],
                        "verification": {"status": "verified"},
                    }],
                }),
            );
            let members = clerk.members.entry(organisation.clone()).or_default();
            members.push(json!({"id": "om_verified", "public_user_data": {"user_id": subject}}));
            (id, subject)
        })
        .collect()
}

#[actix_web::test]
async fn test_readonly_cutover_gate_refuses_new_legacy_portal_account() {
    let app = TestApp::new().await;
    let people = link_everyone(&app);
    let check = || check_cutover(app.state()).unwrap();
    let staff = i64::try_from(people.len()).unwrap();

    let baseline = check();
    assert!(baseline.ready);
    assert_eq!(
        (
            baseline.active_staff,
            baseline.verified_staff,
            baseline.unbound_portal_accounts
        ),
        (staff, staff, 0)
    );
    let (first, subject) = &people[0];
    let remote = |change: &dyn Fn(&mut Value)| {
        change(app.fakes().clerk.records().users.get_mut(subject).unwrap());
    };
    for flag in ["banned", "locked"] {
        remote(&|user| user[flag] = json!(true));
        let blocked = check();
        assert!(!blocked.ready);
        assert_eq!(blocked.unready_staff, 1);
        remote(&|user| user[flag] = json!(false));
    }
    // An imported person must be the same one, with their password.
    for (field, good) in [
        ("external_id", json!(first)),
        ("password_enabled", json!(true)),
    ] {
        remote(&|user| user[field] = Value::Null);
        assert_eq!(check().unready_staff, 1, "{field}");
        remote(&|user| user[field] = good.clone());
    }
    assert!(check().ready);

    let other = app.add_team("preflight-second-org");
    app.sql(
        "INSERT INTO memberships (id, user_id, team_id, role, permission_source, is_disabled, is_legacy_home, created_at, updated_at)
         VALUES (gen_random_uuid(), $1::uuid, $2::uuid, 'buyer', 'membership', false, false, now(), now())",
        &[&first.to_string(), &other.to_string()],
    );
    let blocked = check();
    assert!(!blocked.ready);
    assert_eq!(blocked.unready_staff, 1);
    let home = "user_id = $1::uuid AND is_legacy_home";
    let disable_home = |disabled: bool| {
        let update = format!("UPDATE memberships SET is_disabled = {disabled} WHERE {home}");
        assert_eq!(app.sql(&update, &[&first.to_string()]), 1);
    };
    disable_home(true);
    assert!(!check().ready);
    let member = json!({"id": "om_verified", "public_user_data": {"user_id": subject}});
    app.fakes()
        .clerk
        .records()
        .members
        .insert("org_preflight-second-org".into(), vec![member]);
    assert!(check().ready);
    // Readiness never re-enables a disabled membership.
    let is_disabled =
        format!("SELECT to_jsonb(is_disabled) AS value FROM memberships WHERE {home}");
    assert_eq!(app.value(&is_disabled, &[&first.to_string()]), true);
    disable_home(false);

    let customer = insert_trade_customer(&app);
    app.sql(
        "INSERT INTO customer_portal_users (id, team_id, customer_id, email, password_hash, is_disabled, created_at, updated_at)
         VALUES (gen_random_uuid(), $1::uuid, $2::uuid, 'late-legacy@example.com', 'preserved-old-hash', false, now(), now())",
        &[&app.team_id().to_string(), &customer],
    );
    let blocked = check();
    assert!(!blocked.ready);
    assert_eq!(
        (
            blocked.enabled_portal_accounts,
            blocked.unbound_portal_accounts
        ),
        (1, 1)
    );
    let portal = app.rows(
        "SELECT password_hash, is_disabled FROM customer_portal_users",
        &[],
    );
    assert_eq!(
        json!(portal),
        json!([{"password_hash": "preserved-old-hash", "is_disabled": false}])
    );
    // Bound by its customer to a person at Clerk it counts; revoked it does not.
    app.sql(
        "INSERT INTO portal_access (id, clerk_user_id, organisation_id, portal_user_id, customer_id, customer_name, email, created_at, updated_at)
         SELECT gen_random_uuid(), 'user_customer', team_id, id, customer_id, 'Late', email, now(), now() FROM customer_portal_users",
        &[],
    );
    assert!(check().ready);
    app.sql("UPDATE portal_access SET revoked_at = now()", &[]);
    assert_eq!(check().unbound_portal_accounts, 1);
}

/// `POST /customers` belongs to a later lane.
fn insert_trade_customer(app: &TestApp) -> String {
    let id = Uuid::new_v4().to_string();
    app.sql(
        "INSERT INTO customers (id, team_id, name, customer_type, created_at, updated_at)
         VALUES ($1::uuid, $2::uuid, 'Late legacy portal customer', 'trade', now(), now())",
        &[&id, &app.team_id().to_string()],
    );
    id
}

/// Clerk as the import sees it: people appear when they are created.
#[derive(Default)]
struct ImportedClerk {
    people: Mutex<HashMap<String, Value>>,
    created: Mutex<Vec<Value>>,
    organisations: Mutex<Vec<NewOrganisation>>,
    calls: Mutex<Vec<String>>,
}

impl StaffImport for ImportedClerk {
    fn create_user(&self, payload: &Value) -> Result<String> {
        self.created.lock().unwrap().push(payload.clone());
        let id = format!("user_{}", payload["external_id"].as_str().unwrap());
        let person = json!({"id": id, "external_id": payload["external_id"]});
        self.people.lock().unwrap().insert(id.clone(), person);
        Ok(id)
    }

    fn user(&self, subject: &str) -> Result<Value> {
        Ok(self.people.lock().unwrap()[subject].clone())
    }

    fn ensure_organisation(&self, request: &NewOrganisation) -> Result<String> {
        self.organisations.lock().unwrap().push(request.clone());
        Ok("org_legacy_seven".into())
    }

    fn ban_user(&self, subject: &str) -> Result<()> {
        self.calls.lock().unwrap().push(format!("ban {subject}"));
        Ok(())
    }

    fn create_membership(&self, org_id: &str, subject: &str, role: &str) -> Result<()> {
        let call = format!("member {org_id} {subject} {role}");
        self.calls.lock().unwrap().push(call);
        Ok(())
    }
}

const STAFF: &str = "SELECT id, email, password_hash, role, token_version, is_disabled
    FROM users WHERE role <> 'system' ORDER BY id";

#[actix_web::test]
async fn test_staff_import_dryrun_and_all_seven_legacy_users_keep_hashes_and_roles() {
    let app = TestApp::with_config(|config| config.clerk_import_enabled = true).await;
    for index in 0..7 - app.rows(STAFF, &[]).len() {
        app.create_staff(&format!("extra-legacy-{index}@example.com"), "owner");
    }
    app.sql("UPDATE users SET clerk_user_id = NULL", &[]);
    app.sql("UPDATE teams SET clerk_org_id = NULL", &[]);
    // The harness leaves no digest; Python's fixtures have real ones.
    let digest = "$2b$12$CCCCCCCCCCCCCCCCCCCCC.E5YPO9kmyuRGyh0XouQYb4YMJKvyOeW";
    app.sql(
        "UPDATE users SET password_hash = $1 WHERE password_hash = 'fixture'",
        &[digest],
    );
    app.sql(
        "UPDATE users SET is_disabled = true WHERE email = 'till@example.com'",
        &[],
    );
    let before = app.rows(STAFF, &[]);
    let clerk = ImportedClerk::default();
    let import = |commit| import_staff(app.state(), &clerk, app.team_id(), commit, &no_wait);

    let preview = import(false).unwrap();
    assert!(preview.dry_run);
    assert_eq!((preview.staff_count, preview.disabled_count), (7, 1));
    assert_eq!(
        (preview.excluded_system_count, preview.imported_count),
        (1, 0)
    );
    assert!(clerk.created.lock().unwrap().is_empty());

    let report = import(true).unwrap();
    assert_eq!(report.imported_count, 7);
    {
        let organisations = clerk.organisations.lock().unwrap();
        let [organisation] = organisations.as_slice() else {
            panic!("{} organisations", organisations.len());
        };
        assert_eq!(organisation.max_members, 7);
        assert_eq!(organisation.slug, "firstout");
    }
    // Includes the initial owner creation before organisation creation, then all seven member
    // imports. Both paths must satisfy required-username instances.
    let payloads = clerk.created.lock().unwrap().clone();
    assert_eq!(payloads.len(), 8);
    for payload in &payloads {
        let original = before
            .iter()
            .find(|user| user["id"] == payload["external_id"]);
        let original = original.unwrap();
        let id: Uuid = original["id"].as_str().unwrap().parse().unwrap();
        assert_eq!(payload["username"], format!("fo_{}", id.simple()));
        assert_eq!(payload["email_address"], json!([original["email"]]));
        assert_eq!(payload["password_digest"], original["password_hash"]);
        assert_eq!(payload["password_hasher"], "bcrypt");
    }
    let again = payloads[1..]
        .iter()
        .find(|payload| payload["external_id"] == payloads[0]["external_id"]);
    assert_eq!(again, Some(&payloads[0]));
    assert_eq!(app.rows(STAFF, &[]), before);
    let unlinked = "SELECT email FROM users WHERE role <> 'system' AND clerk_user_id IS DISTINCT FROM 'user_' || id";
    assert_eq!(app.rows(unlinked, &[]), [Value::Null; 0]);
    assert_eq!(app.clerk_org_id(), "org_legacy_seven");
    let count = |kind: &str| {
        let calls = clerk.calls.lock().unwrap();
        calls.iter().filter(|call| call.starts_with(kind)).count()
    };
    assert_eq!((count("ban "), count("member org_legacy_seven ")), (1, 7));

    // A repeat finds everybody and creates nobody.
    let repeated = import(true).unwrap();
    assert_eq!(
        (repeated.already_linked_count, repeated.imported_count),
        (7, 7)
    );
    assert_eq!(clerk.created.lock().unwrap().len(), 8);
    assert_eq!(clerk.organisations.lock().unwrap().len(), 1);
}

/// The ID that recognises an organisation an earlier attempt, also Python's, created.
#[actix_web::test]
async fn the_import_marks_its_organisation_as_python_did() {
    let app = TestApp::with_config(|config| config.clerk_import_enabled = true).await;
    let team = "7b0c2f4e-6a1d-4c53-9d0e-1f2a3b4c5d6e";
    app.sql(
        "INSERT INTO teams (id, name, slug, status, created_at, updated_at) VALUES ($1::uuid, 'Marked', 'marked', 'active', now(), now())",
        &[team],
    );
    let owner = app
        .create_staff("marked-owner@example.com", "owner")
        .to_string();
    app.sql(
        "UPDATE users SET team_id = $1::uuid, clerk_user_id = NULL, password_hash = '$2b$12$x' WHERE id = $2::uuid",
        &[team, &owner],
    );
    let clerk = ImportedClerk::default();
    let report = import_staff(app.state(), &clerk, team.parse().unwrap(), true, &no_wait).unwrap();
    assert_eq!(report.imported_count, 1);
    let organisations = clerk.organisations.lock().unwrap();
    assert_eq!(
        organisations[0].operation_id,
        "8079cf96-c8b6-544b-9b23-bfc9f1c46663"
    );
    assert_eq!(organisations[0].max_members, 5);
}

#[actix_web::test]
async fn a_staff_import_needs_its_switch_an_owner_and_known_digests() {
    let app = TestApp::new().await;
    let clerk = ImportedClerk::default();
    let refused = |app: &TestApp, team| {
        let answer = import_staff(app.state(), &clerk, team, true, &no_wait);
        answer.unwrap_err().to_string()
    };
    assert!(refused(&app, Uuid::new_v4()).contains("existing active home organisation"));
    assert!(refused(&app, app.team_id()).contains("CLERK_IMPORT_ENABLED"));

    let app = TestApp::with_config(|config| config.clerk_import_enabled = true).await;
    app.sql("UPDATE users SET clerk_user_id = NULL", &[]);
    let owners = |disabled: bool| {
        let update = format!("UPDATE users SET is_disabled = {disabled} WHERE role = 'owner'");
        app.sql(&update, &[]);
    };
    owners(true);
    assert!(refused(&app, app.team_id()).contains("An active home owner is required"));
    owners(false);
    app.create_staff("no-digest@example.com", "till");
    assert!(refused(&app, app.team_id()).contains("Unsupported staff hashes"));
    assert!(clerk.created.lock().unwrap().is_empty());
}

fn operator(app: &TestApp, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_operator"))
        .args(arguments)
        .current_dir(std::env::temp_dir())
        .env_clear()
        .env("DATABASE_URL", app.app_url())
        .output()
        .unwrap()
}

#[actix_web::test]
async fn an_inventory_shows_lost_access_and_no_digest() {
    let app = TestApp::new().await;
    let before = staff_inventory(app.state()).unwrap();
    let keys = |email: &str| {
        let person = before.iter().find(|person| person.email == email).unwrap();
        person.permissions.len()
    };
    assert_eq!(keys("owner@example.com"), 20);
    assert_eq!(keys("buyer@example.com"), 3);

    // Through the program, whose files replace Python's.
    let path = std::env::temp_dir().join(format!("irel-inventory-{}.json", Uuid::new_v4()));
    let [old, new] = [path.with_extension("old"), path.with_extension("new")];
    let (old, new) = (old.to_str().unwrap(), new.to_str().unwrap());
    let snapshot = |file: &str| {
        let done = operator(&app, &["staff-inventory", "snapshot", file]);
        assert!(
            done.status.success(),
            "{}",
            String::from_utf8_lossy(&done.stderr)
        );
        std::fs::read_to_string(file).unwrap()
    };
    let text = snapshot(old);
    assert!(!text.contains("hash") && !text.contains("$2b$") && text.ends_with("]\n"));
    let compare = || {
        let done = operator(&app, &["staff-inventory", "compare", old, new]);
        let report: Value = serde_json::from_slice(&done.stdout).unwrap();
        (done.status.code().unwrap(), report)
    };
    snapshot(new);
    assert_eq!(compare(), (0, json!({"passed": true, "failures": []})));
    app.sql(
        "DELETE FROM role_permissions WHERE key = 'po.raise' AND role_id IN (SELECT id FROM roles WHERE slug = 'buyer')",
        &[],
    );
    snapshot(new);
    let buyer = app.person("buyer@example.com");
    let fault = format!("Reduced permissions for {buyer}");
    assert_eq!(
        compare(),
        (1, json!({"passed": false, "failures": [fault]}))
    );
    assert_eq!(
        compare_access(&before, &staff_inventory(app.state()).unwrap()),
        [fault]
    );
    for file in [old, new] {
        std::fs::remove_file(file).unwrap();
    }

    app.sql(
        "DELETE FROM memberships WHERE user_id = $1::uuid",
        &[&buyer.to_string()],
    );
    let missing = staff_inventory(app.state()).unwrap_err().to_string();
    assert!(missing.contains("missing legacy home memberships"));
}

#[actix_web::test]
async fn the_operator_program_stops_safely() {
    let app = TestApp::new().await;
    let usage = operator(&app, &[]);
    assert_eq!(usage.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&usage.stderr).contains("usage: operator"));

    // No key for Clerk: nobody can be verified, and the answer names nobody.
    let preflight = operator(&app, &["clerk-preflight"]);
    assert_eq!(preflight.status.code(), Some(2));
    let counts: Value = serde_json::from_slice(&preflight.stdout).unwrap();
    assert_eq!(counts["ready"], false);
    assert_eq!(counts["verified_staff"], 0);
    assert!(!String::from_utf8_lossy(&preflight.stdout).contains('@'));

    let preview = operator(
        &app,
        &["import-staff", "--team-id", &app.team_id().to_string()],
    );
    let report: Value = serde_json::from_slice(&preview.stdout).unwrap();
    assert_eq!(
        (&report["dry_run"], &report["staff_count"]),
        (&json!(true), &json!(5))
    );

    let cutover = operator(&app, &["tenant-cutover", "activate"]);
    assert_eq!(cutover.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&cutover.stderr).contains("no runtime fallback"));
}
