//! Route actions: the staff API called through MCP as the owner of the token.

use std::{future::Future, time::Duration};

use chrono::Utc;
use futures_util::future::join;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, OWNER_EMAIL, TestApp,
    factories::{
        fulfilment::{invoice_delivery, paid_till_sale},
        ledger::{id_of, post_empty, system_entry},
        mcp::{
            self, ACTIONS_URI, Mcp, TwoBusinesses, on_write, pause_inserts, remove_trigger, write,
        },
        photos::sha256,
        price_lists::price_list,
        rows::insert,
        skus::insert_sku,
        stock::add_receipt,
        values::text,
    },
};

const INSTRUCTIONS: &str = "\
    Firstout is a furniture retailer's back office: catalogue, stock, warehouse, sales, till \
    and books. Work in three steps. 1) find_actions with a task or a sidebar tab returns up \
    to three actions you may use, each with its input schema; with no arguments it lists \
    your domains. 2) run_read runs a read action. 3) run_write runs a write action \
    immediately, as the token owner and under their Firstout permissions, so confirm intent \
    with the user first. Give every intended change a fresh UUID request_id. Sending a \
    recorded request_id again never repeats the change: it returns that change's receipt, \
    completed, failed or unknown. After a failed or unknown outcome, check with run_read \
    action operations_lookup and that request_id, then the record itself, and use a new \
    request_id for any further attempt. The resource firstout://actions lists every action \
    you may use now, grouped by tab. Domains: Home, Till, Catalogue, Stock, Warehouse, \
    Sales, Books, Admin. Access, identity, file uploads and document downloads stay in the \
    Firstout app.";
const UNAVAILABLE: &str = "unavailable with your current access";
const UNKNOWN_OUTCOME: &str = "Firstout could not confirm the outcome of this request. Look it \
    up with operations_lookup. If it stays unknown, check the record in Firstout before \
    retrying with a new request ID.";

/// The owner of the home business with a token, one SKU and one supplier. Python's
/// `_staff_connection`.
struct Connection {
    app: TestApp,
    staff: Client,
    mcp: Mcp,
    token: Value,
    sku_id: String,
}

async fn connection() -> Connection {
    let app = TestApp::with_config(mcp::settings).await;
    // A lock held across the route fails a test instead of hanging the run.
    app.sql(
        "DO $$ BEGIN
            EXECUTE format('ALTER DATABASE %I SET lock_timeout = ''10s''', current_database());
         END $$",
        &[],
    );
    let staff = app.owner().await;
    mcp::without_display_name(&app, OWNER_EMAIL);
    let (mcp, token) = mcp::connect(&app, &staff).await;
    let supplier = json!({"name": "Archive race supplier", "default_currency": "ZAR"});
    insert(&app, "suppliers", supplier);
    Connection {
        sku_id: insert_sku(&app, "RACE-EXISTING").to_string(),
        mcp: mcp.modern(),
        app,
        staff,
        token,
    }
}

impl Connection {
    fn set_role(&self, role: &str) {
        mcp::set_role(&self.app, OWNER_EMAIL, role);
    }

    async fn paused(&self) -> Mcp {
        let app = self
            .app
            .reconfigured(|config| config.mcp_writes_enabled = false);
        self.mcp.on(app.await)
    }

    fn suppliers(&self, name: &str) -> Value {
        self.app.value(
            "SELECT to_jsonb(count(*)) AS value FROM suppliers WHERE name = $1",
            &[name],
        )
    }

    /// The saved operation of a change, `null` when there is none.
    fn operation(&self, change: &Value) -> Value {
        self.app.value(
            "SELECT to_jsonb(o) AS value FROM mcp_operations o WHERE request_id = $1::uuid",
            &[text(&change["request_id"])],
        )
    }

    async fn events(&self, query: &str) -> Vec<Value> {
        let request = self
            .staff
            .request(actix_web::http::Method::GET, "/api/v1/audit/events")
            .query(&[("source", "mcp"), ("q", query)]);
        let page = request.send().await.expect(200);
        page["items"].as_array().unwrap().clone()
    }

    /// The label and result of every activity entry of one operation, without its replays.
    async fn outcomes(&self, operation_id: &Value) -> Vec<(String, String)> {
        let events = self.events(text(operation_id)).await;
        let mut outcomes: Vec<(String, String)> = events
            .iter()
            .filter(|event| event["operation_id"] == *operation_id)
            .map(|event| {
                let parts: Vec<&str> = text(&event["summary"]).split(" · ").collect();
                (parts[1].to_owned(), parts[parts.len() - 1].to_owned())
            })
            .filter(|(label, _)| label != "write replayed")
            .collect();
        outcomes.sort();
        outcomes
    }

    /// How often a supplier was written since the last call, and how many statements read or
    /// wrote suppliers at all. Python counts the calls of `run_route`; the route of
    /// `create_supplier` always looks for the name first, so no statement means no call.
    fn supplier_statements(&self) -> (usize, usize) {
        let statements = self.app.take_statements();
        let about = |words: &str| {
            let plain = statements.iter().map(|sql| sql.replace('"', ""));
            plain.filter(|sql| sql.contains(words)).count()
        };
        (about("INSERT INTO suppliers"), about("suppliers"))
    }
}

fn supplier(name: &str) -> Value {
    let body = json!({"name": name, "default_currency": "ZAR"});
    write("create_supplier", json!({"body": body}))
}

/// Takes the route's own answer out of a first receipt.
#[track_caller]
fn response(receipt: &mut Value) -> Value {
    let taken = receipt.as_object_mut().unwrap().remove("response");
    taken.unwrap_or_else(|| panic!("no response: {receipt}"))
}

fn outcomes<const N: usize>(expected: [(&str, &str); N]) -> Vec<(String, String)> {
    let expected = expected.into_iter();
    expected
        .map(|(label, result)| (label.to_owned(), result.to_owned()))
        .collect()
}

#[actix_web::test]
async fn test_route_read_write_receipt_replay_and_audit() {
    let it = connection().await;
    let (app, mcp) = (&it.app, &it.mcp);
    let home = mcp.call("find_actions", json!({})).await;
    assert!(
        home["domains"]
            .as_array()
            .unwrap()
            .contains(&json!("Books"))
    );
    let found = mcp
        .call("find_actions", json!({"query": "create supplier"}))
        .await;
    let create = crate::support::row(&found["actions"], "name", "create_supplier");
    assert_eq!(create["effect"], "write");
    assert_eq!(create["tab"], "Catalogue / Suppliers");
    assert_eq!(create["inputSchema"]["required"], json!(["body"]));
    assert!(create["inputSchema"].get("$defs").is_some());

    let sku = mcp.read("get_sku", json!({"sku_id": it.sku_id})).await;
    assert_eq!(sku["our_ref"], "RACE-EXISTING");
    let listed = mcp.read("list_suppliers", json!({"archived": false})).await;
    let names: Vec<&str> = listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| text(&item["name"]))
        .collect();
    assert_eq!(names, ["Archive race supplier"]);
    let window = json!({"from": "2026-01-01", "to": "2026-01-31"});
    let report = mcp.read("profit_loss", window).await;
    assert_eq!(report["from_date"], "2026-01-01");
    let mut wrong_runner = supplier("x");
    wrong_runner["action"] = json!("get_sku");
    mcp.write_refused(&wrong_runner, "runner matching").await;
    mcp.read_refused("create_supplier", json!({}), "runner matching")
        .await;

    app.take_statements();
    let change = supplier("Route Timber");
    let mut receipt = mcp.write(&change).await;
    assert_eq!(it.supplier_statements().0, 1);
    // Only the first answer carries the route's own response.
    assert_eq!(response(&mut receipt)["default_currency"], "ZAR");
    assert_eq!(receipt["status"], "completed");
    assert_eq!(receipt["action"], "create_supplier");
    // The saved receipt keeps identifiers only. The name was in the first response.
    let result = &receipt["result"];
    assert_eq!(result.as_object().unwrap().len(), 2);
    assert_eq!(result["http_status"], 201);
    let supplier_id = text(&result["id"]);
    supplier_id.parse::<Uuid>().unwrap();
    // The same request ID returns the saved receipt and never runs the route again.
    assert_eq!(mcp.write(&change).await, receipt);
    assert_eq!(mcp.lookup(&change["request_id"]).await, receipt);
    let mut another = supplier("Another name");
    another["request_id"] = change["request_id"].clone();
    mcp.write_refused(&another, "already used for a different change")
        .await;
    assert_eq!(it.supplier_statements(), (0, 0));
    assert_eq!(it.suppliers("Route Timber"), 1);
    assert_eq!(it.suppliers("Another name"), 0);

    let mut events = it.events(supplier_id).await;
    events.retain(|event| event["operation_id"] == receipt["operation_id"]);
    let mentioning = |words: &str| {
        let summaries = events.iter().map(|event| text(&event["summary"]));
        summaries.filter(|summary| summary.contains(words)).count()
    };
    assert_eq!(mentioning("write completed"), 1);
    // One neutral start, then exactly one outcome.
    assert_eq!(
        it.outcomes(&receipt["operation_id"]).await,
        outcomes([("write completed", "success"), ("write started", "started")])
    );
    assert!(mentioning("write replayed") > 0);
    for event in &events {
        assert_eq!(event["record_id"], supplier_id);
        assert_eq!(event["origin"], "mcp");
        assert_eq!(event["actor"], OWNER_EMAIL);
        assert_eq!(event["token_id"], it.token["id"]);
    }
    let reads = it.events("get sku").await;
    assert!(
        reads
            .iter()
            .any(|event| text(&event["summary"]).contains("action read · get sku"))
    );
}

/// Whether `create_supplier` shows up in a search and in the index, and the index itself.
async fn visible(mcp: &Mcp) -> (bool, bool, String) {
    let query = json!({"query": "create supplier"});
    let found = mcp.call("find_actions", query).await;
    let mut actions = found["actions"].as_array().unwrap().iter();
    let listing = mcp.index().await;
    (
        actions.any(|action| action["name"] == "create_supplier"),
        listing.contains("create_supplier (write)"),
        listing,
    )
}

