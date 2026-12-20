//! A personal MCP token, `POST /mcp` with it, and ways to stop the database at a chosen
//! write. Python's `mcp_fixture`, `_issue`, `_rpc` and the `call` of its connection tests.

use std::collections::{BTreeMap, BTreeSet};

use firstout_backend::{config::Config, domain::permissions::PERMISSION_CATALOG};
use serde_json::{Value, json};

use super::{concurrency::RowLock, rows::insert, values::text};
use crate::support::{Client, Response, TestApp, clerk::Token};

pub const TOKENS: &str = "/api/v1/mcp-tokens";
pub const ENDPOINT: &str = "http://localhost:8003/mcp";
pub const ACTIONS_URI: &str = "firstout://actions";
/// The protocol without a handshake. The older one is 2025-11-25.
pub const MODERN: &str = "2026-07-28";

/// For `TestApp::with_config`.
pub fn settings(config: &mut Config) {
    config.mcp_public_url = ENDPOINT.into();
    config.clerk_secret_key = "fixture-mcp-clerk-key".into();
}

/// Python's `_issue`.
pub async fn issue(staff: &Client, name: &str, days: i64) -> Response {
    let body = json!({"name": name, "expires_in_days": days});
    staff.post(TOKENS, body).await
}

/// A caller of `/mcp` with one token.
#[derive(Clone)]
pub struct Mcp {
    client: Client,
    secret: String,
    modern: bool,
}

impl Mcp {
    /// `client` is a caller without a session: `app.anonymous()` or a reconfigured app.
    pub fn new(client: Client, secret: &str) -> Self {
        let client = client
            .with_bearer(secret)
            .with_header("Host", "localhost:8003")
            .with_header("Accept", "application/json, text/event-stream");
        Self {
            client,
            secret: secret.to_owned(),
            modern: false,
        }
    }

    /// The same token against the app under other settings: `app.reconfigured(..)`.
    pub fn on(&self, client: Client) -> Self {
        Self {
            modern: self.modern,
            ..Self::new(client, &self.secret)
        }
    }

    /// Every call in the 2026-07-28 protocol, as Python's live connection tests send it.
    pub fn modern(mut self) -> Self {
        self.modern = true;
        self
    }

    pub fn with_header(mut self, name: &str, value: &str) -> Self {
        self.client = self.client.with_header(name, value);
        self
    }

    /// Python's `_rpc`: the HTTP answer of one JSON-RPC request.
    pub async fn send(&self, method: &str, mut params: Value) -> Response {
        let mut client = self.client.clone();
        if self.modern {
            client = client
                .with_header("Mcp-Protocol-Version", MODERN)
                .with_header("Mcp-Method", method);
            if let Some(name) = params["name"].as_str().or(params["uri"].as_str()) {
                client = client.with_header("Mcp-Name", name);
            }
            params["_meta"] = modern_meta();
        }
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        client.post("/mcp", body).await
    }

    /// The `result` of a request that HTTP and JSON-RPC both accept.
    pub async fn rpc(&self, method: &str, params: Value) -> Value {
        let answer = self.send(method, params).await.expect(200);
        assert!(answer["result"].is_object(), "{answer}");
        answer["result"].clone()
    }

    /// A tool's whole result, refused or not.
    pub async fn tool(&self, name: &str, arguments: Value) -> Value {
        let params = json!({"name": name, "arguments": arguments});
        self.rpc("tools/call", params).await
    }

    /// The content of a tool call that must succeed.
    pub async fn call(&self, name: &str, arguments: Value) -> Value {
        let result = self.tool(name, arguments).await;
        assert_eq!(result["isError"], false, "{result}");
        result["structuredContent"].clone()
    }

    /// The text of a tool call that must be refused with `expected` in it.
    pub async fn refused(&self, name: &str, arguments: Value, expected: &str) -> String {
        let result = self.tool(name, arguments).await;
        assert_eq!(result["isError"], true, "{result}");
        let message = text(&result["content"][0]["text"]);
        assert!(message.contains(expected), "{message}");
        message.to_owned()
    }

