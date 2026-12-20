//! The in-process MCP actor seam and the permission keys each requirement enforces.

use actix_web::http::Method;
use firstout_backend::{
    application::staff_access::{self, Credential},
    domain::{
        error::Kind,
        identity::McpActor,
        permissions::{Require, role_preset},
    },
};
use futures_util::future::join;
use serde_json::json;
use uuid::Uuid;

use crate::support::{
    OWNER_EMAIL, TestApp,
    factories::mcp::{pause_inserts, remove_trigger},
};

const ME: &str = "/api/v1/auth/me";
const LOCATIONS: &str = "/api/v1/locations";
const STAFF_ROLES: [&str; 4] = ["buyer", "warehouse", "till", "books"];

/// Adds a colleague with this role and returns the actor for them.
fn actor(app: &TestApp, role: &str) -> McpActor {
    let email = format!("mcp-actor-{role}@example.com");
    app.create_staff(&email, role);
    app.mcp_actor(&email)
}

#[actix_web::test]
async fn test_actor_runs_real_routes_under_the_routes_own_permission_check() {
    let app = TestApp::new().await;
    let (warehouse, till) = (actor(&app, "warehouse"), actor(&app, "till"));
    let bay = json!({"name": "Actor seam bay", "type": "warehouse"});

    let client = app.anonymous().acting_as(warehouse.clone());
    assert_eq!(
        client.get(ME).await.expect(200)["id"],
        warehouse.user_id().to_string()
    );
    client.post(LOCATIONS, bay.clone()).await.expect(201);

    let client = app.anonymous().acting_as(till.clone());
    assert_eq!(
        client.get(ME).await.expect(200)["id"],
        till.user_id().to_string()
    );
    let refused = client.post(LOCATIONS, bay).await;
    assert_eq!(
        (refused.status(), refused.detail().as_str()),
        (403, "Forbidden")
    );

    // The in-process request has no external host, so no Host value is needed or checked.
    let strict = app.reconfigured(|config| config.cookie_secure = true).await;
    let client = strict
        .acting_as(warehouse)
        .with_header("host", "in-process.invalid");
    assert_eq!(client.get(ME).await.status(), 200);
}

#[actix_web::test]
async fn test_external_request_cannot_become_an_actor() {
    let app = TestApp::new().await;
    let owner = actor(&app, "owner");
    let (id, org) = (owner.user_id().to_string(), owner.clerk_org_id().to_owned());
    let hostile = app
        .anonymous()
        .with_header("X-Mcp-Actor", &id)
        .with_header("X-Firstout-Mcp-Actor", &format!("{id}:{org}"))
        .with_header("X-User-Id", &id)
        .with_header("X-Clerk-Org-Id", &org)
        .with_header("X-Forwarded-User", "mcp-actor-owner@example.com")
        .with_cookie("mcp_actor", &id)
        .with_cookie("firstout_session", &id);
    let body = json!({"mcp_actor": {"user_id": id, "clerk_org_id": org}});

    assert_eq!(hostile.get(ME).await.status(), 401);
    assert_eq!(hostile.post(LOCATIONS, body).await.status(), 401);
    for scheme in ["Bearer", "McpActor"] {
        let forged = hostile
            .clone()
            .with_header("Authorization", &format!("{scheme} {id}"));
        assert_eq!(forged.get(ME).await.status(), 401);
    }

    // Hold the actor inside an authorised write for the entire external request.
    let tool = app.anonymous().acting_as(owner);
    let mut write = pause_inserts(&app, "locations");
    let bay = json!({"name":"Overlap bay", "type":"warehouse"});
    let (created, external) = join(tool.post(LOCATIONS, bay), async {
        write.wait_for_waiting(1).await;
        let response = hostile.get(ME).await;
        write.release();
        response
    })
    .await;
    remove_trigger(&app);
    assert_eq!((created.status(), external.status()), (201, 401));
    assert_eq!(tool.get(ME).await.status(), 200);
}

#[actix_web::test]
async fn test_actor_ends_with_its_block_and_never_combines_with_a_bearer() {
    let app = TestApp::new().await;
    let warehouse = actor(&app, "warehouse");
    let client = app.anonymous();
    assert_eq!(
        client
            .clone()
            .acting_as(warehouse.clone())
            .get(ME)
            .await
            .status(),
        200
    );
    assert_eq!(client.get(ME).await.status(), 401);

    // A conflict inside the authenticated handler also ends the actor's scope.
    let duplicate = json!({"name":"Bedfordview", "type":"warehouse"});
    let refused = client
        .clone()
        .acting_as(warehouse.clone())
        .post(LOCATIONS, duplicate)
        .await;
    assert_eq!(refused.status(), 409);
    assert_eq!(refused.detail(), "A location with this name already exists");
    assert_eq!(client.get(ME).await.status(), 401);

    // A valid sign-in for someone else neither wins nor is silently ignored.
    let owner = app.sign_in(OWNER_EMAIL).await;
    assert_eq!(
        owner.clone().acting_as(warehouse).get(ME).await.status(),
        401
    );
    assert_eq!(app.anonymous().get(ME).await.status(), 401);
    assert_eq!(owner.get(ME).await.expect(200)["role"], "owner");
}

