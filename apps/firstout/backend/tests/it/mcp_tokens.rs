//! Personal MCP tokens: who may have one, what it opens, and when it stops working.

use actix_web::{App, HttpRequest, HttpResponse, HttpServer, http::StatusCode, web};
use chrono::{DateTime, TimeDelta, Utc};
use firstout_backend::{
    application::ports::IdentityProvider,
    config::Config,
    domain::error::{Error, Kind},
    infrastructure::clerk::ClerkApi,
};
use futures_util::future::join;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use uuid::Uuid;

use crate::support::{
    Response, TestApp,
    factories::{
        concurrency::RowLock,
        mcp::{self, MODERN, Mcp, TOKENS, TwoBusinesses, issue},
        values::text,
    },
};

async fn fixture() -> (TestApp, TwoBusinesses) {
    let app = TestApp::with_config(mcp::settings).await;
    let businesses = TwoBusinesses::new(&app);
    (app, businesses)
}

fn revoke_permissions(app: &TestApp, team_id: &str) {
    app.sql(
        "DELETE FROM role_permissions WHERE team_id = $1::uuid",
        &[team_id],
    );
}

#[actix_web::test]
async fn test_token_lifecycle_secret_isolation_mcp_audit_and_current_permissions() {
    let (app, businesses) = fixture().await;
    let original = businesses.staff(&app, 0, 0);
    let (other_staff, another_business) =
        (businesses.staff(&app, 1, 0), businesses.staff(&app, 0, 1));
    assert_eq!(app.anonymous().get(TOKENS).await.status(), 401);
    assert_eq!(issue(&original, "  ", 30).await.status(), 422);
    assert_eq!(issue(&original, "Desk", 8).await.status(), 422);
    let created = issue(&original, "  Work laptop  ", 30).await;
    let personal = created.expect(201);
    assert_eq!(created.header("Cache-Control"), Some("no-store"));
    let issued = &personal["token"];
    let secret = text(&personal["secret"]);
    assert_eq!(issued["name"], "Work laptop");
    assert_eq!(issued["status"], "active");
    assert_eq!(issued["suffix"], secret[secret.len() - 4..]);
    assert_eq!(issued.get("last_used_at"), Some(&Value::Null));
    let expires: DateTime<Utc> = text(&issued["expires_at"]).parse().unwrap();
    assert!(expires - Utc::now() > TimeDelta::days(29));
    let path = format!("{TOKENS}/{}", text(&issued["id"]));
    let rotate = format!("{path}/rotate");

    let digest = app.value(
        "SELECT to_jsonb(digest) AS value FROM mcp_tokens WHERE id = $1::uuid",
        &[text(&issued["id"])],
    );
    let digest = text(&digest);
    assert!(digest.len() == 64 && !digest.contains(secret));

    for wrong_scope in [&other_staff, &another_business] {
        let seen = wrong_scope.get(TOKENS).await.expect(200);
        assert_eq!(
            (&seen["tokens"], &seen["activity"]),
            (&json!([]), &json!([]))
        );
        assert_eq!(wrong_scope.delete(&path).await.status(), 404);
        let refused = wrong_scope.post(&rotate, json!({"version": 1})).await;
        assert_eq!(refused.status(), 404);
    }
    let as_session = app.anonymous().with_bearer(secret).get(TOKENS).await;
    assert!([401, 403].contains(&as_session.status()));
    let mcp = Mcp::new(app.anonymous(), secret);
    let ping = |caller: Mcp| async move { caller.send("ping", json!({})).await.status() };
    let session = Mcp::new(app.anonymous(), &businesses.session(0, 0));
    assert_eq!(ping(session).await, 401);
    let foreign_page = mcp.clone().with_header("Origin", "https://example.org");
    assert_eq!(ping(foreign_page).await, 403);
    let foreign_host = mcp.clone().with_header("Host", "example.org");
    assert_eq!(ping(foreign_host).await, 421);

    let hello = mcp
        .rpc(
            "initialize",
            json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": {"name": "fixture", "version": "1"},
            }),
        )
        .await;
    assert_eq!(hello["serverInfo"]["name"], "Firstout");
    let discovery = mcp.clone().modern().rpc("server/discover", json!({})).await;
    let versions = discovery["supportedVersions"].as_array().unwrap();
    assert!(versions.contains(&json!(MODERN)), "{discovery}");
    let tools = mcp.rpc("tools/list", json!({})).await;
    let mut names: Vec<&str> = tools["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| text(&tool["name"]))
        .collect();
    names.sort_unstable();
    assert_eq!(
        names,
        ["catalogue_search", "find_actions", "run_read", "run_write"]
    );

    let search = |costs: bool| json!({"query": "Catalogue Fixture", "include_unit_cost": costs});
    let found = mcp.call("catalogue_search", search(true)).await;
    assert_eq!(found["total"], 1);
    assert_eq!(found["items"][0]["name"], "Catalogue Fixture 0");
    revoke_permissions(&app, &businesses.teams[0].id);
    let denied = mcp.tool("catalogue_search", search(true)).await;
    assert_eq!(denied["isError"], true);
    mcp.call("catalogue_search", search(false)).await;

    let listed = original.get(TOKENS).await;
    assert!(!listed.text().contains(secret) && !listed.text().contains(digest));
    let listed = listed.expect(200);
    assert_ne!(listed["tokens"][0]["last_used_at"], Value::Null);
    assert_eq!(listed["endpoint"], mcp::ENDPOINT);
    let activity: Vec<_> = listed["activity"]
        .as_array()
        .unwrap()
        .iter()
        .map(|event| (text(&event["source"]), text(&event["result"])))
        .collect();
    assert_eq!(
        activity,
        [
            ("mcp", "success"),
            ("mcp", "denied"),
            ("mcp", "success"),
            ("firstout", "success"),
        ]
    );

    let replacement = original.post(&rotate, json!({"version": 1})).await;
    let rotated = replacement.expect(200);
    assert_eq!(replacement.header("Cache-Control"), Some("no-store"));
    assert_eq!(rotated["token"]["version"], 2);
    assert_eq!(rotated["token"]["expires_at"], issued["expires_at"]);
    assert_eq!(rotated["token"].get("last_used_at"), Some(&Value::Null));
    let replaced = Mcp::new(app.anonymous(), text(&rotated["secret"]));
    assert_eq!(mcp.send("tools/list", json!({})).await.status(), 401);
    assert_eq!(replaced.send("tools/list", json!({})).await.status(), 200);
    assert_eq!(original.delete(&path).await.status(), 204);
    assert_eq!(original.delete(&path).await.status(), 204);
    assert_eq!(replaced.send("tools/list", json!({})).await.status(), 401);
    let listed = original.get(TOKENS).await.expect(200);
    assert_eq!(listed["tokens"][0]["status"], "revoked");
    assert_eq!(listed["activity"][0]["action"], "revoked");
    assert_eq!(listed["activity"][1]["action"], "rotated");
}