#[actix_web::test]
async fn test_route_permissions_exclusions_and_paused_writes() {
    let it = connection().await;
    let (app, mcp) = (&it.app, &it.mcp);
    let (in_search, in_index, _) = visible(mcp).await;
    assert!(in_search && in_index);
    // Identity routes exist in the API but never in the catalogue.
    for excluded in [
        "create_token",
        "create_user",
        "update_role",
        "execute_records",
    ] {
        mcp.write_refused(&write(excluded, json!({})), UNAVAILABLE)
            .await;
    }
    mcp.read_refused("list_users", json!({}), "unavailable")
        .await;

    it.set_role("till"); // No catalogue.mutate.
    let (in_search, in_index, listing) = visible(mcp).await;
    assert!(!in_search && !in_index);
    assert!(listing.contains("get_supplier (read)"));
    assert!(listing.contains("create_till_sale (write)"));
    let denied = supplier("Denied Timber");
    mcp.write_refused(&denied, UNAVAILABLE).await;
    assert_eq!(it.operation(&denied), Value::Null);

    // Even past MCP's own check, the route refuses with its own permission.
    let seam = app.anonymous().acting_as(app.mcp_actor(OWNER_EMAIL));
    let body = denied["arguments"]["body"].clone();
    assert_eq!(seam.post("/api/v1/suppliers", body).await.status(), 403);
    // Python makes MCP's check say yes. Here the role changes between the two checks: with
    // the started receipt, which commits before the route runs.
    it.set_role("owner");
    on_write(
        app,
        "AFTER INSERT",
        "mcp_operations",
        "UPDATE memberships SET role = 'till' WHERE user_id = NEW.user_id AND team_id = NEW.team_id;",
    );
    mcp.write_refused(&denied, UNAVAILABLE).await;
    remove_trigger(app);
    it.set_role("owner");
    let refused = mcp.lookup(&denied["request_id"]).await;
    assert_eq!(refused["status"], "failed");
    assert!(
        text(&refused["message"]).contains("unavailable"),
        "{refused}"
    );
    let saved = it.operation(&denied);
    assert_eq!(saved["result"]["http_status"], 403);
    assert_eq!(it.suppliers("Denied Timber"), 0);
    let events = it.events("denied").await;
    let of_this_write = events
        .iter()
        .find(|event| event["operation_id"] == saved["id"]);
    let summary = text(&of_this_write.unwrap()["summary"]);
    assert!(
        summary.contains("write requested · create supplier · denied"),
        "{summary}"
    );

    let paused = it.paused().await;
    let (in_search, in_index, listing) = visible(&paused).await;
    assert!(!in_search && !in_index && !listing.contains("(write)"));
    assert!(listing.contains("get_supplier (read)"));
    paused
        .write_refused(&supplier("Paused Timber"), "paused")
        .await;
    assert_eq!(it.suppliers("Paused Timber"), 0);
}