#[actix_web::test]
async fn test_actor_is_refused_when_current_access_is_gone() {
    for (breakage, status) in [
        ("disabled_user", 401),
        ("system_user", 401),
        ("disabled_membership", 401),
        ("suspended_team", 403),
        ("other_organisation", 401),
        ("unknown_user", 401),
        ("other_team", 401),
    ] {
        let app = TestApp::new().await;
        let working = actor(&app, "warehouse");
        assert_eq!(
            app.anonymous()
                .acting_as(working.clone())
                .get(ME)
                .await
                .status(),
            200
        );
        let (user, org, team) = (
            working.user_id(),
            working.clerk_org_id().to_owned(),
            working.team_id(),
        );
        let id = user.to_string();
        let broken = match breakage {
            "disabled_user" => {
                app.sql(
                    "UPDATE users SET is_disabled = true WHERE id = $1::uuid",
                    &[&id],
                );
                working
            }
            "system_user" => {
                app.sql(
                    "UPDATE users SET role = 'system' WHERE id = $1::uuid",
                    &[&id],
                );
                working
            }
            "disabled_membership" => {
                app.sql(
                    "UPDATE memberships SET is_disabled = true WHERE user_id = $1::uuid",
                    &[&id],
                );
                working
            }
            "suspended_team" => {
                app.sql(
                    "UPDATE teams SET status = 'suspended' WHERE id = $1::uuid",
                    &[&team.to_string()],
                );
                working
            }
            "other_organisation" => {
                app.add_team("actor-other");
                McpActor::new(user, "org_actor-other", team).unwrap()
            }
            // The organisation resolves to this team, but the token belongs to another.
            "other_team" => McpActor::new(user, &org, Uuid::new_v4()).unwrap(),
            _ => McpActor::new(Uuid::new_v4(), &org, team).unwrap(),
        };
        let client = app.anonymous().acting_as(broken);
        assert_eq!(client.get(ME).await.status(), status, "{breakage}");
        assert_eq!(
            client.post(LOCATIONS, json!({})).await.status(),
            status,
            "{breakage}"
        );
    }
}

#[actix_web::test]
async fn test_exposed_keys_are_the_keys_each_dependency_enforces() {
    let app = TestApp::new().await;
    for role in STAFF_ROLES {
        let caller = actor(&app, role);
        let credential = Credential::Mcp(caller.clone());
        for (name, require) in Require::ALL {
            let held = role_preset(role).unwrap().keys;
            let permitted = require.0.is_empty() || require.0.iter().any(|key| held.contains(key));
            let answer = app.state().tx(None, |tx| {
                let identity = staff_access::enter(tx, &credential)?;
                assert_eq!(identity.user_id, caller.user_id());
                assert_eq!(identity.team_id, caller.team_id());
                staff_access::require(tx, *require)
            });
            if let Err(error) = &answer {
                assert_eq!(
                    (error.kind(), error.to_string().as_str()),
                    (Some(Kind::Forbidden), "Forbidden")
                );
            }
            assert_eq!(answer.is_ok(), permitted, "{role} {name}");
        }
    }
}

#[actix_web::test]
async fn test_signed_in_requests_are_forbidden_exactly_without_an_exposed_key() {
    let app = TestApp::new().await;
    let customer = format!("/api/v1/customers/{}", Uuid::from_u128(1));
    for role in STAFF_ROLES {
        let client = app
            .staff(&format!("mcp-actor-{role}@example.com"), role)
            .await;
        for (require, method, path) in [
            (Require::TRANSFER, Method::POST, "/api/v1/transfers"),
            (Require::BOOKS_MUTATE, Method::POST, "/api/v1/accounts"),
            (Require::CUSTOMERS_PATCH, Method::PATCH, customer.as_str()),
        ] {
            let response = client.request(method, path).json(json!({})).send().await;
            let held = role_preset(role).unwrap().keys;
            let permitted = require.0.iter().any(|key| held.contains(key));
            assert_eq!(
                response.status() != 403,
                permitted,
                "{role} {path} {}",
                response.text()
            );
        }
    }
}