/// Both answers, once both requests have waited for the held row.
async fn overlapping(
    mut held: RowLock,
    first: impl Future<Output = Response>,
    second: impl Future<Output = Response>,
) -> (Response, Response) {
    let release = async {
        held.wait_for_waiting(2).await;
        held.release();
    };
    join(join(first, second), release).await.0
}

#[actix_web::test]
async fn test_duplicate_and_stale_rotations_have_one_winner() {
    let (app, businesses) = fixture().await;
    let staff = businesses.staff(&app, 0, 0);
    // Both requests arrive before either may go on, so one of them must look again.
    let member = "SELECT id FROM memberships WHERE user_id = $1::uuid";
    let held = RowLock::hold(&app, member, &businesses.people[0].id);
    let creates = overlapping(
        held,
        issue(&staff, "Work laptop", 30),
        issue(&staff, "WORK LAPTOP", 30),
    )
    .await;
    let (winner, loser) = match creates.0.status() {
        201 => creates,
        _ => (creates.1, creates.0),
    };
    let issued = winner.expect(201)["token"].clone();
    assert_eq!(loser.status(), 409);

    let path = format!("{TOKENS}/{}/rotate", text(&issued["id"]));
    let body = json!({"version": issued["version"]});
    let token = "SELECT id FROM mcp_tokens WHERE id = $1::uuid";
    let held = RowLock::hold(&app, token, text(&issued["id"]));
    let rotations = overlapping(
        held,
        staff.post(&path, body.clone()),
        staff.post(&path, body),
    )
    .await;
    let (winner, loser) = match rotations.0.status() {
        200 => rotations,
        _ => (rotations.1, rotations.0),
    };
    let current = winner.expect(200);
    assert_eq!(loser.status(), 409);
    let mcp = Mcp::new(app.anonymous(), text(&current["secret"]));
    assert_eq!(mcp.send("tools/list", json!({})).await.status(), 200);
}

#[actix_web::test]
async fn test_disabled_or_expired_credential_is_rejected() {
    let (app, businesses) = fixture().await;
    let staff = businesses.staff(&app, 0, 0);
    let expired = issue(&staff, "Expires soon", 7).await.expect(201);
    let current = issue(&staff, "Keep", 90).await.expect(201);
    app.sql(
        "UPDATE mcp_tokens SET expires_at = now() - interval '5 seconds' WHERE id = $1::uuid",
        &[text(&expired["token"]["id"])],
    );
    let lists_tools = |secret: &Value| {
        let mcp = Mcp::new(app.anonymous(), text(secret));
        async move { mcp.send("tools/list", json!({})).await.status() }
    };
    assert_eq!(lists_tools(&expired["secret"]).await, 401);
    let listed = staff.get(TOKENS).await.expect(200);
    let mut statuses: Vec<&str> = listed["tokens"]
        .as_array()
        .unwrap()
        .iter()
        .map(|token| text(&token["status"]))
        .collect();
    statuses.sort_unstable();
    assert_eq!(statuses, ["active", "expired"]);

    let disabled = app.sql(
        "UPDATE memberships SET is_disabled = true WHERE user_id = $1::uuid AND team_id = $2::uuid",
        &[&businesses.people[0].id, &businesses.teams[0].id],
    );
    assert_eq!(disabled, 1);
    assert_eq!(lists_tools(&current["secret"]).await, 401);
    assert_eq!(staff.get(TOKENS).await.status(), 401);
}