#[actix_web::test]
async fn test_list_transfers_hides_line_cost_without_stock_cost_view() {
    let it = connection().await;
    let source = it.app.location_id(&it.staff, "Kramerville").await;
    let destination = it.app.location_id(&it.staff, "Bedfordview").await;
    add_receipt(&it.app, &it.sku_id, &source, None, "1.25", "40.00");
    let draft = it
        .staff
        .post(
            "/api/v1/transfers",
            json!({
                "from_location_id": source,
                "to_location_id": destination,
                "lines": [{"sku_id": it.sku_id, "qty": 1.25}],
            }),
        )
        .await
        .expect(201);
    let dispatch = format!("/api/v1/transfers/{}/dispatch", id_of(&draft));
    post_empty(&it.staff, &dispatch).await.expect(200);

    let costs = || async {
        let listed = it.mcp.read("list_transfers", json!({})).await;
        let transfers = listed["items"].as_array().unwrap().iter();
        transfers
            .flat_map(|transfer| transfer["lines"].as_array().unwrap())
            .map(|line| {
                line.get("unit_cost_zar")
                    .expect("missing unit_cost_zar")
                    .clone()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(costs().await, ["40.0000"]);
    it.set_role("warehouse"); // No stock.cost.view.
    assert_eq!(costs().await, [Value::Null]);
}

#[actix_web::test]
async fn test_journal_reads_follow_cost_visibility() {
    let it = connection().await;
    let today = Utc::now().date_naive().to_string();
    let entry = |kind: &str, memo: &str, debit: &str, credit: &str| {
        let lines = [(debit, "12.00", "0"), (credit, "0", "12.00")];
        system_entry(&it.app, kind, memo, &lines, &today)
    };
    let cost_id = entry("invoice", "MCP cost of sales", "5000", "1300");
    entry("bill", "MCP supplier bill", "1300", "2100");
    let one = json!({"journal_id": cost_id});

    /// The memos of the list and of the report, whether the cost journal is found, and how
    /// many journals are.
    async fn reads(
        mcp: &Mcp,
        cost_id: &str,
        today: &str,
    ) -> (Vec<String>, Vec<String>, bool, usize) {
        let memos = |rows: &Value| {
            let rows = rows.as_array().unwrap().iter();
            let mut memos: Vec<String> = rows.map(|row| text(&row["memo"]).to_owned()).collect();
            memos.sort();
            memos
        };
        let listed = mcp.read("list_journals", json!({})).await;
        let window = json!({"from": today, "to": today});
        let report = mcp.read("journal_report", window).await;
        let found = mcp.read("journals_find", json!({})).await;
        let found = found["items"].as_array().unwrap();
        (
            memos(&listed["items"]),
            memos(&report["entries"]),
            found.iter().any(|item| item["id"] == cost_id),
            found.len(),
        )
    }
    let read = || reads(&it.mcp, &cost_id, &today);
    let both = ["MCP cost of sales", "MCP supplier bill"].map(str::to_owned);
    let all = (both.to_vec(), both.to_vec(), true, 2);
    it.mcp.read("get_journal", one.clone()).await;
    assert_eq!(read().await, all);
    it.set_role("warehouse"); // No stock.cost.view.
    it.mcp
        .read_refused("get_journal", one.clone(), "Journal not found")
        .await;
    let bill = both[1..].to_vec();
    assert_eq!(read().await, (bill.clone(), bill, false, 1));
    it.set_role("buyer"); // stock.cost.view without any Books key.
    it.mcp.read("get_journal", one).await;
    assert_eq!(read().await, all);
}

#[actix_web::test]
async fn test_route_refusals_are_reported_and_saved_as_failed() {
    let it = connection().await;
    let mcp = &it.mcp;
    let body = json!({"default_currency": "private-value"});
    let invalid = write("create_supplier", json!({"body": body}));
    let refused = mcp.write_refused(&invalid, "Invalid arguments").await;
    assert!(refused.contains("body.name (missing)"), "{refused}");
    assert!(!refused.contains("private-value"), "{refused}");
    mcp.read_refused(
        "get_sku",
        json!({"sku_id": "../suppliers"}),
        "sku_id (uuid_parsing)",
    )
    .await;
    let missing = mcp
        .read_refused("get_sku", json!({"sku_id": Uuid::new_v4()}), "not found")
        .await;
    assert!(missing.contains("SKU"), "{missing}");

    let duplicate = supplier("Archive race supplier");
    let message = "A supplier with this name already exists";
    let refused = mcp.write_refused(&duplicate, message).await;
    assert!(refused.ends_with(&format!(": {message}")), "{refused}");
    let saved = it.operation(&duplicate);
    assert_eq!(saved.get("completed_at"), Some(&Value::Null));
    assert_eq!(
        saved["result"],
        json!({"state": "failed", "http_status": 409, "message": message})
    );
    // The request ID is spent. A replay reports the refusal and changes nothing.
    it.app.take_statements();
    let replay = mcp.write(&duplicate).await;
    assert_eq!(replay["status"], "failed");
    let told = text(&replay["message"]);
    assert!(told.starts_with(message) && told.contains("new request ID"));
    assert_eq!(mcp.lookup(&duplicate["request_id"]).await, replay);
    assert_eq!(it.supplier_statements(), (0, 0));
    assert_eq!(it.suppliers("Archive race supplier"), 1);
    // Never a success for a write that failed.
    assert_eq!(
        it.outcomes(&saved["id"]).await,
        outcomes([("write failed", "failed"), ("write started", "started")])
    );
}

#[actix_web::test]
async fn test_unrecorded_outcome_is_unknown_and_never_runs_twice() {
    let it = connection().await;
    let (app, mcp) = (&it.app, &it.mcp);
    let fail = |event: &str, table: &str, cause: &str| {
        on_write(app, event, table, &format!("RAISE EXCEPTION '{cause}';"));
    };
    // The route commits, then the database refuses to record what it answered.
    let lost = supplier("Lost Receipt Timber");
    fail(
        "BEFORE UPDATE",
        "mcp_operations",
        "connection lost with password hunter2",
    );
    let error = mcp.write_refused(&lost, UNKNOWN_OUTCOME).await;
    remove_trigger(app);
    assert!(!error.contains("hunter2"), "{error}");
    // The route committed its change, but MCP cannot know that.
    assert_eq!(it.suppliers("Lost Receipt Timber"), 1);
    app.take_statements();
    let replay = mcp.write(&lost).await;
    assert_eq!(replay["status"], "unknown");
    assert!(text(&replay["message"]).contains("new request ID"));
    assert_eq!(mcp.lookup(&lost["request_id"]).await, replay);
    assert_eq!(it.supplier_statements(), (0, 0));
    assert_eq!(it.suppliers("Lost Receipt Timber"), 1);

    // If two calls ever passed the token lock together, the unique request still decides.
    // Python makes the first lookup miss. Here the other call's receipt is not committed
    // until this one has looked and waits to save its own. Without foreign keys, or the
    // other call would hold the token row and this one would wait before it looks.
    let mut raced = lost.clone();
    raced["request_id"] = json!(Uuid::new_v4().to_string());
    let other_call = format!(
        "SET LOCAL session_replication_role = replica;
         INSERT INTO mcp_operations (id, team_id, user_id, token_id, token_version, request_id,
                                     action_name, arguments, result)
         SELECT gen_random_uuid(), team_id, user_id, token_id, token_version, '{}',
                action_name, arguments, result
         FROM mcp_operations WHERE request_id = '{}'",
        text(&raced["request_id"]),
        text(&lost["request_id"]),
    );
    app.take_statements();
    let mut answer = Value::Null;
    app.overtake(&other_call, async {
        let call = json!({"name": "run_write", "arguments": raced});
        let answered = mcp.send("tools/call", call).await;
        answer = answered.json()["result"].clone();
        answered
    })
    .await;
    assert_eq!(answer["isError"], false, "{answer}");
    assert_eq!(answer["structuredContent"]["status"], "unknown");
    assert_eq!(it.supplier_statements(), (0, 0));
    // The outcome could not be saved, so the log shows only the neutral start.
    assert_eq!(
        it.outcomes(&it.operation(&lost)["id"]).await,
        outcomes([("write started", "started")])
    );

    let failing = supplier("Server Error Timber");
    fail("BEFORE INSERT", "suppliers", "database password is hunter2");
    let error = mcp.write_refused(&failing, UNKNOWN_OUTCOME).await;
    remove_trigger(app);
    assert!(!error.contains("hunter2"), "{error}");
    app.take_statements();
    let replay = mcp.write(&failing).await;
    assert_eq!(replay["status"], "unknown");
    assert_eq!(mcp.lookup(&failing["request_id"]).await, replay);
    assert_eq!(it.supplier_statements(), (0, 0));
    assert_eq!(it.suppliers("Server Error Timber"), 0);
    assert_eq!(
        it.outcomes(&it.operation(&failing)["id"]).await,
        outcomes([
            ("write not confirmed", "unknown"),
            ("write started", "started"),
        ])
    );
}

/// Holding MCP's lock across the route would make the route wait on it forever.
async fn bounded<T>(calls: impl Future<Output = T>) -> T {
    let limit = Duration::from_secs(15);
    let done = actix_web::rt::time::timeout(limit, calls).await;
    done.expect("a write waited 15 s: MCP held a lock while the route ran")
}

#[actix_web::test]
async fn test_same_request_id_in_parallel_makes_one_record_and_holds_no_lock() {
    let it = connection().await;
    let (app, mcp) = (&it.app, &it.mcp);
    // The route works on its own connection and may need these rows. MCP's authorising
    // transaction locked them, so it must have committed by the time the route writes.
    let mut route = pause_inserts(app, "suppliers");
    app.take_statements();
    let change = supplier("Unlocked Timber");
    let (alone, ()) = bounded(join(mcp.write(&change), async {
        route.wait_for_waiting(1).await;
        app.sql("SELECT id FROM mcp_tokens FOR UPDATE NOWAIT", &[]);
        app.sql("SELECT id FROM teams FOR UPDATE NOWAIT", &[]);
        let started = it.operation(&change);
        assert!(
            started.is_object(),
            "no committed receipt while the route waits"
        );
        assert_eq!(started.get("completed_at"), Some(&Value::Null));
        assert_eq!(started["result"], json!({"state": "started"}));
        // The second caller must see the committed start before the first can finish.
        let replay = mcp.write(&change).await;
        assert_eq!(replay["status"], "unknown");
        route.release();
    }))
    .await;
    remove_trigger(app);
    assert_eq!(alone["status"], "completed");
    assert_eq!(it.supplier_statements().0, 1);

    let change = supplier("Parallel Timber");
    let (first, second) = bounded(join(mcp.write(&change), mcp.write(&change))).await;
    // The loser sees the started receipt, or the finished one if it arrived late.
    let statuses = [text(&first["status"]), text(&second["status"])];
    assert!(
        statuses
            .iter()
            .all(|it| ["completed", "unknown"].contains(it))
    );
    assert!(statuses.contains(&"completed"), "{statuses:?}");
    assert_eq!(it.supplier_statements().0, 1);
    assert_eq!(it.suppliers("Parallel Timber"), 1);
    let settled = mcp.lookup(&change["request_id"]).await;
    assert_eq!(settled["status"], "completed");
}

#[actix_web::test]
async fn test_disconnected_write_replays_without_leaking_its_actor() {
    use actix_web::HttpServer;
    use std::io::Write;

    let it = connection().await;
    let app = &it.app;
    let issued = mcp::issue(&it.staff, "Disconnect fixture", 30)
        .await
        .expect(201);
    let secret = text(&issued["secret"]);
    let mcp = Mcp::new(app.anonymous(), secret);
    let state = app.state().clone();
    let server = HttpServer::new(move || firstout_backend::app::create(state.clone()))
        .workers(1)
        .disable_signals()
        .bind(("127.0.0.1", 0))
        .unwrap();
    let address = server.addrs()[0];
    let running = server.run();
    let handle = running.handle();
    let worker = actix_web::rt::spawn(running);
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(3))
        .build()
        .unwrap();
    let anon = || {
        client
            .get(format!("http://{address}/api/v1/auth/me"))
            .header("Host", "localhost:8003")
    };

    let mut route = pause_inserts(app, "suppliers");
    let change = supplier("Disconnected write fixture");
    let call = json!({"jsonrpc":"2.0","id":9,"method":"tools/call","params":{
        "name":"run_write","arguments": change,
    }})
    .to_string();
    let headers = format!(
        "POST /mcp HTTP/1.1\r\nHost: localhost:8003\r\nAuthorization: Bearer {}\r\nAccept: application/json\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        secret,
        call.len()
    );
    let mut socket =
        std::net::TcpStream::connect_timeout(&address, Duration::from_secs(3)).unwrap();
    socket
        .set_write_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    socket
        .write_all(format!("{headers}{call}").as_bytes())
        .unwrap();

    route.wait_for_waiting(1).await;
    assert_eq!(it.operation(&change)["result"]["state"], "started");
    assert_eq!(anon().send().await.unwrap().status(), 401);
    drop(socket);
    assert_eq!(anon().send().await.unwrap().status(), 401);
    route.release();

    actix_web::rt::time::timeout(Duration::from_secs(5), async {
        while it.suppliers("Disconnected write fixture") == 0 {
            actix_web::rt::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    remove_trigger(app);
    assert_eq!(anon().send().await.unwrap().status(), 401);
    let replay = mcp.write(&change).await;
    assert!(
        matches!(text(&replay["status"]), "completed" | "unknown"),
        "{replay}"
    );
    assert_eq!(
        mcp.lookup(&change["request_id"]).await["operation_id"],
        replay["operation_id"]
    );
    assert_eq!(it.supplier_statements().0, 1);
    assert_eq!(it.suppliers("Disconnected write fixture"), 1);
    handle.stop(false).await;
    worker.await.unwrap().unwrap();
}

#[actix_web::test]
async fn test_unknown_body_keys_are_refused_before_the_route_runs() {
    let it = connection().await;
    let mcp = &it.mcp;
    it.app.take_statements();
    let mut top = supplier("Misspelt Timber");
    top["arguments"]["body"]["vat_numbr"] = json!("4000000000");
    let error = mcp.write_refused(&top, "Invalid arguments").await;
    assert!(
        error.ends_with(": Invalid arguments: body.vat_numbr (extra_forbidden)"),
        "{error}"
    );
    let nested = write(
        "create_transfer",
        json!({"body": {
            "from_location_id": Uuid::new_v4(),
            "to_location_id": Uuid::new_v4(),
            "lines": [{"sku_id": it.sku_id, "qty": 1, "bin": "A1"}],
        }}),
    );
    let error = mcp.write_refused(&nested, "Invalid arguments").await;
    assert!(
        error.ends_with(": Invalid arguments: body.lines.0.bin (extra_forbidden)"),
        "{error}"
    );
    // Neither route ran: the second one would have looked for the locations.
    let statements = it.app.take_statements();
    assert!(!statements.is_empty());
    let ran = |sql: &&String| {
        ["suppliers", "locations"]
            .iter()
            .any(|table| sql.contains(table))
    };
    assert_eq!(statements.iter().find(ran), None);
    assert_eq!(it.suppliers("Misspelt Timber"), 0);
    for refused in [&top, &nested] {
        assert_eq!(it.operation(refused), Value::Null);
    }

    let body = top["arguments"]["body"].as_object_mut().unwrap();
    body.remove("vat_numbr");
    assert_eq!(mcp.write(&top).await["status"], "completed");
    assert_eq!(it.supplier_statements().0, 1);
}

#[actix_web::test]
async fn test_route_writes_keep_a_digest_and_identifiers_only() {
    let it = connection().await;
    let mcp = &it.mcp;
    // In the order of the names, which is how the digest is taken.
    let body = json!({
        "billing_address": "12 Private Road, Johannesburg",
        "email": "private.person@example.com",
        "name": "Private Person",
        "phone": "+27 82 555 0101",
    });
    let change = write("create_customer", json!({"body": body}));
    let mut first = mcp.write(&change).await;
    // The caller gets the route's full answer once. It is never stored.
    let response = response(&mut first);
    assert_eq!(response["email"], body["email"]);

    let saved = it.operation(&change);
    let canonical = json!({"body": body}).to_string();
    assert_eq!(
        saved["arguments"],
        json!({"sha256": sha256(canonical.as_bytes()), "path": {}})
    );
    assert_eq!(saved["result"]["id"], response["id"]);
    assert_eq!(saved["result"]["http_status"], 201);
    for key in saved["result"].as_object().unwrap().keys() {
        assert!(
            ["id", "http_status"].contains(&key.as_str()) || key.ends_with("_id"),
            "{key}"
        );
    }
    let stored = json!([saved["arguments"], saved["result"]]).to_string();
    for private in body.as_object().unwrap().values() {
        assert!(!stored.contains(text(private)), "{private}");
    }

    assert_eq!(mcp.write(&change).await, first);
    let mut changed = change.clone();
    changed["arguments"]["body"]["phone"] = json!("+27 82 555 0102");
    mcp.write_refused(&changed, "already used for a different change")
        .await;

    // A path value names the record and is kept beside the digest.
    let update = write(
        "update_sku",
        json!({"sku_id": it.sku_id, "body": {"name": "Renamed"}}),
    );
    mcp.write(&update).await;
    let kept = it.operation(&update)["arguments"].clone();
    assert_eq!(kept["path"], json!({"sku_id": it.sku_id}));
    assert_eq!(kept.as_object().unwrap().len(), 2);
    let canonical = format!(
        r#"{{"body":{{"name":"Renamed"}},"sku_id":"{}"}}"#,
        it.sku_id
    );
    assert_eq!(kept["sha256"], sha256(canonical.as_bytes()));
}

#[actix_web::test]
async fn test_generated_transfer_receipt_uses_legacy_quantity_and_unset_fields() {
    let it = connection().await;
    let from = it.app.location_id(&it.staff, "Kramerville").await;
    let to = it.app.location_id(&it.staff, "Bedfordview").await;
    let mut change = write(
        "create_transfer",
        json!({"body": {
            "from_location_id": from, "to_location_id": to,
            "lines": [{"sku_id": it.sku_id, "qty": 1}],
            "notes": null,
        }}),
    );
    let mut saved = it.mcp.write(&change).await;
    assert_eq!(saved["status"], "completed");
    response(&mut saved);
    // Pydantic's Quantity serializer uses float even for whole values.
    let canonical = format!(
        r#"{{"body":{{"from_location_id":"{from}","lines":[{{"qty":1.0,"sku_id":"{}"}}],"notes":null,"to_location_id":"{to}"}}}}"#,
        it.sku_id
    );
    assert_eq!(
        it.operation(&change)["arguments"],
        json!({"sha256": sha256(canonical.as_bytes()), "path": {}})
    );
    it.app.take_statements();
    for equivalent in [json!("1"), json!("1.0000"), json!(1.0)] {
        change["arguments"]["body"]["lines"][0]["qty"] = equivalent;
        assert_eq!(it.mcp.write(&change).await, saved);
    }
    change["arguments"]["body"]["lines"][0]["qty"] = json!(2);
    it.mcp
        .write_refused(&change, "already used for a different change")
        .await;
    change["arguments"]["body"]["lines"][0]["qty"] = json!(1);
    change["arguments"]["body"]
        .as_object_mut()
        .unwrap()
        .remove("notes");
    it.mcp
        .write_refused(&change, "already used for a different change")
        .await;
    assert!(
        !it.app
            .take_statements()
            .iter()
            .any(|sql| sql.replace('"', "").contains("INSERT INTO transfers"))
    );
    assert_eq!(
        it.app
            .value("SELECT to_jsonb(count(*)) AS value FROM transfers", &[]),
        1
    );
}

#[actix_web::test]
async fn test_generated_price_receipt_uses_legacy_decimal_text() {
    let it = connection().await;
    let list = price_list(&it.staff, "MCP compatibility list", &[]).await;
    let mut change = write(
        "upsert_price_list_item",
        json!({
            "price_list_id": list, "body": {"sku_id": it.sku_id, "unit_ex_vat": 10.5},
        }),
    );
    let mut saved = it.mcp.write(&change).await;
    assert_eq!(saved["status"], "completed");
    response(&mut saved);
    let canonical = format!(
        r#"{{"body":{{"sku_id":"{}","unit_ex_vat":"10.5"}},"price_list_id":"{list}"}}"#,
        it.sku_id
    );
    assert_eq!(
        it.operation(&change)["arguments"],
        json!({"sha256": sha256(canonical.as_bytes()), "path": {"price_list_id": list}})
    );
    it.app.take_statements();
    change["arguments"]["body"]["unit_ex_vat"] = json!("10.5");
    assert_eq!(it.mcp.write(&change).await, saved);
    change["arguments"]["body"]["unit_ex_vat"] = json!("10.6");
    it.mcp
        .write_refused(&change, "already used for a different change")
        .await;
    assert!(
        !it.app
            .take_statements()
            .iter()
            .any(|sql| sql.replace('"', "").contains("price_list_items"))
    );
    assert_eq!(
        it.app.value("SELECT to_jsonb(unit_ex_vat::text) AS value FROM price_list_items WHERE price_list_id = $1::uuid", &[&list]),
        "10.50",
    );
}

#[actix_web::test]
async fn test_generated_validation_accepts_typed_query_and_refuses_zero_before_receipt() {
    let it = connection().await;
    let expected = it.mcp.read("list_journals", json!({"limit": 10})).await;
    assert_eq!(
        it.mcp.read("list_journals", json!({"limit": "10"})).await,
        expected
    );
    let from = it.app.location_id(&it.staff, "Kramerville").await;
    let to = it.app.location_id(&it.staff, "Bedfordview").await;
    let mut change = write(
        "create_transfer",
        json!({"body": {
            "from_location_id": from, "to_location_id": to,
            "lines": [{"sku_id": it.sku_id, "qty": "0"}],
        }}),
    );
    it.app.take_statements();
    let error = it
        .mcp
        .write_refused(&change, "body.lines.0.qty (greater_than)")
        .await;
    assert!(
        error.ends_with("Invalid arguments: body.lines.0.qty (greater_than)"),
        "{error}"
    );
    assert_eq!(it.operation(&change), Value::Null);
    assert!(
        !it.app
            .take_statements()
            .iter()
            .any(|sql| sql.replace('"', "").contains("INSERT INTO mcp_operations"))
    );
    it.mcp
        .read_refused(
            "operations_lookup",
            json!({"request_id": change["request_id"]}),
            "No operation found",
        )
        .await;
    change["arguments"]["body"]["lines"][0]["qty"] = json!("1");
    assert_eq!(it.mcp.write(&change).await["status"], "completed");
}

#[actix_web::test]
async fn test_sku_colour_clear_replays_blank_and_null_as_the_same_receipt() {
    let it = connection().await;
    let mut change = write(
        "update_sku",
        json!({
            "sku_id": it.sku_id, "body": {"colour_name": " \t ", "swatch_hex": "   "},
        }),
    );
    let mut receipt = it.mcp.write(&change).await;
    assert_eq!(receipt["status"], "completed");
    response(&mut receipt);
    let canonical = format!(
        r#"{{"body":{{"colour_name":null,"swatch_hex":null}},"sku_id":"{}"}}"#,
        it.sku_id
    );
    assert_eq!(
        it.operation(&change)["arguments"]["sha256"],
        sha256(canonical.as_bytes())
    );
    it.app.take_statements();
    change["arguments"]["body"] = json!({"colour_name": null, "swatch_hex": null});
    assert_eq!(it.mcp.write(&change).await, receipt);
    change["arguments"]["body"] = json!({"swatch_hex": null});
    it.mcp
        .write_refused(&change, "already used for a different change")
        .await;
    change["arguments"]["body"] = json!({"colour_name": "Blue", "swatch_hex": null});
    it.mcp
        .write_refused(&change, "already used for a different change")
        .await;
    assert!(
        !it.app
            .take_statements()
            .iter()
            .any(|sql| sql.replace('"', "").contains("UPDATE skus"))
    );
}

#[actix_web::test]
async fn test_python_whitespace_clears_the_stored_sku_colour_and_swatch() {
    let it = connection().await;
    let path = format!("/api/v1/skus/{}", it.sku_id);
    let seeded = it
        .staff
        .patch(
            &path,
            json!({
                "colour_name": "Indigo", "swatch_hex": "#1a2b3c",
            }),
        )
        .await
        .expect(200);
    assert_eq!(seeded["colour_name"], "Indigo");
    assert_eq!(seeded["swatch_hex"], "#1a2b3c");
    let mut change = write(
        "update_sku",
        json!({
            "sku_id": it.sku_id, "body": {"colour_name": "\u{1c}\u{1f}", "swatch_hex": "\u{1e}\u{1d}"},
        }),
    );
    let mut first = it.mcp.write(&change).await;
    assert_eq!(first["status"], "completed");
    let answer = response(&mut first);
    let row = it.staff.get(&path).await.expect(200);
    for field in ["colour_name", "swatch_hex"] {
        assert_eq!(answer.get(field), Some(&Value::Null));
        assert_eq!(row.get(field), Some(&Value::Null));
    }
    it.app.take_statements();
    change["arguments"]["body"] = json!({"colour_name":null,"swatch_hex":null});
    assert_eq!(it.mcp.write(&change).await, first);
    for body in [
        json!({"swatch_hex":null}),
        json!({"colour_name":"Indigo","swatch_hex":null}),
    ] {
        change["arguments"]["body"] = body;
        it.mcp
            .write_refused(&change, "already used for a different change")
            .await;
    }
    assert!(
        !it.app
            .take_statements()
            .iter()
            .any(|sql| sql.replace('"', "").contains("UPDATE skus"))
    );
}

#[actix_web::test]
async fn test_mcp_rejects_unknown_fields_under_either_spelling_of_a_uuid_key() {
    let it = connection().await;
    let lowercase = "abcdef01-abcd-4030-8000-0123456789ab";
    let uppercase = lowercase.to_uppercase();
    let reference = Uuid::nil();
    for (action, field, root, entry) in [
        (
            "create_reorder_draft_po",
            "factory_unit_amounts",
            json!({"sku_ids":[lowercase]}),
            json!({"supplier_id":reference,"amount":"10.50"}),
        ),
        (
            "confirm_auto_match",
            "expected_targets",
            json!({"line_ids":[lowercase]}),
            json!({"kind":"invoice","document_id":reference}),
        ),
    ] {
        for keys in [[lowercase, &uppercase], [&uppercase, lowercase]] {
            for invalid in keys {
                let mut body = root.clone();
                let mut map = serde_json::Map::new();
                for key in keys {
                    let mut value = entry.clone();
                    if key == invalid {
                        value["unknown_field"] = json!("fixture-private-extra-value");
                    }
                    map.insert(key.into(), value);
                }
                body[field] = Value::Object(map);
                let change = write(action, json!({"body":body}));
                it.app.take_statements();
                let error = it.mcp.write_refused(&change, &format!(
                    "Invalid arguments: body.{field}.{invalid}.unknown_field (extra_forbidden)"
                )).await;
                assert!(!error.contains("fixture-private-extra-value"));
                let statements = it.app.take_statements();
                assert!(
                    !statements.iter().any(|sql| {
                        let sql = sql.replace('"', "");
                        [
                            "INSERT INTO mcp_operations",
                            "purchase_orders",
                            "bank_import_lines",
                        ]
                        .iter()
                        .any(|table| sql.contains(table))
                    }),
                    "route or receipt was reached for {action}"
                );
                assert_eq!(it.operation(&change), Value::Null);
            }
        }
    }
}

#[actix_web::test]
async fn test_slow_generated_route_logs_template_and_redacts_client_data() {
    use crate::support::factories::concurrency::RowLock;
    use std::{
        io::Write,
        sync::{Arc, Mutex},
    };
    use tracing::instrument::WithSubscriber;
    use tracing_subscriber::{EnvFilter, Layer, filter::filter_fn, layer::SubscriberExt};

    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Vec<u8>>>);
    impl Write for Log {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().write(data)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    let it = connection().await;
    let token = mcp::issue(&it.staff, "Diagnostic fixture", 30)
        .await
        .expect(201);
    let secret = text(&token["secret"]);
    let mcp = Mcp::new(it.app.anonymous(), secret);
    for level in ["info", "trace"] {
        let log = Log::default();
        let writer = log.clone();
        let subscriber = tracing_subscriber::registry()
            .with(EnvFilter::new(level))
            .with(
                tracing_subscriber::fmt::layer()
                    .json()
                    .with_writer(move || writer.clone())
                    .with_filter(filter_fn(|metadata| {
                        metadata.target() != "rmcp" && !metadata.target().starts_with("rmcp::")
                    })),
            );
        let mut row = RowLock::hold(
            &it.app,
            "SELECT id FROM skus WHERE id = $1::uuid",
            &it.sku_id,
        );
        let change = write(
            "update_sku",
            json!({
                "sku_id": it.sku_id, "body": {"name": format!("fixture-private-name-{level}")}
            }),
        );
        let (receipt, ()) = bounded(join(
            mcp.write(&change).with_subscriber(subscriber),
            async {
                row.wait_for_waiting(1).await;
                actix_web::rt::time::sleep(Duration::from_millis(1100)).await;
                row.release();
            },
        ))
        .await;
        assert_eq!(receipt["status"], "completed");
        let bytes = log.0.lock().unwrap();
        let log = std::str::from_utf8(&bytes).unwrap();
        assert!(
            log.contains("Slow request PATCH /api/v1/skus/{sku_id} status=200 duration="),
            "{log}"
        );
        for secret_value in [secret, &it.sku_id, "fixture-private-name-"] {
            assert!(
                !log.contains(secret_value),
                "request data in captured {level} logs"
            );
        }
    }
}

#[actix_web::test]
async fn test_optional_delivery_actions_distinguish_omission_empty_object_and_null() {
    let it = connection().await;
    let sale = paid_till_sale(&it.app, &it.staff, "MCP-DELIVERY-BODY").await;
    let draft = it
        .staff
        .post(
            "/api/v1/deliveries",
            invoice_delivery(&sale.invoice_id, &sale.location_id),
        )
        .await
        .expect(201);
    for (action, stage) in [
        ("pack_delivery", "packed"),
        ("complete_delivery", "delivered"),
    ] {
        let mut change = write(action, json!({"delivery_id": draft["id"], "body": null}));
        it.mcp
            .write_refused(&change, "Invalid arguments: body (model_type)")
            .await;
        assert_eq!(it.operation(&change), Value::Null);
        change["arguments"].as_object_mut().unwrap().remove("body");
        let mut result = it.mcp.write(&change).await;
        assert_eq!(result["status"], "completed");
        assert_eq!(response(&mut result)["status"], stage);
        change["arguments"]["body"] = json!({});
        it.mcp
            .write_refused(&change, "already used for a different change")
            .await;
        change["arguments"].as_object_mut().unwrap().remove("body");
        assert_eq!(it.mcp.write(&change).await, result);
    }
}

async fn instructions_and_resource(mcp: Mcp, hello: Value, it: &Connection) {
    assert_eq!(hello["instructions"], INSTRUCTIONS);
    let listed = mcp.rpc("resources/list", json!({})).await;
    let resources = listed["resources"].as_array().unwrap();
    assert_eq!(resources.len(), 1);
    assert_eq!(resources[0]["uri"], ACTIONS_URI);
    let read = mcp.rpc("resources/read", json!({"uri": ACTIONS_URI})).await;
    let contents = read["contents"].as_array().unwrap();
    assert_eq!(contents.len(), 1);
    assert_eq!(contents[0]["mimeType"], "text/plain");
    let index = text(&contents[0]["text"]);
    for wanted in [
        "\n## Warehouse / Transfers\n",
        "\ntransfers_create_draft (write): ",
        "\ncreate_supplier (write): ",
    ] {
        assert!(index.contains(wanted), "{wanted}");
    }
    for unwanted in ["create_token", "inputSchema"] {
        assert!(!index.contains(unwanted), "{unwanted}");
    }
    let events = it.events("actions found").await;
    assert!(
        events
            .iter()
            .any(|event| text(&event["summary"]).contains("actions found"))
    );
}

#[actix_web::test]
async fn test_instructions_and_actions_resource_on_both_protocols() {
    assert!(INSTRUCTIONS.len() < 1200);
    for word in [
        "find_actions",
        "run_read",
        "run_write",
        "operations_lookup",
        ACTIONS_URI,
    ] {
        assert!(INSTRUCTIONS.contains(word), "{word}");
    }
    let modern = connection().await;
    let hello = modern.mcp.rpc("server/discover", json!({})).await;
    instructions_and_resource(modern.mcp.clone(), hello, &modern).await;

    let it = connection().await;
    let (older, _) = mcp::connect_as(&it.app, &it.staff, "Older client").await;
    let hello = older
        .rpc(
            "initialize",
            json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": {"name": "fixture", "version": "1"},
            }),
        )
        .await;
    instructions_and_resource(older, hello, &it).await;
}

/// With one person who belongs to two businesses.
#[actix_web::test]
async fn test_route_actions_stay_inside_the_token_business() {
    let app = TestApp::with_config(mcp::settings).await;
    let businesses = TwoBusinesses::new(&app);
    let (mcp, _) = mcp::connect(&app, &businesses.staff(&app, 0, 0)).await;

    // The same person belongs to both businesses. The token reaches only its own.
    let skus = mcp.read("list_skus", json!({})).await;
    let names: Vec<&Value> = skus["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| &item["name"])
        .collect();
    assert_eq!(names, ["Catalogue Fixture 0"]);
    // This role holds no write permission. The API opens the preview to all staff.
    let change = write("preview_auto_match", json!({}));
    let mut preview = mcp.write(&change).await;
    assert_eq!(preview["status"], "completed");
    assert_eq!(preview["result"]["http_status"], 200);
    response(&mut preview);
    assert_eq!(mcp.write(&change).await, preview);
    let owners = app.rows("SELECT team_id FROM mcp_operations", &[]);
    assert_eq!(owners, [json!({"team_id": businesses.teams[0].id})]);
}

// Appended to tests/it/mcp_route_actions.rs only for verification of the joined Core 6 artifact.
#[actix_web::test]
async fn test_core6_exact_numbers_reach_mcp_validation_and_dispatch() {
    use actix_web::HttpServer;

    let it = connection().await;
    let location = it.app.location_id(&it.staff, "Kramerville").await;
    let adjustment = it
        .staff
        .post(
            "/api/v1/adjustments",
            json!({
                "location_id": location, "reason": "opening",
            }),
        )
        .await
        .expect(201);
    let adjustment_id = id_of(&adjustment);
    let issued = mcp::issue(&it.staff, "Exact number fixture", 30)
        .await
        .expect(201);
    let secret = text(&issued["secret"]);
    let state = it.app.state().clone();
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
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let request_id = Uuid::new_v4();
    let sku = &it.sku_id;
    let send = |name, path: Value, body: &str| {
        let mut path = path.as_object().unwrap().clone();
        path.insert("body".into(), json!("fixture-raw-json-body"));
        let request = json!({
            "jsonrpc":"2.0","id":9,"method":"tools/call","params":{
                "name":"run_write","arguments":{
                    "action":name,"request_id":request_id,"arguments":path,
                }
            }
        })
        .to_string()
        .replace("\"fixture-raw-json-body\"", body);
        let client = client.clone();
        let endpoint = endpoint.clone();
        async move {
            let response = client
                .post(endpoint)
                .header("Host", "localhost:8003")
                .header("Accept", "application/json")
                .header("Content-Type", "application/json")
                .bearer_auth(secret)
                .body(request)
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), 200);
            response.json::<Value>().await.unwrap()["result"].clone()
        }
    };
    let path = json!({"adjustment_id": adjustment_id});
    for token in [
        "114.75999999999999",
        "1.1475999999999999e2",
        "18446744073709551617",
    ] {
        let body = format!(r#"{{"sku_id":"{sku}","qty_delta":{token},"unit_cost_zar":1}}"#);
        let result = send("add_adjustment_line", path.clone(), body.as_str()).await;
        assert_eq!(result["isError"], true, "{token}: {result}");
        assert!(
            text(&result["content"][0]["text"])
                .contains("Invalid arguments: body.qty_delta (decimal_"),
            "{token}: {result}"
        );
        assert_eq!(
            it.operation(&json!({"request_id": request_id})),
            Value::Null
        );
    }

    // The first corrected request moves both exact tokens through the normal route.
    // These are opposite sides of the cost rounding boundary in the Core 6 route test.
    let body = format!(
        r#"{{"sku_id":"{sku}","qty_delta":11476e-2,"unit_cost_zar":1.0004999999999999e-1}}"#
    );
    let result = send("add_adjustment_line", path.clone(), body.as_str()).await;
    assert_eq!(result["isError"], false, "{result}");
    assert_eq!(
        result["structuredContent"]["response"]["qty_delta"].as_f64(),
        Some(114.76)
    );
    let path = format!("/api/v1/adjustments/{adjustment_id}");
    let saved = it.staff.get(&path).await.expect(200);
    assert_eq!(saved["lines"].as_array().unwrap().len(), 1);
    assert_eq!(saved["lines"][0]["unit_cost_zar"], "0.1000");
    handle.stop(false).await;
    worker.await.unwrap().unwrap();
}

// Extra joined controls for the same exact-number decoder and raw MCP relay.
#[actix_web::test]
async fn test_core6_signed_and_duplicate_number_admission_matches_ordinary_http() {
    use actix_web::http::Method;

    let it = connection().await;
    let location = it.app.location_id(&it.staff, "Kramerville").await;
    let adjustment = it
        .staff
        .post(
            "/api/v1/adjustments",
            json!({
                "location_id": location, "reason": "count_fix",
            }),
        )
        .await
        .expect(201);
    let adjustment = id_of(&adjustment);
    let line_path = format!("/api/v1/adjustments/{adjustment}/lines");
    let issued = mcp::issue(&it.staff, "Literal JSON fixture", 30)
        .await
        .expect(201);
    let secret = text(&issued["secret"]);
    let client = it
        .app
        .anonymous()
        .with_bearer(secret)
        .with_header("Host", "localhost:8003")
        .with_header("Accept", "application/json");
    let mcp = Mcp::new(it.app.anonymous(), secret);
    let raw_call = |action: &str, id: Uuid, arguments: String| {
        let template = json!({
            "jsonrpc":"2.0","id":9,"method":"tools/call","params":{
                "name":"run_write","arguments":{
                    "action":action,"request_id":id,
                    "arguments":"fixture-raw-json-arguments",
                },
            }
        })
        .to_string();
        let body = template.replace("\"fixture-raw-json-arguments\"", &arguments);
        let client = client.clone();
        async move {
            client
                .request(Method::POST, "/mcp")
                .bytes("application/json", body.into_bytes())
                .send()
                .await
                .expect(200)["result"]
                .clone()
        }
    };
    let send = |id: Uuid, argument_fields: String| {
        raw_call(
            "add_adjustment_line",
            id,
            format!(r#"{{"adjustment_id":"{adjustment}",{argument_fields}}}"#),
        )
    };
    let sku = &it.sku_id;
    let with_body = |entries: &str| format!(r#""body":{{"sku_id":"{sku}",{entries}}}"#);
    let ordinary = |entries: &str| {
        it.staff.request(Method::POST, &line_path).bytes(
            "application/json",
            format!(r#"{{"sku_id":"{sku}",{entries}}}"#).into_bytes(),
        )
    };
    let receipt_row = |request_id| it.operation(&json!({"request_id":request_id}));

    for (number, cost) in [("0.10004999999999999", "0.1000"), ("0.10005", "0.1001")] {
        let ordinary_fields = format!(r#""qty_delta":11476e-2,"unit_cost_zar":{number}"#);
        let direct = ordinary(&ordinary_fields).send().await.expect(201);
        let id = Uuid::new_v4();
        let outcome = send(id, with_body(&ordinary_fields)).await;
        assert_eq!(outcome["isError"], false, "{outcome}");
        let created = &outcome["structuredContent"]["response"];
        let current = it
            .staff
            .get(&format!("/api/v1/adjustments/{adjustment}"))
            .await
            .expect(200);
        let stored = |id: &Value| {
            current["lines"]
                .as_array()
                .unwrap()
                .iter()
                .find(|line| line["id"] == *id)
                .unwrap()
        };
        assert_eq!(stored(&direct["id"])["unit_cost_zar"], cost);
        assert_eq!(stored(&created["id"])["unit_cost_zar"], cost);
        let before = current["lines"].as_array().unwrap().len();
        let replay = send(id, with_body(&ordinary_fields)).await;
        assert_eq!(
            replay["structuredContent"]["operation_id"],
            outcome["structuredContent"]["operation_id"]
        );
        assert!(replay["structuredContent"].get("response").is_none());
        assert_eq!(
            it.staff
                .get(&format!("/api/v1/adjustments/{adjustment}"))
                .await
                .expect(200)["lines"]
                .as_array()
                .unwrap()
                .len(),
            before
        );
    }

    for literal in [
        "114.75999999999999",
        "1.1475999999999999e2",
        "18446744073709551617",
        "-18446744073709551617",
    ] {
        let fields = format!(r#""qty_delta":{literal}"#);
        let direct = ordinary(&fields).send().await.expect(422);
        assert_eq!(
            direct["detail"][0]["type"], "decimal_max_digits",
            "{direct}"
        );
        it.app.take_statements();
        let id = Uuid::new_v4();
        let outcome = send(id, with_body(&fields)).await;
        let error = text(&outcome["content"][0]["text"]);
        assert!(
            error.ends_with("Invalid arguments: body.qty_delta (decimal_max_digits)"),
            "{error}"
        );
        assert!(!error.contains(literal));
        assert_eq!(receipt_row(id), Value::Null);
        assert!(
            !it.app.take_statements().iter().any(|sql| {
                let sql = sql.replace('"', "");
                sql.contains("INSERT INTO mcp_operations") || sql.contains("stock_adjustment_lines")
            }),
            "typed refusal reached an operation or adjustment route"
        );
    }

    let id = Uuid::new_v4();
    let signed = send(id, with_body(r#""qty_delta":-0.0"#)).await;
    assert_eq!(signed["isError"], true, "{signed}");
    assert!(text(&signed["content"][0]["text"]).contains("qty_delta must not be zero"));
    let digest = format!(
        r#"{{"adjustment_id":"{adjustment}","body":{{"qty_delta":-0.0,"sku_id":"{sku}"}}}}"#
    );
    assert_eq!(
        receipt_row(id)["arguments"]["sha256"],
        sha256(digest.as_bytes())
    );
    let signed_receipt = mcp.lookup(&json!(id)).await;
    assert_eq!(signed_receipt["status"], "failed");
    let same = send(id, with_body(r#""qty_delta":"-0.00""#)).await;
    assert_eq!(same["structuredContent"], signed_receipt);
    let unsigned = send(id, with_body(r#""qty_delta":-0"#)).await;
    assert!(text(&unsigned["content"][0]["text"]).contains("already used for a different change"));

    let last_normal = r#""qty_delta":18446744073709551617,"q\u0074y_delta":-1.2345"#;
    let last_wide = r#""q\u0074y_delta":-1.2345,"qty_delta":18446744073709551617"#;
    let direct = ordinary(last_normal).send().await.expect(201);
    assert_eq!(direct["qty_delta"].as_f64(), Some(-1.2345));
    let good = send(Uuid::new_v4(), with_body(last_normal)).await;
    assert_eq!(
        good["structuredContent"]["response"]["qty_delta"].as_f64(),
        Some(-1.2345)
    );
    assert_eq!(
        ordinary(last_wide).send().await.expect(422)["detail"][0]["type"],
        "decimal_max_digits"
    );
    let id = Uuid::new_v4();
    let bad = send(id, with_body(last_wide)).await;
    assert!(
        text(&bad["content"][0]["text"])
            .ends_with("Invalid arguments: body.qty_delta (decimal_max_digits)")
    );
    assert_eq!(receipt_row(id), Value::Null);

    // Spell the same envelope member twice, with the invalid body in either position.
    let first = with_body(r#""qty_delta":18446744073709551617"#);
    let second = format!(r#""b\u006fdy":{{"sku_id":"{sku}","qty_delta":-1.2345}}"#);
    let accepted = send(Uuid::new_v4(), format!("{first},{second}")).await;
    assert_eq!(accepted["isError"], false, "{accepted}");
    let id = Uuid::new_v4();
    let rejected = send(id, format!("{second},{first}")).await;
    assert!(
        text(&rejected["content"][0]["text"])
            .ends_with("Invalid arguments: body.qty_delta (decimal_max_digits)"),
        "{rejected}"
    );
    assert_eq!(receipt_row(id), Value::Null);

    // In a nested array item the escaped spelling addresses the same quantity
    // and the wide-number sidecar must also track the last occurrence there.
    let destination = it.app.location_id(&it.staff, "Bedfordview").await;
    let transfer_body = |entries: &str| {
        format!(
            r#"{{"from_location_id":"{location}","to_location_id":"{destination}","lines":[{{"sku_id":"{sku}",{entries}}}]}}"#,
        )
    };
    let valid_array = r#""qty":18446744073709551617,"q\u0074y":1.2345"#;
    let wrong_array = r#""q\u0074y":1.2345,"qty":18446744073709551617"#;
    let direct = it
        .staff
        .request(Method::POST, "/api/v1/transfers")
        .bytes("application/json", transfer_body(wrong_array).into_bytes())
        .send()
        .await
        .expect(422);
    assert_eq!(direct["detail"][0]["type"], "decimal_max_digits");
    assert_eq!(
        direct["detail"][0]["loc"],
        json!(["body", "lines", 0, "qty"])
    );
    let id = Uuid::new_v4();
    let rejected = raw_call(
        "create_transfer",
        id,
        format!(r#"{{"body":{}}}"#, transfer_body(wrong_array)),
    )
    .await;
    assert!(
        text(&rejected["content"][0]["text"])
            .ends_with("Invalid arguments: body.lines.0.qty (decimal_max_digits)")
    );
    assert_eq!(receipt_row(id), Value::Null);
    let corrected = raw_call(
        "create_transfer",
        id,
        format!(r#"{{"body":{}}}"#, transfer_body(valid_array)),
    )
    .await;
    assert_eq!(
        corrected["structuredContent"]["response"]["lines"][0]["qty_dispatched"].as_f64(),
        Some(1.2345),
        "{corrected}"
    );
}

#[actix_web::test]
async fn test_fresh_mcp_delivery_empty_bodies_and_ordinary_delivery_controls() {
    let it = connection().await;
    for (name, request) in [
        ("BODY-MCP-EMPTY", "mcp"),
        ("BODY-HTTP-OMIT", "omit"),
        ("BODY-HTTP-NULL", "null"),
    ] {
        let sale = paid_till_sale(&it.app, &it.staff, name).await;
        let draft = it
            .staff
            .post(
                "/api/v1/deliveries",
                invoice_delivery(&sale.invoice_id, &sale.location_id),
            )
            .await
            .expect(201);
        let id = id_of(&draft);
        for (transition, action, status) in [
            ("pack", "pack_delivery", "packed"),
            ("complete", "complete_delivery", "delivered"),
        ] {
            let uri = format!("/api/v1/deliveries/{id}/{transition}");
            let answer = match request {
                "omit" => post_empty(&it.staff, &uri).await.expect(200),
                "null" => it.staff.post(&uri, Value::Null).await.expect(200),
                _ => {
                    let mut change = write(action, json!({"delivery_id":id,"body":{}}));
                    let mut result = it.mcp.write(&change).await;
                    let first = response(&mut result);
                    assert_eq!(it.mcp.write(&change).await, result);
                    change["arguments"].as_object_mut().unwrap().remove("body");
                    it.mcp
                        .write_refused(&change, "already used for a different change")
                        .await;
                    first
                }
            };
            assert_eq!(answer["status"], status, "{name}");
        }
    }
}
/// The bridge routes the default client to Python and the opted-in client to
/// this Actix app. Native runs use Actix for both ends of the same assertions.
struct AliasReplay<'a> {
    writer: Mcp,
    reader: Mcp,
    it: &'a Connection,
    uppercase_first: bool,
}

impl<'a> AliasReplay<'a> {
    fn new(it: &'a Connection, native_writer: bool, uppercase_first: bool) -> Self {
        let native = it.mcp.clone().with_header("X-Fo-Native", "1");
        let bridge = it.mcp.clone();
        let (writer, reader) = if native_writer {
            (native, bridge)
        } else {
            (bridge, native)
        };
        Self {
            writer,
            reader,
            it,
            uppercase_first,
        }
    }

    async fn completed(
        &self,
        action: &str,
        body: Value,
        aliased: (&str, &str),
        alternatives: [Value; 2],
        distinct: (&str, Value),
        route_tables: &[&str],
    ) -> Value {
        let (field, key) = aliased;
        let mut alias = key.to_ascii_uppercase();
        if alias == key {
            alias = key.replace('-', "");
        }
        let (first, last) = if self.uppercase_first {
            (alias.as_str(), key)
        } else {
            (key, alias.as_str())
        };
        let [earlier, winner] = alternatives;
        let (other, other_value) = distinct;
        let mut change = write(action, json!({"body":body}));
        change["arguments"]["body"][field] = json!({
            (first): earlier,
            (other): other_value,
            (last): winner,
        });
        let request_id = change["request_id"].clone();
        let route_entered = |statements: Vec<String>| {
            statements.iter().any(|statement| {
                let statement = statement.to_ascii_lowercase();
                route_tables.iter().any(|table| statement.contains(table))
            })
        };
        self.it.app.take_statements();
        let mut first_receipt = self.writer.write(&change).await;
        assert_eq!(
            first_receipt["status"], "completed",
            "{action}: {first_receipt}"
        );
        assert!(
            route_entered(self.it.app.take_statements()),
            "{action}: missing business SQL on first write"
        );
        let answer = response(&mut first_receipt);
        let stored = self.it.operation(&change);
        assert_eq!(stored["id"], first_receipt["operation_id"]);
        assert!(stored["arguments"]["sha256"].is_string());

        // Use the canonical key and change the insertion order of distinct keys.
        for canonical in [
            json!({(other): other_value, (key): winner}),
            json!({(key): winner, (other): other_value}),
        ] {
            change["arguments"]["body"][field] = canonical;
            assert_eq!(self.reader.write(&change).await, first_receipt, "{action}");
        }
        change["arguments"]["body"][field] = json!({
            (last): winner,
            (other): other_value,
            (first): earlier,
        });
        self.reader
            .write_refused(&change, "already used for a different change")
            .await;
        assert!(
            !route_entered(self.it.app.take_statements()),
            "{action}: replay or conflict reached business SQL"
        );
        assert_eq!(
            self.writer.lookup(&request_id).await,
            first_receipt,
            "{action}"
        );
        assert_eq!(
            self.reader.lookup(&request_id).await,
            first_receipt,
            "{action}"
        );
        assert_eq!(self.it.operation(&change), stored, "{action}");
        answer
    }
}

#[actix_web::test]
async fn test_mcp_successful_reorder_uuid_alias_replay() {
    use crate::support::factories::{
        purchase_orders::order_path,
        purchasing::create_supplier,
        reorder::low_sku,
        values::{dec, decimal},
    };

    for native_writer in [false, true] {
        for uppercase_first in [false, true] {
            let it = connection().await;
            let replay = AliasReplay::new(&it, native_writer, uppercase_first);
            let supplier = create_supplier(&it.staff, "Alias reorder supplier").await;
            let item = low_sku(
                &it.app,
                &it.staff,
                "MCP-RO-ALIAS",
                2,
                Some(10),
                Some(&supplier),
            )
            .await;
            let other = low_sku(
                &it.app,
                &it.staff,
                "MCP-RO-DISTINCT",
                3,
                Some(10),
                Some(&supplier),
            )
            .await;
            let (item, other) = (id_of(&item), id_of(&other));
            let (earlier, winner) = if uppercase_first {
                ("74.25", "83.50")
            } else {
                ("83.50", "74.25")
            };
            let price = |amount| json!({"supplier_id":supplier,"amount":amount});
            let answer = replay
                .completed(
                    "create_reorder_draft_po",
                    json!({"sku_ids":[item,other]}),
                    ("factory_unit_amounts", item),
                    [price(earlier), price(winner)],
                    (other, price("63.25")),
                    &["purchase_orders", "po_lines"],
                )
                .await;
            let orders = answer["purchase_orders"].as_array().unwrap();
            assert_eq!(orders.len(), 1);
            let stored = it.staff.get(&order_path(&orders[0])).await.expect(200);
            let lines = stored["lines"].as_array().unwrap();
            assert_eq!(lines.len(), 2);
            for (sku, amount) in [(item, winner), (other, "63.25")] {
                let line = lines.iter().find(|line| line["sku_id"] == sku).unwrap();
                assert_eq!(decimal(&line["factory_unit_amount"]), dec(amount));
            }
        }
    }
}

#[actix_web::test]
async fn test_mcp_successful_bank_uuid_alias_replay() {
    use crate::support::factories::bank::{customer_invoice, import_path, upload};

    for native_writer in [false, true] {
        for uppercase_first in [false, true] {
            let it = connection().await;
            let replay = AliasReplay::new(&it, native_writer, uppercase_first);
            let first = customer_invoice(&it.staff, "Alias first target", "100.00").await;
            let second = customer_invoice(&it.staff, "Alias second target", "200.00").await;
            let other = customer_invoice(&it.staff, "Distinct target", "300.00").await;
            let (earlier, winner) = if uppercase_first {
                (&first, &second)
            } else {
                (&second, &first)
            };
            let csv_line = |invoice: &Value, day| {
                format!(
                    "2026-09-{day},EFT {},{}\n",
                    text(&invoice["invoice_number"]),
                    text(&invoice["total_inc_vat"]),
                )
            };
            let csv = format!(
                "Date,Description,Amount\n{}{}",
                csv_line(winner, 10),
                csv_line(&other, 11)
            );
            let statement = upload(&it.staff, &csv).await;
            let line_for = |invoice: &Value| {
                let number = text(&invoice["invoice_number"]);
                statement["lines"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|line| line["description"] == format!("EFT {number}"))
                    .unwrap()
            };
            let (line, distinct) = (line_for(winner), line_for(&other));
            let target = |invoice: &Value| json!({"kind":"invoice", "document_id":invoice["id"]});
            let answer = replay
                .completed(
                    "confirm_auto_match",
                    json!({"line_ids":[line["id"],distinct["id"]]}),
                    ("expected_targets", id_of(line)),
                    [target(earlier), target(winner)],
                    (id_of(distinct), target(&other)),
                    &[
                        "bank_import_lines",
                        "bank_import_line_allocations",
                        "payments",
                    ],
                )
                .await;
            assert_eq!(answer["skipped"], json!([]));
            assert_eq!(answer["applied"].as_array().unwrap().len(), 2);
            let stored = it.staff.get(&import_path(&statement)).await.expect(200);
            for (line, invoice) in [(line, winner), (distinct, &other)] {
                let applied = answer["applied"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|item| item["line_id"] == line["id"])
                    .unwrap();
                assert_eq!(applied["document_id"], invoice["id"]);
                let matched = stored["lines"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|item| item["id"] == line["id"])
                    .unwrap();
                assert!(matched["matched_payment_id"].is_string());
                assert_eq!(matched["allocations"].as_array().unwrap().len(), 1);
                assert_eq!(
                    matched["allocations"][0]["document_number"],
                    invoice["invoice_number"]
                );
            }
        }
    }
}

#[actix_web::test]
async fn test_mcp_successful_till_uuid_alias_replay() {
    use crate::support::factories::{
        skus::{opening_sku, priced_sku, put_bom},
        till::HELD,
    };
    use actix_web::http::Method;

    async fn till_pick(staff: &Client, kit_id: &str) -> Value {
        staff
            .post("/api/v1/picks", json!({"sku_id":kit_id,"qty":1}))
            .await
            .expect(201)
    }

    for native_writer in [false, true] {
        for uppercase_first in [false, true] {
            let it = connection().await;
            let replay = AliasReplay::new(&it, native_writer, uppercase_first);
            let warehouse = it.app.location_id(&it.staff, "Kramerville").await;
            let showroom = it.app.location_id(&it.staff, "Bedfordview").await;
            let part =
                opening_sku(&it.staff, "MCP-ALIAS-PART", &warehouse, 20, "40.00", None).await;
            let kit = priced_sku(&it.staff, "MCP-ALIAS-KIT", "300.00").await;
            let other = priced_sku(&it.staff, "MCP-DISTINCT-KIT", "400.00").await;
            let (kit, other) = (id_of(&kit), id_of(&other));
            for sku in [kit, other] {
                put_bom(&it.staff, sku, &[(id_of(&part), 1)]).await;
            }
            let first = till_pick(&it.staff, kit).await;
            let second = till_pick(&it.staff, kit).await;
            let distinct = till_pick(&it.staff, other).await;
            let (earlier, winner) = if uppercase_first {
                (&first, &second)
            } else {
                (&second, &first)
            };
            let held_id = Uuid::new_v4();
            let answer = replay.completed(
                "create_held_sale",
                json!({"id":held_id,"location_id":showroom,"lines":[{"sku_id":kit,"qty":1},{"sku_id":other,"qty":1}]}),
                ("linked_pick_ids", kit),
                [earlier["id"].clone(), winner["id"].clone()],
                (other, distinct["id"].clone()),
                &["held_sales", "stock_reservations", "picks"],
            ).await;
            assert_eq!(answer["id"], json!(held_id));
            let expected = json!({(kit): winner["id"], (other): distinct["id"]});
            assert_eq!(answer["linked_pick_ids"], expected);
            let stored = it
                .staff
                .request(Method::GET, HELD)
                .query(&[("location_id", &showroom)])
                .send()
                .await
                .expect(200);
            let rows = stored.as_array().unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0]["id"], json!(held_id));
            assert_eq!(rows[0]["linked_pick_ids"], expected);
        }
    }
}

#[actix_web::test]
async fn test_generated_mcp_body_faults_keep_other_argument_locations() {
    let it = connection().await;
    for (arguments, expected) in [
        (
            json!({
                "adjustment_id": "synthetic-bad-path",
                "body": {"sku_id":it.sku_id, "qty_delta":"synthetic-bad-quantity"},
                "fixture_extra":"synthetic-unexpected-value"
            }),
            "adjustment_id (uuid_parsing), body.qty_delta (decimal_parsing), fixture_extra (extra_forbidden)",
        ),
        (
            json!({
                "fixture_extra":"synthetic-unexpected-value",
                "body": {"sku_id":it.sku_id, "qty_delta":"synthetic-bad-quantity"}
            }),
            "adjustment_id (missing), body.qty_delta (decimal_parsing), fixture_extra (extra_forbidden)",
        ),
        (
            json!({
                "fixture_z":false,
                "adjustment_id":"synthetic-bad-path",
                "body":{"sku_id":it.sku_id,"qty_delta":"synthetic-bad-quantity"},
                "fixture_a":false, "fixture_k":false, "fixture_end":false
            }),
            "adjustment_id (uuid_parsing), body.qty_delta (decimal_parsing), fixture_z (extra_forbidden), fixture_a (extra_forbidden), fixture_k (extra_forbidden)",
        ),
    ] {
        let change = write("add_adjustment_line", arguments);
        it.app.take_statements();
        let reply = it.mcp.write_refused(&change, "Invalid arguments: ").await;
        assert!(
            reply.ends_with(&format!("Invalid arguments: {expected}")),
            "{reply}"
        );
        assert!(!reply.contains("synthetic-"));
        assert!(it.app.take_statements().iter().all(|statement| {
            let statement = statement.replace('"', "").to_ascii_lowercase();
            !statement.contains("insert into mcp_operations")
                && !statement.contains("stock_adjustment")
        }));
        assert_eq!(it.operation(&change), Value::Null);
    }
}

#[actix_web::test]
async fn test_generated_mcp_body_faults_keep_typed_parameters_and_request_id() {
    let it = connection().await;
    for (arguments, expected) in [
        (
            json!({"line_id": false, "body":{"payment_id":false}, "unrecognized":"synthetic-extra"}),
            "import_id (missing), line_id (uuid_type), body.payment_id (uuid_type), unrecognized (extra_forbidden)",
        ),
        (
            json!({"unrecognized":"synthetic-extra", "body":{"payment_id":false}, "import_id":"synthetic-import"}),
            "import_id (uuid_parsing), line_id (missing), body.payment_id (uuid_type), unrecognized (extra_forbidden)",
        ),
        (
            json!({"line_id":"synthetic-line","unrecognized":"synthetic-extra", "body":{"journal_id":false, "payment_id":false}, "import_id":false, "too_many":false}),
            "import_id (uuid_type), line_id (uuid_parsing), body.payment_id (uuid_type), body.journal_id (uuid_type), unrecognized (extra_forbidden)",
        ),
    ] {
        let change = write("match_bank_line", arguments);
        it.app.take_statements();
        let reply = it.mcp.write_refused(&change, "Invalid arguments: ").await;
        assert!(
            reply.ends_with(&format!("Invalid arguments: {expected}")),
            "{reply}"
        );
        assert!(!reply.contains("synthetic-"));
        assert!(it.app.take_statements().iter().all(|statement| {
            let sql = statement.replace('"', "").to_ascii_lowercase();
            !sql.contains("insert into mcp_operations") && !sql.contains("bank_import")
        }));
        assert_eq!(it.operation(&change), Value::Null);
    }

    let location = it.app.location_id(&it.staff, "Kramerville").await;
    let draft = it
        .staff
        .post(
            "/api/v1/adjustments",
            json!({"location_id":location,"reason":"opening"}),
        )
        .await
        .expect(201);
    let mut change = write(
        "add_adjustment_line",
        json!({
            "adjustment_id":true,
            "body":{"sku_id":it.sku_id,"qty_delta":"synthetic-quantity","unit_cost_zar":"100"}
        }),
    );
    it.app.take_statements();
    let reply = it.mcp.write_refused(&change, "Invalid arguments: ").await;
    assert!(
        reply.ends_with(
            "Invalid arguments: adjustment_id (uuid_type), body.qty_delta (decimal_parsing)"
        ),
        "{reply}"
    );
    assert!(!reply.contains("synthetic-"));
    assert!(it.app.take_statements().iter().all(|statement| {
        let sql = statement.replace('"', "").to_ascii_lowercase();
        !sql.contains("insert into mcp_operations") && !sql.contains("stock_adjustment")
    }));
    assert_eq!(it.operation(&change), Value::Null);
    change["arguments"]["adjustment_id"] = draft["id"].clone();
    change["arguments"]["body"]["qty_delta"] = json!("1");
    let mut receipt = it.mcp.write(&change).await;
    assert_eq!(response(&mut receipt)["new_qty"].as_f64(), Some(1.0));
    assert_eq!(receipt["status"], "completed");
    assert_eq!(receipt["result"]["http_status"], 201);
    it.app.take_statements();
    assert_eq!(it.mcp.write(&change).await, receipt);
    assert!(
        it.app
            .take_statements()
            .iter()
            .all(|statement| !statement.to_ascii_lowercase().contains("stock_adjustment"))
    );
}

#[actix_web::test]
async fn test_generated_mcp_parameters_with_valid_omitted_and_null_bodies() {
    let it = connection().await;
    let valid = Uuid::new_v4();
    let shouted = format!("URN:UUID:{valid}");
    let unexpected = format!("unknown.{}-/~", "field".repeat(18));
    let extra = format!("line_id (uuid_type), {unexpected} (extra_forbidden)");
    for (action, arguments, expected) in [
        (
            "match_bank_line",
            json!({"line_id":true,"import_id":valid,"body":{"payment_id":valid}}),
            "line_id (uuid_type)",
        ),
        (
            "match_bank_line",
            json!({"line_id":false,"import_id":valid}),
            "line_id (uuid_type), body (missing)",
        ),
        (
            "match_bank_line",
            json!({"line_id":false,"import_id":valid,"body":null}),
            "line_id (uuid_type), body (model_type)",
        ),
        (
            "match_bank_line",
            json!({"line_id":shouted,"import_id":valid,"body":{"payment_id":false}}),
            "line_id (uuid_parsing), body.payment_id (uuid_type)",
        ),
        (
            "match_bank_line",
            json!({"line_id":true,"import_id":format!("urn:uuid:{valid}"),"body":{"payment_id":valid},(unexpected.as_str()):"private-synthetic-value"}),
            extra.as_str(),
        ),
        (
            "pack_delivery",
            json!({"delivery_id":false}),
            "delivery_id (uuid_type)",
        ),
        (
            "pack_delivery",
            json!({"delivery_id":false,"body":null}),
            "delivery_id (uuid_type), body (model_type)",
        ),
        (
            "pack_delivery",
            json!({"delivery_id":false,"body":{}}),
            "delivery_id (uuid_type)",
        ),
    ] {
        let change = write(action, arguments);
        it.app.take_statements();
        let reply = it.mcp.write_refused(&change, "Invalid arguments: ").await;
        assert!(
            reply.ends_with(&format!("Invalid arguments: {expected}")),
            "{reply} expected {expected}"
        );
        assert!(!reply.contains("private-synthetic-value"));
        assert!(it.app.take_statements().iter().all(|statement| {
            let sql = statement.replace('"', "").to_ascii_lowercase();
            !sql.contains("insert into mcp_operations")
                && !sql.contains("bank_import")
                && !sql.contains("from deliveries")
        }));
        assert_eq!(it.operation(&change), Value::Null);
    }
}