    pub async fn read(&self, action: &str, arguments: Value) -> Value {
        let call = json!({"action": action, "arguments": arguments});
        self.call("run_read", call).await
    }

    pub async fn read_refused(&self, action: &str, arguments: Value, expected: &str) -> String {
        let call = json!({"action": action, "arguments": arguments});
        self.refused("run_read", call, expected).await
    }

    /// `change` comes from `write(...)`: send the same one twice to replay it.
    pub async fn write(&self, change: &Value) -> Value {
        self.call("run_write", change.clone()).await
    }

    pub async fn write_refused(&self, change: &Value, expected: &str) -> String {
        self.refused("run_write", change.clone(), expected).await
    }

    /// The receipt of an earlier write.
    pub async fn lookup(&self, request_id: &Value) -> Value {
        self.read("operations_lookup", json!({"request_id": request_id}))
            .await
    }

    /// The actions resource: every action this caller may use now, as text.
    pub async fn index(&self) -> String {
        let read = self
            .rpc("resources/read", json!({"uri": ACTIONS_URI}))
            .await;
        let contents = read["contents"].as_array().unwrap();
        assert_eq!(contents.len(), 1);
        text(&contents[0]["text"]).to_owned()
    }

    /// The same as rows.
    pub async fn listed(&self) -> Vec<Listed> {
        let (mut tab, mut actions) = (String::new(), Vec::new());
        let mut names = BTreeSet::new();
        let index = self.index().await;
        for line in index.lines().skip(1).filter(|line| !line.is_empty()) {
            if let Some(heading) = line.strip_prefix("## ") {
                tab = heading.to_owned();
                continue;
            }
            let parts = line.split_once("): ").and_then(|(head, description)| {
                let (name, effect) = head.split_once(" (")?;
                Some((name, effect, description))
            });
            let (name, effect, description) =
                parts.unwrap_or_else(|| panic!("not an action: {line}"));
            assert!(names.insert(name), "duplicate action in resource: {name}");
            actions.push(Listed {
                name: name.to_owned(),
                tab: tab.clone(),
                effect: effect.to_owned(),
                description: description.to_owned(),
            });
        }
        actions
    }

    /// Every action `find_actions` offers this caller, page after page through each domain,
    /// with its input schema.
    pub async fn offered(&self) -> BTreeMap<String, Value> {
        let mut offered = BTreeMap::new();
        let found = self.call("find_actions", json!({})).await;
        for tab in found["domains"].as_array().unwrap() {
            // Actions may be relevant to several tabs, but only once within each tab.
            let mut names = BTreeSet::new();
            let mut offset = 0_u64;
            loop {
                let page = self
                    .call("find_actions", json!({"tab": tab, "offset": offset}))
                    .await;
                let actions = page["actions"].as_array().unwrap();
                assert!(actions.len() <= 3, "oversized page in {tab} at {offset}");
                for action in actions {
                    let name = text(&action["name"]);
                    assert!(names.insert(name.to_owned()), "duplicate {name} in {tab}");
                    if let Some(previous) = offered.insert(name.to_owned(), action.clone()) {
                        assert_eq!(&previous, action, "inconsistent {name} in {tab}");
                    }
                }
                let next = page.get("next_offset").expect("missing next_offset");
                if next.is_null() {
                    break;
                }
                let next = next
                    .as_u64()
                    .expect("next_offset must be a nonnegative integer");
                assert_eq!(actions.len(), 3, "short nonterminal page in {tab}");
                assert_eq!(next, offset + 3, "wrong offset in {tab}");
                assert!(next <= 10_000, "too many pages in {tab}");
                offset = next;
            }
        }
        offered
    }
}

/// One line of the actions resource.
pub struct Listed {
    pub name: String,
    pub tab: String,
    pub effect: String,
    pub description: String,
}