/// Clerk's answers come from the fake here: yes, no, or no answer. Which answers of Clerk's
/// API mean "no" is the next test.
#[actix_web::test]
async fn test_clerk_removal_blocks_legacy_home_token_without_changing_local_grant() {
    let (app, businesses) = fixture().await;
    let staff = businesses.staff(&app, 0, 0);
    let issued = issue(&staff, "Work laptop", 30).await.expect(201);
    let mcp = Mcp::new(app.anonymous(), text(&issued["secret"]));
    let lists_tools = || async { mcp.send("tools/list", json!({})).await.status() };
    let clerk = &app.fakes().clerk;
    assert_eq!(lists_tools().await, 200);
    assert_eq!(
        clerk.calls_to("staff_access_active").first().unwrap(),
        "staff_access_active user_0 org_mcp-0"
    );

    let other_staff = businesses.staff(&app, 0, 1);
    let (other, _) = mcp::connect(&app, &other_staff).await;
    let member_key = (
        businesses.people[0].clerk_user_id.to_owned(),
        businesses.teams[0].clerk_org_id(),
    );
    clerk.records().removed_membership = Some(member_key);
    assert_eq!(lists_tools().await, 401);
    assert_eq!(other.send("tools/list", json!({})).await.status(), 200);
    assert_eq!(
        clerk.calls_to("staff_access_active").last().unwrap(),
        "staff_access_active user_0 org_mcp-1"
    );
    let member = app.rows(
        "SELECT is_legacy_home, is_disabled FROM memberships
         WHERE user_id = $1::uuid AND team_id = $2::uuid",
        &[&businesses.people[0].id, &businesses.teams[0].id],
    );
    assert_eq!(
        member,
        [json!({"is_legacy_home": true, "is_disabled": false})]
    );

    clerk.records().removed_membership = None;
    assert_eq!(lists_tools().await, 200);
    clerk.fail_next(
        "staff_access_active",
        Error::external("Clerk request failed; retry safely"),
    );
    assert_eq!(lists_tools().await, 503);
}

/// What the Python test's `ClerkBoundary` answers.
#[derive(Default)]
struct Boundary {
    unavailable: bool,
    throttled: bool,
    restriction: Option<&'static str>,
    member: bool,
}

impl Boundary {
    fn respond(&self, target: &str) -> (u16, Value) {
        if self.throttled {
            return (429, json!({"message": "fixture-private-provider-response"}));
        }
        if self.unavailable {
            return (503, Value::Null);
        }
        if target == "/v1/users/user_0" {
            let mut profile = json!({"id": "user_0", "banned": false, "locked": false});
            if let Some(restriction) = self.restriction {
                profile[restriction] = json!(true);
            }
            return (200, profile);
        }
        let (path, query) = target.split_once('?').unwrap();
        assert_eq!(path, "/v1/organizations/org_0/memberships");
        assert!(query.split('&').any(|pair| pair == "user_id=user_0"));
        let members = match self.member {
            true => json!([{"public_user_data": {"user_id": "user_0"}}]),
            false => json!([]),
        };
        (200, json!({"data": members}))
    }
}

/// The part of the Python test above that Clerk's adapter decides.
#[actix_web::test]
async fn clerk_removals_and_restrictions_end_staff_access() {
    let boundary = Arc::new(Mutex::new(Boundary {
        member: true,
        ..Boundary::default()
    }));
    let data = web::Data::from(boundary.clone());
    let server = HttpServer::new(move || {
        App::new().app_data(data.clone()).default_service(web::to(
            |request: HttpRequest, boundary: web::Data<Mutex<Boundary>>| async move {
                let authorised = request
                    .headers()
                    .get("authorization")
                    .is_some_and(|value| value == "Bearer fixture-mcp-clerk-key");
                if !authorised {
                    return HttpResponse::Unauthorized().finish();
                }
                let (status, body) = boundary.lock().unwrap().respond(&request.uri().to_string());
                HttpResponse::build(StatusCode::from_u16(status).unwrap()).json(body)
            },
        ))
    })
    .workers(1)
    .disable_signals()
    .bind(("127.0.0.1", 0))
    .unwrap();
    let base = format!("http://{}/v1", server.addrs()[0]);
    let running = server.run();
    let handle = running.handle();
    actix_web::rt::spawn(running);

    let mut config = Config::default();
    mcp::settings(&mut config);
    let clerk = Arc::new(ClerkApi::with_base(&config, &base));
    let checked = web::block({
        let clerk = clerk.clone();
        let boundary = boundary.clone();
        move || {
            let active = || clerk.staff_access_active("user_0", "org_0");
            assert!(active().unwrap());
            boundary.lock().unwrap().member = false;
            assert!(!active().unwrap());
            boundary.lock().unwrap().member = true;
            for restriction in ["banned", "locked", "deprovisioned"] {
                boundary.lock().unwrap().restriction = Some(restriction);
                assert!(!active().unwrap(), "{restriction}");
            }
            boundary.lock().unwrap().restriction = None;
            assert!(active().unwrap());
            boundary.lock().unwrap().unavailable = true;
            assert_eq!(active().unwrap_err().kind(), Some(Kind::ExternalService));
        }
    })
    .await;
    checked.unwrap();

    boundary.lock().unwrap().unavailable = false;
    let active = || clerk.mcp_staff_access_active("user_0", "org_0");
    assert!(active().await.unwrap());
    boundary.lock().unwrap().member = false;
    assert!(!active().await.unwrap());
    boundary.lock().unwrap().throttled = true;
    let result = actix_web::rt::time::timeout(std::time::Duration::from_secs(1), active())
        .await
        .unwrap();
    let error = result.unwrap_err();
    assert_eq!(error.kind(), Some(Kind::ExternalService));
    assert!(
        !error
            .to_string()
            .contains("fixture-private-provider-response")
    );
    handle.stop(false).await;
}

