//! Staff roles, invitations and their approval.

use std::{thread, time::Duration};

use actix_web::rt::{self, task::JoinHandle};
use diesel::{PgConnection, RunQueryDsl, connection::SimpleConnection, sql_query};
use firstout_backend::domain::{
    error::Error,
    permissions::{SALES_ORDERS, SALES_QUOTES, USERS_MANAGE},
};
use serde_json::{Value, json};

use crate::support::{
    Client, OWNER_EMAIL, Response, TestApp,
    clerk::Token,
    factories::{
        clerk::{membership_from_invitation, verified_person},
        roles::create_role,
    },
    row,
};

const CAPACITY: &str = "/api/v1/organisations/current/staff-capacity";
const INVITATIONS: &str = "/api/v1/organisations/current/invitations";
const CANDIDATE: &str = "user_invite_candidate";
const CANDIDATE_EMAIL: &str = "invite-candidate@example.com";

/// An app that asks Clerk for the member limit, and an organisation there with this limit.
async fn app_with_limit(limit: i64) -> (TestApp, Client) {
    let app = TestApp::with_config(|config| config.clerk_secret_key = "fixture-key".into()).await;
    let owner = app.owner().await;
    let organisation = app.clerk_org_id();
    let mut records = app.fakes().clerk.records();
    records
        .organisations
        .insert(organisation, json!({"max_allowed_memberships": limit}));
    records.next_id = "orginv_fixture".into();
    drop(records);
    (app, owner)
}

fn text<'a>(record: &'a Value, field: &str) -> &'a str {
    record[field].as_str().unwrap()
}

/// How many connections wait for a lock. Everything in this database is the test's own.
fn waiting(app: &TestApp) -> i64 {
    app.value(
        "SELECT to_jsonb(count(*)) AS value FROM pg_stat_activity
         WHERE datname = current_database() AND wait_event_type = 'Lock'",
        &[],
    )
    .as_i64()
    .unwrap()
}

