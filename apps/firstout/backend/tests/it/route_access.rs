//! Who may call each API route, and how it answers when there is nothing to find.
//!
//! Every route is checked rather than a sample.
//!
//! `tests/route_access.txt` pins the permissions of each built-in role, then the access rule
//! of every operation: the permission keys of which a caller needs one, `staff` (any
//! signed-in colleague) or `other` (public, Clerk-only, customer portal and machine routes,
//! which have their own tests). A changed line is a changed access rule.

use std::collections::BTreeMap;

use actix_web::http::Method;
use chrono::Utc;
use firstout_backend::{app, domain::permissions::ROLE_PRESETS};
use serde_json::json;

use crate::support::{Client, TestApp};

const PINNED: &str = include_str!("../route_access.txt");
const UNKNOWN: &str = "00000000-0000-0000-0000-000000000001";

/// These need a logo, an account or showroom, a storefront connection, or a call to Clerk.
const NEEDS_MORE_THAN_AN_OWNER: [&str; 7] = [
    "/api/v1/settings/logo",
    "/api/v1/bank-imports/statement-balance",
    "/api/v1/till/basket",
    "/api/v1/till/held-sales",
    "/api/v1/till/reservations",
    "/api/v1/storefront/orders",
    "/api/v1/organisations/current/staff-capacity",
];

struct Route {
    method: &'static str,
    path: &'static str,
    access: &'static str,
}

/// The pinned operations. The first test proves they are the ones the app has.
fn routes() -> Vec<Route> {
    PINNED
        .lines()
        .filter(|line| !line.starts_with("role "))
        .map(|line| {
            let mut parts = line.splitn(3, ' ');
            let mut part = || parts.next().unwrap();
            Route {
                method: part(),
                path: part(),
                access: part(),
            }
        })
        .collect()
}

/// The path with an unknown record in place of every parameter.
fn with_unknown_records(path: &str) -> String {
    let mut parts = path.split('{');
    let mut filled = parts.next().unwrap().to_owned();
    for part in parts {
        filled.push_str(UNKNOWN);
        filled.push_str(part.split_once('}').unwrap().1);
    }
    filled
}

async fn call(
    client: &Client,
    method: &str,
    path: &str,
    query: &[(&str, &str)],
) -> crate::support::Response {
    let method: Method = method.parse().unwrap();
    let mut request = client.request(method, &with_unknown_records(path));
    if !query.is_empty() {
        request = request.query(query);
    }
    request.json(json!({})).send().await
}

/// Calls the wanted staff routes with an empty body and an unknown id in the path.
async fn statuses(
    client: &Client,
    query: &[(&str, &str)],
    wanted: impl Fn(&Route) -> bool,
) -> BTreeMap<String, u16> {
    let mut statuses = BTreeMap::new();
    for route in routes() {
        if route.access != "other" && wanted(&route) {
            let response = call(client, route.method, route.path, query).await;
            statuses.insert(
                format!("{} {}", route.method, route.path),
                response.status(),
            );
        }
    }
    statuses
}

fn except(
    statuses: BTreeMap<String, u16>,
    expected: impl Fn(u16) -> bool,
) -> BTreeMap<String, u16> {
    statuses
        .into_iter()
        .filter(|(_, status)| !expected(*status))
        .collect()
}

/// A buyer whose role has lost every permission.
fn without_keys(app: &TestApp) -> &'static str {
    let email = "no-keys@example.com";
    app.create_staff(email, "buyer");
    app.sql(
        "DELETE FROM role_permissions WHERE role_id IN
            (SELECT id FROM roles WHERE slug = 'buyer' AND team_id = $1::uuid)",
        &[&app.team_id().to_string()],
    );
    email
}

/// Every operation of the app with the rule it enforces. Python reads the rule from
/// FastAPI's dependencies; here the answers show it:
/// - a colleague without keys is refused with the keys the route asked for;
/// - a staff route refuses a caller without a session and lets an in-process colleague
///   pass the sign-in, which no other kind of route does.
async fn enforced_rules(app: &TestApp) -> Vec<String> {
    let anonymous = app.anonymous();
    let colleague = app.anonymous().acting_as(app.mcp_actor(without_keys(app)));
    let document = serde_json::to_value(app::openapi()).unwrap();
    let mut operations = Vec::new();
    for (path, item) in document["paths"].as_object().unwrap() {
        for method in item.as_object().unwrap().keys() {
            if ["get", "put", "post", "delete", "patch"].contains(&method.as_str()) {
                operations.push((path.clone(), method.to_uppercase()));
            }
        }
    }
    operations.sort();
    let mut rules = Vec::new();
    for (path, method) in operations {
        let refused = call(&anonymous, &method, &path, &[]).await.status() == 401;
        let answer = call(&colleague, &method, &path, &[]).await;
        let access = match answer.required_permissions {
            Some(keys) => keys.join(" "),
            None if refused && answer.status() != 401 => "staff".into(),
            None => "other".into(),
        };
        rules.push(format!("{method} {path} {access}"));
    }
    rules
}