#[actix_web::test]
async fn stalled_clerk_body_is_cancelled_and_leaves_the_blocking_worker_free() {
    use actix_web::rt::time::timeout;
    use std::time::Duration;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
        sync::oneshot,
    };

    let clerk = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let base = format!("http://{}/v1", clerk.local_addr().unwrap());
    const ADMITTED: usize = 8;
    let (stalled, waiting) = oneshot::channel();
    let (closed, drained) = oneshot::channel();
    let clerk_worker = actix_web::rt::spawn(async move {
        let mut sockets = Vec::new();
        for _ in 0..ADMITTED {
            let (mut socket, _) = clerk.accept().await.unwrap();
            let mut headers = Vec::new();
            while !headers.ends_with(b"\r\n\r\n") {
                assert!(headers.len() < 2048);
                headers.push(socket.read_u8().await.unwrap());
            }
            let headers = String::from_utf8(headers).unwrap();
            assert!(headers.starts_with("GET /v1/users/user_"));
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 100\r\n\r\n{").await.unwrap();
            sockets.push(socket);
        }
        stalled.send(()).unwrap();
        for mut socket in sockets {
            let mut probe = [0];
            let result = socket.read(&mut probe).await;
            assert!(
                matches!(result, Ok(0))
                    || result
                        .is_err_and(|error| error.kind() == std::io::ErrorKind::ConnectionReset)
            );
        }
        closed.send(()).unwrap();
        // No membership call or throttling retry arrived after the profile reads stalled.
        assert!(
            timeout(Duration::from_millis(100), clerk.accept())
                .await
                .is_err()
        );
    });

    let (app, businesses) = fixture().await;
    let staff = businesses.staff(&app, 0, 0);
    let issued = issue(&staff, "Timeout fixture", 30).await.expect(201);
    let secret = text(&issued["secret"]);
    let config = app.state().config().clone();
    let mut ports = app.state().ports().clone();
    ports.identity = Arc::new(ClerkApi::with_base(&config, &base));
    let state = firstout_backend::state::AppState::new(config, ports, app.state().db().clone());
    let server = HttpServer::new(move || firstout_backend::app::create(state.clone()))
        .workers(1)
        .worker_max_blocking_threads(1)
        .disable_signals()
        .bind(("127.0.0.1", 0))
        .unwrap();
    let address = format!("http://{}", server.addrs()[0]);
    let server = server.run();
    let handle = server.handle();
    let worker = actix_web::rt::spawn(server);
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(8))
        .build()
        .unwrap();
    let request = client
        .post(format!("{address}/mcp"))
        .header("Host", "localhost:8003")
        .header("Accept", "application/json")
        .bearer_auth(secret)
        .json(&json!({"jsonrpc":"2.0","id":9,"method":"ping"}));
    let checks = async {
        timeout(Duration::from_secs(3), waiting)
            .await
            .unwrap()
            .unwrap();
        let exceeded = timeout(Duration::from_secs(2), request.try_clone().unwrap().send())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(exceeded.status(), 503);
        assert_eq!(exceeded.headers()["cache-control"], "no-store");
        let readiness = timeout(
            Duration::from_secs(2),
            client.get(format!("{address}/api/v1/ready")).send(),
        )
        .await;
        // The readiness probe has its own five-second fallback. A quick JSON response
        // while Clerk is stalled shows it can still run on the sole blocking worker.
        assert!(readiness.unwrap().is_ok());
    };
    let pending =
        futures_util::future::join_all((0..ADMITTED).map(|_| request.try_clone().unwrap().send()));
    let (replies, ()) = join(pending, checks).await;
    for reply in replies {
        let reply = reply.unwrap();
        assert_eq!(reply.status(), 503);
        assert_eq!(reply.headers()["cache-control"], "no-store");
        assert_eq!(
            reply.json::<Value>().await.unwrap(),
            json!({
                "error":"temporarily_unavailable","error_description":"MCP authentication is unavailable"
            })
        );
    }
    timeout(Duration::from_secs(2), drained)
        .await
        .unwrap()
        .unwrap();
    handle.stop(false).await;
    worker.await.unwrap().unwrap();
    clerk_worker.await.unwrap();
}

#[actix_web::test]
async fn test_token_issuance_requires_clerk_server_key() {
    let (app, businesses) = fixture().await;
    let keyless = app
        .reconfigured(|config| config.clerk_secret_key.clear())
        .await
        .with_bearer(&businesses.session(0, 0));
    let refused = issue(&keyless, "Work laptop", 30).await.expect(503);
    assert_eq!(refused.get("secret"), None);
}