/// Waits until this many connections are blocked, or until the request has answered without
/// blocking: the caller's assertion on the answer then says what went wrong.
async fn until_blocked(app: &TestApp, request: &JoinHandle<Response>, connections: i64) {
    for _ in 0..500 {
        if request.is_finished() || waiting(app) >= connections {
            return;
        }
        rt::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("{connections} connections should be waiting for a lock");
}

/// A superuser's open transaction that holds what `statement` locks, until `COMMIT`.
fn holding(app: &TestApp, statement: &str) -> PgConnection {
    let mut connection = app.admin();
    connection
        .batch_execute(&format!("BEGIN; {statement}"))
        .unwrap();
    connection
}

/// The candidate signs in at Clerk after accepting the invitation with this marker.
fn candidate_with(app: &TestApp, marker: &str, email: &str) -> Client {
    verified_person(app, CANDIDATE, email);
    let membership = membership_from_invitation(&app.clerk_org_id(), marker);
    let mut records = app.fakes().clerk.records();
    records
        .memberships_for_user
        .insert(CANDIDATE.into(), vec![membership]);
    drop(records);
    let token = Token::new(CANDIDATE).claim("sts", "active").sign();
    app.anonymous().with_bearer(&token)
}

/// The candidate's roles in the home business: none, or one.
fn candidate_roles(app: &TestApp) -> Vec<Value> {
    app.rows(
        "SELECT m.role FROM memberships m JOIN users u ON u.id = m.user_id
         WHERE u.clerk_user_id = $1 AND m.team_id = $2::uuid",
        &[CANDIDATE, &app.team_id().to_string()],
    )
}

/// Python calls `reconcile_invitations`; onboarding's `me` is the request that does.
async fn accept(app: &TestApp, marker: &str, email: &str) -> Vec<Value> {
    let candidate = candidate_with(app, marker, email);
    candidate.get("/api/v1/tenant-signup/me").await.expect(200);
    candidate_roles(app)
}

#[actix_web::test]
async fn test_staff_invitation_acceptance_uses_current_approval() {
    for change in [
        "label",
        "permissions",
        "snapshot mismatch",
        "legacy",
        "reissue accepted during delivery",
        "inviter disabled",
        "inviter narrowed",
        "revoked",
    ] {
        println!("{change}");
        acceptance_uses_current_approval(change).await;
    }
}

async fn acceptance_uses_current_approval(change: &str) {
    let (app, owner) = app_with_limit(12).await;
    let clerk = &app.fakes().clerk;
    let manager_role =
        create_role(&owner, "Invite supervisor", &[USERS_MANAGE, SALES_QUOTES]).await;
    let target_role = create_role(&owner, "Invite quote staff", &[SALES_QUOTES]).await;
    let target_slug = text(&target_role, "slug");
    let manager = app
        .staff("invite-supervisor@example.com", text(&manager_role, "slug"))
        .await;
    let manager_id = app.person("invite-supervisor@example.com").to_string();
    let body = json!({"email": CANDIDATE_EMAIL, "role": target_slug});
    let legacy = ["legacy", "reissue accepted during delivery"].contains(&change);
    let invite_id = if legacy {
        // Without approved keys. Production's trigger revokes it at once; Python's test
        // schema leaves it pending until the first acceptance revokes it.
        let id = app.value(
            "INSERT INTO tenant_invitations (id, team_id, email, role, status, invited_by_user_id, clerk_invitation_id)
             VALUES (gen_random_uuid(), $1::uuid, $2, $3, 'pending', $4::uuid, 'orginv_legacy')
             RETURNING to_jsonb(id) AS value",
            &[
                &app.team_id().to_string(),
                CANDIDATE_EMAIL,
                target_slug,
                &manager_id,
            ],
        );
        id.as_str().unwrap().to_owned()
    } else {
        let issued = manager.post(INVITATIONS, body.clone()).await.expect(201);
        text(&issued, "id").to_owned()
    };

    let role_path = |role: &Value| format!("/api/v1/roles/{}", text(role, "id"));
    match change {
        "snapshot mismatch" => {
            app.sql(
                "DELETE FROM role_permissions WHERE role_id = $1::uuid",
                &[text(&target_role, "id")],
            );
        }
        "label" => {
            let renamed = json!({"name": "Quote desk", "permissions": [SALES_QUOTES]});
            owner
                .patch(&role_path(&target_role), renamed)
                .await
                .expect(200);
        }
        "permissions" => {
            let orders = json!({"permissions": [SALES_ORDERS]});
            owner
                .patch(&role_path(&target_role), orders)
                .await
                .expect(200);
        }
        "inviter disabled" => {
            let path = format!("/api/v1/users/{manager_id}");
            owner
                .patch(&path, json!({"is_disabled": true}))
                .await
                .expect(200);
        }
        "inviter narrowed" => {
            let narrowed = json!({"permissions": [USERS_MANAGE]});
            owner
                .patch(&role_path(&manager_role), narrowed)
                .await
                .expect(200);
        }
        "revoked" => {
            let path = format!("{INVITATIONS}/{invite_id}");
            owner.delete(&path).await.expect(204);
        }
        _ => {}
    }

    let nobody: Vec<Value> = Vec::new();
    let joined = [json!({"role": target_slug})];
    let first = accept(&app, &invite_id, CANDIDATE_EMAIL).await;
    let directory = owner.get(INVITATIONS).await.expect(200);
    if change == "label" {
        assert_eq!(first, joined);
        assert_eq!(directory[0]["status"], "accepted");
    } else {
        assert_eq!(first, nobody);
        assert_eq!(directory[0]["status"], "revoked");
    }

    if change == "permissions" {
        let left_at_clerk = json!({
            "id": "orginv_fixture",
            "public_metadata": {"firstout_invitation_id": invite_id},
        });
        clerk
            .records()
            .invitations
            .insert(app.clerk_org_id(), vec![left_at_clerk]);
        let fresh = owner.post(INVITATIONS, body).await.expect(201);
        assert_ne!(fresh["id"], invite_id.as_str());
        assert_eq!(clerk.calls_to("revoke_invitation").len(), 1);
        assert_eq!(accept(&app, &invite_id, CANDIDATE_EMAIL).await, nobody);
        assert_eq!(
            accept(&app, text(&fresh, "id"), CANDIDATE_EMAIL).await,
            joined
        );
    } else if legacy {
        let mut members = vec![json!({"public_metadata": {"firstout_invitation_id": invite_id}})];
        members.extend((0..11).map(|index| json!({"id": format!("orgmem_{index}")})));
        clerk.records().members.insert(app.clerk_org_id(), members);
        let capacity = owner.get(CAPACITY).await.expect(200);
        assert_eq!(capacity["member_count"], 12);
        if change == "reissue accepted during delivery" {
            let fresh = reissue_while_accepting(&app, &owner, body, &invite_id).await;
            assert_eq!(candidate_roles(&app), joined);
            let fresh = fresh.expect(201);
            assert_ne!(fresh["id"], invite_id.as_str());
            assert_eq!(fresh["status"], "accepted");
            assert!(clerk.calls_to("invite").is_empty());
            return;
        }
        let fresh = owner.post(INVITATIONS, body).await.expect(201);
        assert_ne!(fresh["id"], invite_id.as_str());
        assert_eq!(fresh["delivery_confirmed"], true);
        assert_eq!(owner.get(CAPACITY).await.expect(200)["pending_count"], 0);
        assert!(clerk.calls_to("invite").is_empty());
        assert_eq!(
            accept(&app, &invite_id, "different@example.com").await,
            nobody
        );
        assert_eq!(accept(&app, &invite_id, CANDIDATE_EMAIL).await, joined);
        assert_eq!(accept(&app, &invite_id, CANDIDATE_EMAIL).await, joined);
    }
}

/// Lets the recipient finish signing in after the fresh approval commits and before its
/// delivery starts. Python patches `unit_of_work`; here locks put the three transactions in
/// that order:
///
/// 1. `gate` stops the approval at its insert, while it holds the business's row.
/// 2. The recipient's sign-in then waits for that row.
/// 3. `turnstile` queues for the whole table. Those two already have their place in it, but
///    the delivery comes after `turnstile`, and so after both.
async fn reissue_while_accepting(
    app: &TestApp,
    owner: &Client,
    body: Value,
    marker: &str,
) -> Response {
    let candidate = candidate_with(app, marker, CANDIDATE_EMAIL);
    let mut gate = holding(app, "LOCK TABLE tenant_invitations IN SHARE MODE");
    let owner = owner.clone();
    let approval = rt::spawn(async move { owner.post(INVITATIONS, body).await });
    until_blocked(app, &approval, 1).await;
    let sign_in = rt::spawn(async move { candidate.get("/api/v1/tenant-signup/me").await });
    until_blocked(app, &sign_in, 2).await;
    let mut queued = app.admin();
    let turnstile = thread::spawn(move || {
        queued.batch_execute("BEGIN; LOCK TABLE teams IN EXCLUSIVE MODE; COMMIT")
    });
    until_blocked(app, &sign_in, 3).await;
    gate.batch_execute("COMMIT").unwrap();

    let signed_in = sign_in.await.unwrap();
    assert_eq!(signed_in.status(), 200, "{}", signed_in.text());
    turnstile.join().unwrap().unwrap();
    approval.await.unwrap()
}

#[actix_web::test]
async fn test_staff_delegation_uses_current_permission_ceiling() {
    for operation in ["assign", "enable", "invite"] {
        println!("{operation}");
        let (app, owner) = app_with_limit(12).await;
        create_role(&owner, "Quote supervisors", &[USERS_MANAGE, SALES_QUOTES]).await;
        create_role(&owner, "Quote staff", &[SALES_QUOTES]).await;
        create_role(&owner, "Order staff", &[SALES_ORDERS]).await;
        app.create_staff("supervisor@example.com", "quote-supervisors");
        let member = app
            .create_staff("member@example.com", "quote-staff")
            .to_string();
        let orders = app
            .create_staff("orders@example.com", "order-staff")
            .to_string();
        let member_path = format!("/api/v1/users/{member}");
        let orders_path = format!("/api/v1/users/{orders}");
        owner
            .patch(&orders_path, json!({"is_disabled": true}))
            .await
            .expect(200);
        let supervisor = app.sign_in("supervisor@example.com").await;

        let denied = match operation {
            "assign" => {
                supervisor
                    .patch(&member_path, json!({"role": "order-staff"}))
                    .await
            }
            "enable" => {
                supervisor
                    .patch(&orders_path, json!({"is_disabled": false}))
                    .await
            }
            _ => {
                let body = json!({"email": "orders-invite@example.com", "role": "order-staff"});
                supervisor.post(INVITATIONS, body).await
            }
        };
        assert_eq!(denied.status(), 403, "{}", denied.text());
        assert!(app.fakes().clerk.calls_to("invite").is_empty());
        let staff = supervisor.get("/api/v1/users").await.expect(200);
        assert_eq!(row(&staff, "id", &member)["role"], "quote-staff");
        assert_eq!(row(&staff, "id", &orders)["is_disabled"], true);
        assert_eq!(supervisor.get(INVITATIONS).await.expect(200), json!([]));

        let allowed = supervisor
            .patch(&member_path, json!({"role": "quote-supervisors"}))
            .await
            .expect(200);
        assert_eq!(allowed["role"], "quote-supervisors");
        let body = json!({"email": "quotes-invite@example.com", "role": "quote-staff"});
        let allowed = supervisor.post(INVITATIONS, body).await.expect(201);
        assert_eq!(allowed["role"], "quote-staff");

        let profile = supervisor
            .patch("/api/v1/profile", json!({"role": "quote-staff"}))
            .await;
        assert_eq!(profile.status(), 422);
        let me = supervisor.get("/api/v1/auth/me").await.expect(200);
        assert_eq!(me["role"], "quote-supervisors");
    }
}

#[actix_web::test]
async fn test_delegated_directory_invite_capacity_retry_and_owner_protections() {
    let (app, owner) = app_with_limit(11).await;
    let clerk = &app.fakes().clerk;
    let owner_path = format!("/api/v1/users/{}", app.person(OWNER_EMAIL));
    let role = create_role(&owner, "Staff administration fixture", &[USERS_MANAGE]).await;
    let assistant = create_role(&owner, "Staff assistant fixture", &[]).await;
    let assistant_slug = text(&assistant, "slug");
    let manager_id = app.create_staff("manager@example.com", text(&role, "slug"));
    app.sql(
        "UPDATE users SET display_name = 'Manager' WHERE id = $1::uuid",
        &[&manager_id.to_string()],
    );
    let regular_id = app.create_staff("ordinary-staff@example.com", "till");
    let manager_path = format!("/api/v1/users/{manager_id}");
    let regular_path = format!("/api/v1/users/{regular_id}");
    let members = (0..10).map(|index| json!({"id": format!("orgmem_{index}")}));
    clerk
        .records()
        .members
        .insert(app.clerk_org_id(), members.collect());
    clerk.fail_next("invite", Error::external("Clerk temporarily unavailable"));

    let regular = app.sign_in("ordinary-staff@example.com").await;
    assert_eq!(regular.get(CAPACITY).await.status(), 403);
    assert_eq!(regular.get(INVITATIONS).await.status(), 403);

    let manager = app.sign_in("manager@example.com").await;
    assert_eq!(manager.get("/api/v1/users").await.status(), 200);
    let capacity = manager.get(CAPACITY).await.expect(200);
    let mut fields: Vec<&String> = capacity.as_object().unwrap().keys().collect();
    fields.sort();
    assert_eq!(
        fields,
        [
            "active_count",
            "max_members",
            "member_count",
            "pending_count"
        ]
    );
    assert!(capacity["active_count"].as_i64() < Some(10));
    assert_eq!(capacity["member_count"], 10);
    assert_eq!(capacity["pending_count"], 0);
    assert_eq!(capacity["max_members"], 11);

    let status = async |path: &str, change: Value| manager.patch(path, change).await.status();
    assert_eq!(status(&owner_path, json!({"is_disabled": true})).await, 403);
    assert_eq!(status(&regular_path, json!({"role": "owner"})).await, 403);
    let new_owner = json!({"email": "new-owner@example.com", "role": "owner"});
    assert_eq!(manager.post(INVITATIONS, new_owner).await.status(), 403);
    assert_eq!(status(&manager_path, json!({"role": "till"})).await, 409);
    let own_profile = manager
        .patch(&manager_path, json!({"display_name": "Staff Manager"}))
        .await
        .expect(200);
    assert_eq!(own_profile["display_name"], "Staff Manager");
    assert_eq!(own_profile["can_edit_display_name"], true);

    let invitation = json!({"email": "new-staff@example.com", "role": assistant_slug});
    let failed = manager.post(INVITATIONS, invitation.clone()).await;
    assert_eq!(failed.status(), 502, "{}", failed.text());
    let pending = manager.get(INVITATIONS).await.expect(200)[0].clone();
    assert_eq!(pending["status"], "pending");
    assert_eq!(pending["delivery_confirmed"], false);
    assert_eq!(manager.get(CAPACITY).await.expect(200)["pending_count"], 1);
    let another = json!({"email": "other-staff@example.com", "role": assistant_slug});
    let full = manager.post(INVITATIONS, another).await;
    assert_eq!(full.status(), 400);
    assert!(
        full.detail().contains("supports 11 staff"),
        "{}",
        full.detail()
    );
    let retried = manager.post(INVITATIONS, invitation).await.expect(201);
    assert_eq!(retried["delivery_confirmed"], true);
    assert_eq!(retried["id"], pending["id"]);
    assert_eq!(clerk.calls_to("invite").len(), 2);
    let path = format!("{INVITATIONS}/{}", text(&pending, "id"));
    assert_eq!(manager.delete(&path).await.status(), 204);
    assert_eq!(manager.get(CAPACITY).await.expect(200)["pending_count"], 0);
    assert_eq!(owner.get("/api/v1/auth/me").await.status(), 200);
}

#[actix_web::test]
async fn test_owner_operations_recheck_permission_after_the_team_lock() {
    for mutation in ["member grant", "owner invite", "owner revoke"] {
        println!("{mutation}");
        let (app, owner) = app_with_limit(10).await;
        let clerk = &app.fakes().clerk;
        let owner_path = format!("/api/v1/users/{}", app.person(OWNER_EMAIL));
        let acting_id = app.create_staff("acting-owner@example.com", "owner");
        let managers = create_role(&owner, "Delegated managers", &[USERS_MANAGE]).await;
        let pending_owner = json!({"email": "pending-owner@example.com", "role": "owner"});
        let mut pending = String::new();
        if mutation == "owner revoke" {
            let accepted = owner
                .post(INVITATIONS, pending_owner.clone())
                .await
                .expect(201);
            pending = text(&accepted, "id").to_owned();
            clerk.forget_calls();
        }
        let acting = app.sign_in("acting-owner@example.com").await;

        // The request has passed the permission check as an owner and waits for the team
        // lock, while the change of that owner's role commits.
        let lock = format!(
            "SELECT 1 FROM teams WHERE id = '{}' FOR UPDATE",
            app.team_id()
        );
        let mut change = holding(&app, &lock);
        let request = rt::spawn(async move {
            match mutation {
                "member grant" => {
                    acting
                        .patch(&owner_path, json!({"is_disabled": true}))
                        .await
                }
                "owner invite" => acting.post(INVITATIONS, pending_owner).await,
                _ => acting.delete(&format!("{INVITATIONS}/{pending}")).await,
            }
        });
        until_blocked(&app, &request, 1).await;
        sql_query("UPDATE users SET role = $1 WHERE id = $2::uuid")
            .bind::<diesel::sql_types::Text, _>(text(&managers, "slug"))
            .bind::<diesel::sql_types::Text, _>(acting_id.to_string())
            .execute(&mut change)
            .unwrap();
        change.batch_execute("COMMIT").unwrap();

        let response = request.await.unwrap();
        assert_eq!(response.status(), 403, "{}", response.text());
        assert!(
            response.detail().contains("Only an owner"),
            "{}",
            response.detail()
        );
        assert!(clerk.calls_to("invite").is_empty());
        assert!(clerk.calls_to("revoke_invitation").is_empty());
    }
}