impl Listed {
    /// `POST /api/v1/suppliers` when the action was made from that route: such a description
    /// ends with it. `None` for an action written by hand, Python's `action.route is None`.
    pub fn route(&self) -> Option<&str> {
        let path = self.description.rfind(" /api/v1/")?;
        let method = self.description[..path].rfind(' ')? + 1;
        Some(&self.description[method..])
    }
}

pub fn modern_meta() -> Value {
    json!({
        "io.modelcontextprotocol/protocolVersion": MODERN,
        "io.modelcontextprotocol/clientInfo": {"name": "staff-fixture", "version": "1"},
        "io.modelcontextprotocol/clientCapabilities": {},
    })
}

/// The arguments of `run_write` with a request ID of its own.
pub fn write(action: &str, arguments: Value) -> Value {
    json!({
        "action": action,
        "arguments": arguments,
        "request_id": uuid::Uuid::new_v4().to_string(),
    })
}

/// A 30-day token of this colleague. Returns the caller and the token as the API shows it.
pub async fn connect(app: &TestApp, staff: &Client) -> (Mcp, Value) {
    connect_as(app, staff, "Work laptop").await
}

/// A second token of one person needs another name.
pub async fn connect_as(app: &TestApp, staff: &Client, name: &str) -> (Mcp, Value) {
    let issued = issue(staff, name, 30).await.expect(201);
    let mcp = Mcp::new(app.anonymous(), text(&issued["secret"]));
    (mcp, issued["token"].clone())
}

/// Gives a colleague another role in the home business from the next request on.
pub fn set_role(app: &TestApp, email: &str, role: &str) {
    let changed = app.sql(
        "UPDATE memberships SET role = $2, is_legacy_home = false
         WHERE user_id = $1::uuid AND team_id = $3::uuid",
        &[
            &app.person(email).to_string(),
            role,
            &app.team_id().to_string(),
        ],
    );
    assert_eq!(changed, 1, "{email}");
}

/// The audit log names a colleague by email as long as they have no display name.
pub fn without_display_name(app: &TestApp, email: &str) {
    app.sql(
        "UPDATE users SET display_name = NULL WHERE email = $1",
        &[email],
    );
}

/// For every action, the permission keys of which one alone is enough to use it. Empty when
/// a colleague without any key may. Python reads `action.permissions`; here a colleague
/// holds one key after the other and lists what they may use.
pub async fn action_permissions(app: &TestApp) -> BTreeMap<String, BTreeSet<&'static str>> {
    let role = insert(
        app,
        "roles",
        json!({"team_id": app.team_id(), "slug": "one-key", "name": "One key",
               "is_system": false, "is_owner_preset": false}),
    );
    let staff = app.staff("one-key@example.com", "one-key").await;
    let (mcp, _) = connect(app, &staff).await;
    let open: BTreeSet<String> = names(&mcp).await;
    let mut permissions: BTreeMap<String, BTreeSet<&'static str>> = open
        .iter()
        .map(|name| (name.clone(), BTreeSet::new()))
        .collect();
    for key in PERMISSION_CATALOG {
        app.sql(
            "DELETE FROM role_permissions WHERE role_id = $1::uuid",
            &[&role],
        );
        grant(app, &app.team_id().to_string(), &role, key);
        for name in names(&mcp).await.difference(&open) {
            permissions.entry(name.clone()).or_default().insert(key);
        }
    }
    permissions
}

async fn names(mcp: &Mcp) -> BTreeSet<String> {
    let listed = mcp.listed().await;
    listed.into_iter().map(|action| action.name).collect()
}

pub fn grant(app: &TestApp, team_id: &str, role_id: &str, key: &str) {
    app.sql(
        "INSERT INTO role_permissions (team_id, role_id, key) VALUES ($1::uuid, $2::uuid, $3)",
        &[team_id, role_id, key],
    );
}

/// Python's `mcp_fixture`: person 0 works in both businesses, person 1 only in the first.
/// Their role, `reader`, holds `stock.cost.view`. Each business has one SKU, named
/// `Catalogue Fixture <index>`.
pub struct TwoBusinesses {
    pub teams: [Business; 2],
    pub people: [Person; 2],
}