#[actix_web::test]
async fn test_discovery_paging_and_runners_follow_current_membership() {
    let (app, businesses) = fixture().await;
    let staff = businesses.staff(&app, 0, 0);
    let team = &businesses.teams[0];
    let issued = issue(&staff, "Work laptop", 30).await.expect(201);
    let mcp = Mcp::new(app.anonymous(), text(&issued["secret"]));

    let domains = mcp.call("find_actions", json!({})).await["domains"].clone();
    // No Till: this role holds no permission for it. The order is alphabetical.
    assert_eq!(
        domains,
        json!([
            "Admin",
            "Books",
            "Catalogue",
            "Home",
            "Sales",
            "Stock",
            "Warehouse"
        ])
    );
    let names = |page: &Value| -> Vec<String> {
        let actions = page["actions"].as_array().unwrap().iter();
        actions
            .map(|action| text(&action["name"]).to_owned())
            .collect()
    };
    let first = mcp.call("find_actions", json!({"tab": "Warehouse"})).await;
    assert_eq!((names(&first).len(), &first["next_offset"]), (3, &json!(3)));
    let second = mcp
        .call("find_actions", json!({"tab": "Warehouse", "offset": 3}))
        .await;
    let second = names(&second);
    assert!(names(&first).iter().all(|name| !second.contains(name)));

    let name = "quotes_create_draft";
    let discovered = |mcp: Mcp| async move {
        let query = json!({"query": "draft quote", "tab": "Sales"});
        let page = mcp.call("find_actions", query).await;
        let actions = page["actions"].as_array().unwrap();
        actions.iter().any(|action| action["name"] == name)
    };
    assert!(!discovered(mcp.clone()).await);
    let request =
        json!({"action": name, "request_id": Uuid::new_v4().to_string(), "arguments": {}});
    mcp.write_refused(&request, "").await;
    mcp::grant(&app, &team.id, &team.reader_role, "sales.quotes");
    assert!(discovered(mcp.clone()).await);
    mcp.read_refused(name, json!({}), "runner").await;
    mcp.write_refused(&request, "Invalid arguments").await;

    let paused = mcp.on(app
        .reconfigured(|config| config.mcp_writes_enabled = false)
        .await);
    assert!(!discovered(paused.clone()).await);
    paused.write_refused(&request, "paused").await;
    paused
        .read("catalogue_search", json!({"query": "Fixture"}))
        .await;
    revoke_permissions(&app, &team.id);
    mcp.write_refused(&request, "unavailable").await;
    let history = staff.get(TOKENS).await.expect(200)["activity"].clone();
    assert_eq!(history[0]["action_name"], name);
    assert_eq!(history[0]["result"], "denied");
}

#[actix_web::test]
async fn streamable_http_preserves_the_configured_authority_through_loopback() {
    let (app, businesses) = fixture().await;
    let staff = businesses.staff(&app, 0, 0);
    let issued = issue(&staff, "Authority fixture", 30).await.expect(201);
    let secret = text(&issued["secret"]);
    for (scheme, authority, rejected_host) in [
        ("https", "api.firstout.test:443", "api.firstout.test"),
        ("https", "api.firstout.test:9443", "api.firstout.test"),
        ("https", "api.firstout.test", "api.firstout.test:443"),
        ("http", "localhost:80", "localhost"),
        ("http", "[::1]:80", "[::1]"),
    ] {
        let mut config = app.state().config().clone();
        let origin = format!("{scheme}://{authority}");
        config.mcp_public_url = format!("{origin}/mcp");
        let state = firstout_backend::state::AppState::new(
            config,
            app.state().ports().clone(),
            app.state().db().clone(),
        );
        let server = HttpServer::new(move || firstout_backend::app::create(state.clone()))
            .workers(1)
            .disable_signals()
            .bind(("127.0.0.1", 0))
            .unwrap();
        let endpoint = format!("http://{}/mcp", server.addrs()[0]);
        let running = server.run();
        let handle = running.handle();
        let worker = actix_web::rt::spawn(running);
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(std::time::Duration::from_secs(5))
            .build()
            .unwrap();
        for (host, candidate, status) in [
            (authority, origin.clone(), 200),
            (rejected_host, origin.clone(), 421),
            (authority, format!("{scheme}://{rejected_host}"), 403),
        ] {
            let reply = client
                .post(&endpoint)
                .header("Host", host)
                .header("X-Forwarded-Host", authority)
                .header("X-Forwarded-Proto", scheme)
                .header("Origin", candidate)
                .header("Accept", "application/json")
                .bearer_auth(secret)
                .json(&json!({"jsonrpc":"2.0","id":9,"method":"ping"}))
                .send()
                .await
                .unwrap();
            assert_eq!(reply.status(), status, "{origin}, Host {host}");
            if status == 200 {
                assert_eq!(
                    reply.json::<Value>().await.unwrap(),
                    json!({"jsonrpc":"2.0","id":9,"result":{}})
                );
            }
        }
        handle.stop(false).await;
        worker.await.unwrap().unwrap();
    }
}