#[actix_web::test]
async fn test_every_role_and_route_keeps_its_pinned_access_rule() {
    let app = TestApp::new().await;
    let mut rules: Vec<String> = ROLE_PRESETS
        .iter()
        .map(|preset| {
            let mut keys = preset.keys.to_vec();
            keys.sort_unstable();
            format!("role {}: {}", preset.slug, keys.join(" "))
        })
        .collect();
    rules.extend(enforced_rules(&app).await);
    let pinned: Vec<&str> = PINNED.lines().collect();
    let changed: Vec<&String> = rules
        .iter()
        .filter(|rule| !pinned.contains(&rule.as_str()))
        .collect();
    assert!(changed.is_empty(), "not pinned: {changed:#?}");
    let missing: Vec<&&str> = pinned
        .iter()
        .filter(|rule| !rules.iter().any(|known| known == *rule))
        .collect();
    assert!(
        missing.is_empty(),
        "{} pinned but missing: {missing:#?}",
        missing.len()
    );
    assert_eq!(rules, pinned);
}

#[actix_web::test]
async fn test_every_staff_route_refuses_a_caller_without_a_session() {
    let app = TestApp::new().await;
    let statuses = statuses(&app.anonymous(), &[], |_| true).await;
    assert!(statuses.len() > 250);
    assert_eq!(except(statuses, |status| status == 401), BTreeMap::new());
}

#[actix_web::test]
async fn test_every_guarded_route_refuses_staff_without_its_permission() {
    let app = TestApp::new().await;
    let staff = app.client_for(without_keys(&app));
    let me = staff.get("/api/v1/auth/me").await.expect(200);
    assert_eq!(me["permissions"], json!([]));
    let statuses = statuses(&staff, &[], |route| route.access != "staff").await;
    assert!(statuses.len() > 100);
    assert_eq!(except(statuses, |status| status == 403), BTreeMap::new());
}

#[actix_web::test]
async fn test_unknown_records_are_not_found_on_any_route() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    // An unported route is a 404 too, so first prove that every one of them exists.
    let nobody = app.anonymous();
    let unguarded = statuses(&nobody, &[], |route| route.path.contains('{')).await;
    assert_eq!(except(unguarded, |status| status == 401), BTreeMap::new());

    let statuses = statuses(&owner, &[], |route| route.path.contains('{')).await;
    let not_found = statuses.values().filter(|status| **status == 404).count();
    assert!(not_found >= 125, "{not_found}");
    // 422: the empty body is refused first.
    assert_eq!(
        except(statuses, |status| [404, 422].contains(&status)),
        BTreeMap::from([
            ("GET /api/v1/skus/{sku_id}/cost-audit".into(), 200),
            (
                "GET /api/v1/storefront/orders/{handoff_id}/refunds".into(),
                503
            ),
            (
                "POST /api/v1/storefront/orders/{handoff_id}/retry".into(),
                503
            ),
        ])
    );
}

#[actix_web::test]
async fn test_every_list_and_report_answers_for_an_empty_business() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let today = Utc::now().date_naive();
    let (today, month) = (today.to_string(), today.format("%Y-%m").to_string());
    let month_start = format!("{month}-01");
    let query = [
        ("q", "sofa"),
        ("direction", "in"),
        ("document_type", "invoice"),
        ("document_id", UNKNOWN),
        ("from", &month_start),
        ("to", &today),
        ("as_of", &today),
        ("month", &month),
    ];
    let statuses = statuses(&owner, &query, |route| {
        route.method == "GET"
            && !route.path.contains('{')
            && !NEEDS_MORE_THAN_AN_OWNER.contains(&route.path)
    })
    .await;
    assert!(statuses.len() > 100);
    assert_eq!(except(statuses, |status| status == 200), BTreeMap::new());
}