pub struct Business {
    pub id: String,
    pub slug: &'static str,
    pub reader_role: String,
}

pub struct Person {
    pub id: String,
    pub clerk_user_id: &'static str,
}

impl Business {
    pub fn clerk_org_id(&self) -> String {
        format!("org_{}", self.slug)
    }
}

impl TwoBusinesses {
    pub fn new(app: &TestApp) -> Self {
        let teams = ["mcp-0", "mcp-1"].map(|slug| {
            let id = app.add_team(slug).to_string();
            let reader_role = insert(
                app,
                "roles",
                json!({"team_id": id, "slug": "reader", "name": "Reader",
                       "is_system": false, "is_owner_preset": false}),
            );
            grant(app, &id, &reader_role, "stock.cost.view");
            Business {
                id,
                slug,
                reader_role,
            }
        });
        for (index, team) in teams.iter().enumerate() {
            insert(
                app,
                "skus",
                json!({"team_id": team.id, "our_ref": format!("{index}-fixture"),
                       "our_barcode": format!("b{index}-fixture"),
                       "name": format!("Catalogue Fixture {index}"),
                       "design": "fixture", "fabric": index.to_string()}),
            );
        }
        let people = ["user_0", "user_1"].map(|clerk_user_id| {
            let id = insert(
                app,
                "users",
                json!({"team_id": teams[0].id, "email": format!("mcp-{clerk_user_id}@example.com"),
                       "clerk_user_id": clerk_user_id, "password_hash": "!clerk-only",
                       "role": "reader", "is_disabled": false, "token_version": 0}),
            );
            Person { id, clerk_user_id }
        });
        for (person, team) in [(0, 0), (1, 0), (0, 1)] {
            insert(
                app,
                "memberships",
                json!({"user_id": people[person].id, "team_id": teams[team].id, "role": "reader",
                       "permission_source": "legacy", "is_disabled": false,
                       "is_legacy_home": team == 0}),
            );
        }
        Self { teams, people }
    }

    /// Python's `_clerk(users[person], teams[team])`.
    pub fn session(&self, person: usize, team: usize) -> String {
        let team = &self.teams[team];
        Token::new(self.people[person].clerk_user_id)
            .organisation(&team.clerk_org_id(), team.slug)
            .sign()
    }

    pub fn staff(&self, app: &TestApp, person: usize, team: usize) -> Client {
        app.anonymous().with_bearer(&self.session(person, team))
    }
}

/// Runs PL/pgSQL for every row written to a table, as the owner of the database. One at a
/// time: `remove_trigger` ends it. Python replaces a function of the app to fail or to stop
/// at the same place.
pub fn on_write(app: &TestApp, event: &str, table: &str, statements: &str) {
    app.sql(
        &format!(
            "CREATE FUNCTION test_trigger() RETURNS trigger LANGUAGE plpgsql
             SECURITY DEFINER SET search_path = public
             AS $body$ BEGIN {statements} RETURN NEW; END $body$"
        ),
        &[],
    );
    app.sql(
        &format!(
            "CREATE TRIGGER test_trigger {event} ON {table}
             FOR EACH ROW EXECUTE FUNCTION test_trigger()"
        ),
        &[],
    );
}

pub fn remove_trigger(app: &TestApp) {
    app.sql("DROP FUNCTION test_trigger() CASCADE", &[]);
}

/// Stops every request that is about to add a row to this table, until `release`. The
/// trigger stays: `remove_trigger` takes it away.
pub fn pause_inserts(app: &TestApp, table: &str) -> RowLock {
    pause_inserts_after(app, table, "")
}

/// Check the writing transaction's view immediately before pausing the insert.
pub fn pause_inserts_after(app: &TestApp, table: &str, check: &str) -> RowLock {
    let wait = "PERFORM pg_advisory_xact_lock_shared(hashtext(TG_TABLE_NAME));";
    on_write(app, "BEFORE INSERT", table, &format!("{check} {wait}"));
    RowLock::hold_as_written(app, "SELECT pg_advisory_xact_lock(hashtext($1))", table)
}