#[actix_web::test]
async fn streamable_http_reaches_both_protocols_through_a_loopback_socket() {
    use std::{net::TcpListener, time::Duration};

    let (app, businesses) = fixture().await;
    let staff = businesses.staff(&app, 0, 0);
    let issued = issue(&staff, "Loopback fixture", 30).await.expect(201);
    let secret = text(&issued["secret"]);
    let state = app.state().clone();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}/mcp", listener.local_addr().unwrap());
    let server = HttpServer::new(move || firstout_backend::app::create(state.clone()))
        .workers(1)
        .shutdown_timeout(2)
        .listen(listener)
        .unwrap()
        .run();
    let handle = server.handle();
    let worker = actix_web::rt::spawn(server);
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .build()
        .unwrap();
    let request = |method| {
        client
            .request(method, &endpoint)
            .header("Host", "localhost:8003")
            .bearer_auth(secret)
    };
    let post = || request(reqwest::Method::POST).header("Accept", "application/json");
    let rpc = |method: &str, params: Value| json!({"jsonrpc":"2.0","id":9,"method":method,"params":params});

    let hello = post().json(&rpc("initialize", json!({
        "protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"fixture","version":"1"},
    }))).send().await.unwrap();
    assert_eq!(hello.status(), 200);
    assert!(hello.headers().get("mcp-session-id").is_none());
    assert_eq!(hello.headers()["content-type"], "application/json");
    let hello: Value = hello.json().await.unwrap();
    assert_eq!(hello["result"]["protocolVersion"], "2025-11-25");
    assert_eq!(
        hello["result"]["serverInfo"],
        json!({"name":"Firstout","version":""})
    );
    let modern_discover = || {
        post()
            .header("Mcp-Protocol-Version", MODERN)
            .header("Mcp-Method", "server/discover")
    };
    let incomplete = modern_discover()
        .json(&rpc(
            "server/discover",
            json!({"_meta":{"io.modelcontextprotocol/protocolVersion":MODERN}}),
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(incomplete.status(), 400);
    let discovered = modern_discover()
        .json(&rpc("server/discover", json!({"_meta":mcp::modern_meta()})))
        .send()
        .await
        .unwrap();
    assert_eq!(discovered.status(), 200);
    let discovered: Value = discovered.json().await.unwrap();
    assert_eq!(discovered["result"]["supportedVersions"], json!([MODERN]));
    assert_eq!(discovered["id"], 9);
    assert_eq!(discovered["result"]["resultType"], "complete");
    assert_eq!(discovered["result"]["cacheScope"], "private");
    assert_eq!(discovered["result"]["ttlMs"], 0);
    assert_eq!(
        discovered["result"]["_meta"]["io.modelcontextprotocol/serverInfo"],
        json!({"name":"Firstout","version":""})
    );
    assert_eq!(
        discovered["result"]["capabilities"],
        json!({
            "prompts":{"listChanged":true},
            "resources":{"listChanged":true,"subscribe":true},
            "tools":{"listChanged":true},
        })
    );

    let tools: Value = post()
        .json(&rpc("tools/list", json!({})))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(tools["result"]["tools"].as_array().unwrap().len(), 4);
    let unknown: Value = post()
        .json(&rpc("nope/nope", json!({})))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(unknown["error"]["code"], -32601);

    let call = rpc(
        "tools/call",
        json!({"name":"run_read","arguments":{"action":"home_summary","arguments":{}}}),
    );
    let summary: Value = post()
        .json(&call)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(summary["result"]["isError"], false);
    assert!(
        summary["result"]["structuredContent"]
            .get("on_hand_qty")
            .is_some()
    );
    let refused = rpc(
        "tools/call",
        json!({"name":"run_read","arguments":{"action":"list_sales_staff_options","arguments":{}}}),
    );
    let denied: Value = post()
        .json(&refused)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(denied["result"]["isError"], true);
    assert!(text(&denied["result"]["content"][0]["text"]).contains("unavailable"));

    let modern = |method: &'static str, mut params: Value| {
        let mut builder = post()
            .header("Mcp-Protocol-Version", MODERN)
            .header("Mcp-Method", method);
        if let Some(name) = params["name"].as_str().or(params["uri"].as_str()) {
            builder = builder.header("Mcp-Name", name);
        }
        params["_meta"] = mcp::modern_meta();
        builder.json(&rpc(method, params))
    };
    for (method, params) in [
        ("tools/list", json!({})),
        ("resources/list", json!({})),
        ("resources/read", json!({"uri": mcp::ACTIONS_URI})),
        ("tools/call", call["params"].clone()),
        ("tools/call", refused["params"].clone()),
    ] {
        let reply = modern(method, params.clone()).send().await.unwrap();
        assert_eq!(reply.status(), 200, "{method}");
        assert_eq!(reply.headers()["content-type"], "application/json");
        assert!(reply.headers().get("mcp-session-id").is_none());
        let envelope: Value = reply.json().await.unwrap();
        assert_eq!(envelope["jsonrpc"], "2.0");
        assert_eq!(envelope["id"], 9);
        let result = &envelope["result"];
        assert_eq!(result["resultType"], "complete", "{envelope}");
        assert_eq!(
            result["_meta"]["io.modelcontextprotocol/serverInfo"],
            json!({"name":"Firstout","version":""})
        );
        match method {
            "tools/list" => {
                assert_eq!(result["tools"], tools["result"]["tools"]);
                let write = result["tools"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|tool| tool["name"] == "run_write")
                    .unwrap();
                assert_eq!(write["annotations"]["idempotentHint"], true);
                assert_eq!(
                    write["inputSchema"]["properties"]["request_id"]["format"],
                    "uuid"
                );
                assert_eq!(
                    result["_meta"]["io.modelcontextprotocol/serverInfo"],
                    json!({"name":"Firstout","version":""})
                );
                assert_eq!(result["cacheScope"], "private");
                assert_eq!(result["ttlMs"], 0);
            }
            "resources/list" => {
                assert_eq!(
                    result["resources"],
                    json!([{
                        "description": "Every action your current permissions allow, grouped by sidebar tab.",
                        "mimeType": "text/plain", "name": "actions", "title": "Firstout actions",
                        "uri": mcp::ACTIONS_URI,
                    }])
                );
                assert_eq!(result["cacheScope"], "private");
                assert_eq!(result["ttlMs"], 0);
                assert_eq!(
                    result["_meta"]["io.modelcontextprotocol/serverInfo"],
                    json!({"name":"Firstout","version":""})
                );
            }
            "resources/read" => {
                assert_eq!(result["contents"][0]["mimeType"], "text/plain");
                assert_eq!(result["contents"][0]["uri"], mcp::ACTIONS_URI);
                assert!(text(&result["contents"][0]["text"]).contains("home_summary"));
                assert_eq!(result["cacheScope"], "private");
                assert_eq!(result["ttlMs"], 0);
            }
            _ if params == call["params"] => {
                assert_eq!(result["isError"], false);
                assert_eq!(
                    result["structuredContent"],
                    summary["result"]["structuredContent"]
                );
                assert_eq!(
                    serde_json::from_str::<Value>(text(&result["content"][0]["text"])).unwrap(),
                    result["structuredContent"]
                );
            }
            _ => {
                assert_eq!(result["isError"], true);
                assert!(result.get("structuredContent").is_none());
                assert_eq!(result["content"], denied["result"]["content"]);
            }
        }
    }

    let unknown_modern = modern("nope/nope", json!({})).send().await.unwrap();
    assert_eq!(unknown_modern.status(), 404);
    assert_eq!(
        unknown_modern.json::<Value>().await.unwrap()["error"],
        json!({
            "code": -32601, "message": "Method not found", "data": "nope/nope"
        })
    );
    for version in [None, Some(MODERN)] {
        let mut malformed = post()
            .header("Content-Type", "application/json")
            .body("{broken");
        if let Some(version) = version {
            malformed = malformed
                .header("Mcp-Protocol-Version", version)
                .header("Mcp-Method", "ping");
        }
        let malformed = malformed.send().await.unwrap();
        assert_eq!(malformed.status(), 400);
        assert_eq!(malformed.headers()["content-type"], "application/json");
        let error = malformed.json::<Value>().await.unwrap();
        assert_eq!(error["id"], Value::Null);
        assert_eq!(error["error"]["code"], -32700);
        let message = text(&error["error"]["message"]);
        if version.is_some() {
            assert_eq!(message, "Parse error");
        } else {
            assert!(message.starts_with("Parse error: "), "{error}");
        }
    }

    // A raw request makes it possible to distinguish a missing Accept field from
    // a client's implicit wildcard. Both protocol variants share the media negotiation.
    let address = endpoint
        .strip_prefix("http://")
        .unwrap()
        .strip_suffix("/mcp")
        .unwrap()
        .to_owned();
    for version in [None, Some(MODERN)] {
        for (accept, status) in [
            (None, 406),
            (Some("*/*"), 200),
            (Some("application/json"), 200),
            (Some("application/json, text/event-stream"), 200),
            (Some("text/plain"), 406),
        ] {
            use std::io::{Read, Write};
            let address = address.clone();
            let rpc = if version.is_some() {
                rpc("server/discover", json!({"_meta": mcp::modern_meta()}))
            } else {
                rpc("ping", json!({}))
            }
            .to_string();
            let mut headers = format!(
                "POST /mcp HTTP/1.1\r\nHost: localhost:8003\r\nAuthorization: Bearer {secret}\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n",
                rpc.len()
            );
            if let Some(value) = accept {
                headers.push_str(&format!("Accept: {value}\r\n"));
            }
            if let Some(value) = version {
                headers.push_str(&format!(
                    "Mcp-Protocol-Version: {value}\r\nMcp-Method: server/discover\r\n"
                ));
            }
            let answer = web::block(move || {
                let mut socket = std::net::TcpStream::connect(address).unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                socket
                    .write_all(format!("{headers}\r\n{rpc}").as_bytes())
                    .unwrap();
                let mut answer = String::new();
                socket.read_to_string(&mut answer).unwrap();
                answer
            })
            .await
            .unwrap();
            assert!(
                answer.starts_with(&format!("HTTP/1.1 {status} ")),
                "{version:?} {accept:?}: {answer}"
            );
            let has_json = answer
                .lines()
                .any(|line| line.eq_ignore_ascii_case("content-type: application/json"));
            assert_eq!(has_json, status == 200 || version.is_none());
            if status == 406 && version.is_none() {
                assert!(answer.contains("Not Acceptable: Client must accept application/json"));
            }
        }
    }

    let malformed = rpc(
        "tools/call",
        json!({
            "name":"run_write", "arguments":{"action":"create_supplier","arguments":{},"request_id":"x"},
        }),
    );
    let malformed: Value = post()
        .json(&malformed)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let message = text(&malformed["result"]["content"][0]["text"]);
    assert_eq!(malformed["result"]["isError"], true);
    assert!(message.starts_with(
        "Error executing tool run_write: 1 validation error for run_writeArguments\nrequest_id\n"
    ));
    assert!(message.contains("[type=uuid_parsing, input_value='x', input_type=str]"));

    let invalid = client
        .post(&endpoint)
        .header("Host", "localhost:8003")
        .bearer_auth("invalid-fixture")
        .json(&call)
        .send()
        .await
        .unwrap();
    assert_eq!(invalid.status(), 401);
    assert_eq!(
        invalid.headers()["www-authenticate"],
        r#"Bearer error="invalid_token", error_description="Authentication required""#
    );
    let foreign_host = client
        .post(&endpoint)
        .header("Host", "example.org")
        .bearer_auth(secret)
        .json(&call)
        .send()
        .await
        .unwrap();
    assert_eq!(foreign_host.status(), 421);
    let foreign_origin = post()
        .header("Origin", "https://example.org")
        .json(&call)
        .send()
        .await
        .unwrap();
    assert_eq!(foreign_origin.status(), 403);
    let too_large = post()
        .header("Content-Type", "application/json")
        .body("x".repeat(65_537))
        .send()
        .await
        .unwrap();
    assert_eq!(too_large.status(), 413);
    let ping = rpc("ping", json!({})).to_string();
    let exact = format!("{ping}{:width$}", "", width = 65_536 - ping.len());
    let capped = post()
        .header("Content-Type", "application/json")
        .body(exact.clone())
        .send()
        .await
        .unwrap();
    assert_eq!(capped.status(), 200);
    // The limit also applies when Content-Length is absent and bytes arrive as chunks.
    let mut chunked = format!(
        "POST /mcp HTTP/1.1\r\nHost: localhost:8003\r\nAuthorization: Bearer {secret}\r\nContent-Type: application/json\r\nAccept: application/json\r\nConnection: close\r\nTransfer-Encoding: chunked\r\n\r\n"
    );
    chunked.push_str(&format!(
        "{:x}\r\n{exact}\r\n1\r\n \r\n0\r\n\r\n",
        exact.len()
    ));
    let streamed = web::block(move || {
        use std::io::{Read, Write};
        let mut socket = std::net::TcpStream::connect(address).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        socket.write_all(chunked.as_bytes()).unwrap();
        let mut answer = String::new();
        socket.read_to_string(&mut answer).unwrap();
        answer
    })
    .await
    .unwrap();
    assert!(streamed.starts_with("HTTP/1.1 413 "), "{streamed}");
    assert!(streamed.contains("Request body too large"), "{streamed}");
    let deleted = request(reqwest::Method::DELETE).send().await.unwrap();
    assert_eq!(deleted.status(), 405);
    let deleted: Value = deleted.json().await.unwrap();
    assert_eq!(
        deleted["error"]["message"],
        "Method Not Allowed: Session termination not supported"
    );
    let notified = post()
        .json(&json!({"jsonrpc":"2.0","method":"notifications/initialized"}))
        .send()
        .await
        .unwrap();
    assert_eq!(notified.status(), 202);
    assert_eq!(notified.headers()["content-type"], "application/json");
    assert!(notified.bytes().await.unwrap().is_empty());
    let mut stream = request(reqwest::Method::GET)
        .header("Accept", "text/event-stream")
        .timeout(Duration::from_secs(19))
        .send()
        .await
        .unwrap();
    assert_eq!(stream.status(), 200);
    assert_eq!(stream.headers()["content-type"], "text/event-stream");
    assert_eq!(stream.headers()["cache-control"], "no-cache, no-transform");
    let keep_alive = stream.chunk().await.unwrap().unwrap();
    let ping = std::str::from_utf8(&keep_alive)
        .unwrap()
        .strip_prefix(": ping - ")
        .and_then(|frame| frame.strip_suffix("\r\n\r\n"))
        .unwrap();
    assert!(ping.ends_with("+00:00"));
    DateTime::parse_from_str(ping, "%Y-%m-%d %H:%M:%S%.f%:z").unwrap();
    assert_eq!(stream.headers()["x-accel-buffering"], "no");
    drop(stream);
    let modern_get = request(reqwest::Method::GET)
        .header("Accept", "text/event-stream")
        .header("Mcp-Protocol-Version", MODERN)
        .send()
        .await
        .unwrap();
    assert_eq!(modern_get.status(), 405);
    assert_eq!(modern_get.headers()["allow"], "POST");
    actix_web::rt::time::timeout(Duration::from_secs(3), handle.stop(true))
        .await
        .unwrap();
    worker.await.unwrap().unwrap();
}
