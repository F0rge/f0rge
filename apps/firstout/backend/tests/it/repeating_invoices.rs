//! B6 repeating invoices: monthly schedule, manual run posts INV (#567).

use std::time::Duration;

use actix_web::rt::{spawn, time::sleep};
use diesel::{Connection, PgConnection, QueryableByName, RunQueryDsl, sql_query, sql_types};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, TestApp,
    factories::{customers::create_customer, values::text},
};

const SCHEDULES: &str = "/api/v1/repeating-invoices";

async fn telephone_schedule(client: &Client, customer_id: &str) -> Value {
    let body = json!({
        "customer_id": customer_id,
        "name": "Monthly telephone",
        "day_of_month": 15,
        "next_date": "2026-01-15",
        "lines": [{"description": "Telephone", "qty": 1, "unit_ex_vat": "100.00"}],
    });
    client.post(SCHEDULES, body).await.expect(201)
}

fn path_of(schedule: &Value) -> String {
    format!("{SCHEDULES}/{}", text(&schedule["id"]))
}

#[actix_web::test]
async fn test_run_creates_posted_invoice() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer_id = create_customer(&owner, "Invoice Customer").await;
    let schedule = telephone_schedule(&owner, &customer_id).await;

    let path = format!("{}/run", path_of(&schedule));
    let resp = owner.post(&path, Value::Null).await;
    assert!(
        [200, 201].contains(&resp.status()),
        "{} {}",
        resp.status(),
        resp.text()
    );
    let body = resp.json();
    let invoice = &body["invoice"];
    assert!(text(&invoice["invoice_number"]).starts_with("INV-"));
    assert_eq!(invoice["customer_id"], customer_id);
    assert_eq!(invoice["lines"][0]["description"], "Telephone");
    assert_eq!(invoice["lines"][0]["qty"], 1);
    assert_eq!(invoice["lines"][0]["unit_ex_vat"], "100.00");
    assert_eq!(invoice["subtotal_ex_vat"], "100.00");

    let listed = owner.get("/api/v1/invoices").await.expect(200);
    let mut listed = listed["items"].as_array().unwrap().iter();
    assert!(listed.any(|row| row["id"] == invoice["id"]));
}

#[actix_web::test]
async fn test_failed_schedule_update_rolls_back_invoice() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer_id = create_customer(&owner, "Invoice Customer").await;
    let schedule = telephone_schedule(&owner, &customer_id).await;
    app.sql(
        "CREATE FUNCTION public.reject_advance() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
             RAISE EXCEPTION 'could not advance the schedule';
         END $$",
        &[],
    );
    app.sql(
        "CREATE TRIGGER reject_advance BEFORE UPDATE OF next_date ON repeating_invoices
         FOR EACH ROW EXECUTE FUNCTION public.reject_advance()",
        &[],
    );

    // Python's client re-raises the database error; over HTTP it is a bare 500.
    let path = path_of(&schedule);
    let failed = owner.post(&format!("{path}/run"), Value::Null).await;
    assert_eq!(failed.status(), 500, "{}", failed.text());

    let listed = owner.get("/api/v1/invoices").await.expect(200);
    let mut listed = listed["items"].as_array().unwrap().iter();
    assert!(!listed.any(|row| row["customer_id"] == customer_id));
    let reloaded = owner.get(&path).await.expect(200);
    assert_eq!(reloaded["next_date"], schedule["next_date"]);
}

#[actix_web::test]
async fn test_run_refuses_a_period_already_advanced() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer_id = create_customer(&owner, "Invoice Customer").await;
    let schedule = telephone_schedule(&owner, &customer_id).await;
    let path = format!("{}/run", path_of(&schedule));
    let period = json!({"expected_next_date": schedule["next_date"]});
    owner.post(&path, period.clone()).await.expect(201);

    let refused = owner.post(&path, period).await;
    assert_eq!(refused.status(), 409, "{}", refused.text());
    assert!(refused.detail().contains("next invoice date changed"));
}

#[derive(QueryableByName)]
struct Waiting {
    #[diesel(sql_type = sql_types::BigInt)]
    sessions: i64,
}

/// How many sessions of this database wait for another session's lock.
fn waiting(conn: &mut PgConnection) -> i64 {
    let row: Waiting = sql_query(
        "SELECT count(*) AS sessions FROM pg_stat_activity
         WHERE datname = current_database() AND cardinality(pg_blocking_pids(pid)) > 0",
    )
    .get_result(conn)
    .unwrap();
    row.sessions
}

#[actix_web::test]
async fn test_concurrent_repeating_runs_issue_one_invoice() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer_id = create_customer(&owner, "Concurrent Repeat Fixture").await;
    let body = json!({
        "customer_id": customer_id,
        "next_date": "2026-01-15",
        "day_of_month": 15,
        "lines": [{"description": "Rent", "qty": 1, "unit_ex_vat": "100"}],
    });
    let schedule = owner.post(SCHEDULES, body).await.expect(201);
    let path = format!("{}/run", path_of(&schedule));

    let mut blocker = app.admin();
    blocker
        .begin_test_transaction()
        .expect("a transaction that never commits");
    let locked = sql_query("SELECT id FROM repeating_invoices FOR UPDATE")
        .execute(&mut blocker)
        .unwrap();
    assert_eq!(locked, 1);
    let run = || {
        let (owner, path) = (owner.clone(), path.clone());
        spawn(async move { owner.post(&path, Value::Null).await })
    };
    let runs = [run(), run()];
    // A database lock, rather than a sleep, proves both runs reached FOR UPDATE with the
    // same expected date.
    let mut watcher = app.admin();
    let mut attempts = 0;
    while waiting(&mut watcher) < 2 && attempts < 1000 {
        attempts += 1;
        sleep(Duration::from_millis(10)).await;
    }
    drop(blocker);
    let mut results = Vec::new();
    for run in runs {
        results.push(run.await.unwrap());
    }
    let statuses: Vec<u16> = results.iter().map(|result| result.status()).collect();
    assert!(
        attempts < 1000,
        "the runs never met at the lock: {statuses:?}"
    );

    let (issued, refused): (Vec<_>, Vec<_>) =
        results.iter().partition(|result| result.status() == 201);
    assert_eq!((issued.len(), refused.len()), (1, 1), "{statuses:?}");
    assert_eq!(refused[0].status(), 409);
    assert!(refused[0].detail().contains("next invoice date changed"));
    let invoices = app.rows(
        "SELECT issue_date FROM tax_invoices WHERE customer_id = $1::uuid",
        &[&customer_id],
    );
    assert_eq!(invoices, [json!({"issue_date": "2026-01-15"})]);
    let persisted = owner.get(&path_of(&schedule)).await.expect(200);
    assert_eq!(persisted["next_date"], "2026-02-15");
}

#[actix_web::test]
async fn test_repeating_invoice_edit_changes_customer_lines_and_price() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let first_customer = create_customer(&owner, "Invoice Customer").await;
    let next_customer = create_customer(&owner, "New Repeat Customer").await;
    let schedule = telephone_schedule(&owner, &first_customer).await;
    let path = path_of(&schedule);

    let invalid = owner.patch(&path, json!({"lines": []})).await;
    assert_eq!(invalid.status(), 422);
    let change = json!({
        "customer_id": next_customer,
        "lines": [{"description": "Storage", "qty": 2, "unit_ex_vat": "125.00"}],
    });
    let changed = owner.patch(&path, change).await.expect(200);
    assert_eq!(changed["customer_id"], next_customer);
    assert_eq!(changed["lines"][0]["unit_ex_vat"], "125.00");

    let run = owner
        .post(&format!("{path}/run"), Value::Null)
        .await
        .expect(201);
    assert_eq!(run["invoice"]["customer_id"], next_customer);
    assert_eq!(run["invoice"]["subtotal_ex_vat"], "250.00");
    assert_eq!(run["invoice"]["lines"][0]["description"], "Storage");
}

#[actix_web::test]
async fn test_repeating_invoice_end_and_backdated_confirmation() {
    let app = TestApp::new().await;
    app.fakes().clock.freeze("2026-03-10T10:00:00Z");
    let owner = app.owner().await;
    let customer = create_customer(&owner, "Invoice Customer").await;
    let schedule = telephone_schedule(&owner, &customer).await;
    let path = path_of(&schedule);
    let expected = owner.get(&path).await.expect(200);
    assert_eq!(expected["periods_due"], 2); // 15 January and 15 February
    assert_eq!(expected["run_issue_date"], "2026-01-15");

    let ended = owner
        .patch(&path, json!({"end_date": "2026-03-09"}))
        .await
        .expect(200);
    assert_eq!(ended["is_ended"], true);
    assert_eq!(ended["end_date"], "2026-03-09");
    let refused = owner.post(&format!("{path}/run"), Value::Null).await;
    assert_eq!(refused.status(), 400);
    assert_eq!(
        refused.detail(),
        "This repeating invoice schedule has ended."
    );

    let resumed = owner
        .patch(&path, json!({"end_date": null}))
        .await
        .expect(200);
    assert_eq!(resumed["is_ended"], false);
    let run = owner
        .post(&format!("{path}/run"), Value::Null)
        .await
        .expect(201);
    assert_eq!(run["invoice"]["issue_date"], "2026-01-15");
}

#[actix_web::test]
async fn test_repeating_invoice_delete_requires_never_issued() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = create_customer(&owner, "Invoice Customer").await;
    let unused_path = path_of(&telephone_schedule(&owner, &customer).await);
    assert_eq!(owner.delete(&unused_path).await.status(), 204);
    assert_eq!(owner.get(&unused_path).await.status(), 404);

    let issued_path = path_of(&telephone_schedule(&owner, &customer).await);
    let run = owner
        .post(&format!("{issued_path}/run"), Value::Null)
        .await
        .expect(201);
    assert_eq!(run["schedule"]["has_issued"], true);
    let refused = owner.delete(&issued_path).await;
    assert_eq!(refused.status(), 409);
    assert!(refused.detail().contains("issued invoices"));
    let paused = owner.patch(&issued_path, json!({"is_active": false})).await;
    assert_eq!(paused.status(), 200);
}

fn issuance_counts(app: &TestApp) -> Value {
    app.value(
        "SELECT jsonb_build_array(
            (SELECT count(*) FROM tax_invoices),
            (SELECT count(*) FROM journal_entries)
         ) AS value",
        &[],
    )
}

async fn assert_schedule_not_issued(
    app: &TestApp,
    owner: &Client,
    schedule: &Value,
    before: &Value,
) {
    assert_eq!(&issuance_counts(app), before);
    let after = owner.get(&path_of(schedule)).await.expect(200);
    assert_eq!(after["next_date"], schedule["next_date"]);
    assert_eq!(after["has_issued"], false);
}

#[actix_web::test]
async fn test_invalid_repeating_run_json_cannot_issue_or_advance() {
    use actix_web::http::Method;

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer_id = create_customer(&owner, "Run JSON customer").await;
    let schedule = telephone_schedule(&owner, &customer_id).await;
    let run = format!("{}/run", path_of(&schedule));
    let before = issuance_counts(&app);

    // Both would issue if parsed as JSON. Only a genuinely empty body may
    // take the omitted-body path without a JSON media type.
    for body in [r#"{"expected_next_date":"2026-01-15"}"#, "null"] {
        for media in [
            None,
            Some(""),
            Some("text/plain"),
            // Python reads a type with two slashes as text/plain.
            Some("application/vnd.firstout/run+json"),
        ] {
            let request = owner.request(Method::POST, &run).bytes("", body);
            let request = match media {
                Some(value) => request.header("content-type", value),
                None => request,
            };
            let response = request.send().await;
            assert_schedule_not_issued(&app, &owner, &schedule, &before).await;
            assert_eq!(
                response.expect(422),
                json!({"detail":[{
                    "type":"model_attributes_type", "loc":["body"],
                    "msg":"Input should be a valid dictionary or object to extract fields from",
                    "input":body
                }]}),
                "{media:?}"
            );
        }
    }

    let invalid = owner
        .request(Method::POST, &run)
        .bytes("application/json", b"{".to_vec())
        .send()
        .await;
    assert_eq!(invalid.status(), 422, "{}", invalid.text());
    assert_eq!(invalid.json()["detail"][0]["type"], "json_invalid");
    assert_schedule_not_issued(&app, &owner, &schedule, &before).await;

    let missing = owner.post(&run, json!({})).await;
    assert_eq!(missing.status(), 422, "{}", missing.text());
    assert_eq!(
        missing.json()["detail"][0]["loc"],
        json!(["body", "expected_next_date"])
    );
    assert_schedule_not_issued(&app, &owner, &schedule, &before).await;

    let stale = owner
        .post(&run, json!({"expected_next_date": "2025-01-15"}))
        .await;
    assert_eq!(stale.status(), 409, "{}", stale.text());
    assert_schedule_not_issued(&app, &owner, &schedule, &before).await;

    let issued = owner.request(Method::POST, &run).send().await.expect(201);
    assert_eq!(issued["schedule"]["next_date"], "2026-02-15");
    let issued = owner.post(&run, Value::Null).await.expect(201);
    assert_eq!(issued["schedule"]["next_date"], "2026-03-15");
    assert_eq!(
        issuance_counts(&app),
        json!([
            before[0].as_i64().unwrap() + 2,
            before[1].as_i64().unwrap() + 2
        ]),
    );
}

#[actix_web::test]
async fn refused_repeating_runs_leave_the_schedule_untouched() {
    use actix_web::http::Method;

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer_id = create_customer(&owner, "Refused run customer").await;
    let schedule = telephone_schedule(&owner, &customer_id).await;
    let run = format!("{}/run", path_of(&schedule));
    let before = issuance_counts(&app);

    for (media, body, kind, loc) in [
        ("application/json", "  ", "json_invalid", json!(["body", 2])),
        (
            "application/json",
            "[]",
            "model_attributes_type",
            json!(["body"]),
        ),
        (
            "application/json",
            "false",
            "model_attributes_type",
            json!(["body"]),
        ),
        (
            "application/json",
            "\"\"",
            "model_attributes_type",
            json!(["body"]),
        ),
        (
            "application/json",
            r#"{"expected_next_date":null}"#,
            "date_type",
            json!(["body", "expected_next_date"]),
        ),
        (
            "application/json",
            r#"{"expected_next_date":"2026-02-30"}"#,
            "date_from_datetime_parsing",
            json!(["body", "expected_next_date"]),
        ),
        // Read as JSON: the missing field is what is wrong with it.
        (
            "application/problem+json; charset=utf-8",
            "{}",
            "missing",
            json!(["body", "expected_next_date"]),
        ),
    ] {
        let response = owner
            .request(Method::POST, &run)
            .bytes(media, body)
            .send()
            .await;
        assert_schedule_not_issued(&app, &owner, &schedule, &before).await;
        let detail = &response.expect(422)["detail"];
        assert_eq!(detail[0]["type"], kind, "{body}: {detail}");
        assert_eq!(detail[0]["loc"], loc, "{body}: {detail}");
    }

    let current = json!({"expected_next_date": "2026-01-15"});
    app.anonymous()
        .post(&run, current.clone())
        .await
        .expect(401);
    let till = app.staff("till-repeating@example.com", "till").await;
    till.post(&run, current.clone()).await.expect(403);
    assert_schedule_not_issued(&app, &owner, &schedule, &before).await;

    // Another business's schedule, customer and line.
    let team = app.add_team("other-schedules").to_string();
    let [other, customer, line] = [(); 3].map(|()| Uuid::new_v4().to_string());
    app.sql(
        "INSERT INTO customers (id, team_id, name, created_at, updated_at)
         VALUES ($1::uuid, $2::uuid, 'Other customer', now(), now())",
        &[&customer, &team],
    );
    app.sql(
        "INSERT INTO repeating_invoices (id, team_id, customer_id, day_of_month, next_date, has_issued, created_at, updated_at)
         VALUES ($1::uuid, $2::uuid, $3::uuid, 15, '2026-01-15', false, now(), now())",
        &[&other, &team, &customer],
    );
    app.sql(
        "INSERT INTO repeating_invoice_lines (id, team_id, schedule_id, description, qty, unit_ex_vat)
         VALUES ($1::uuid, $2::uuid, $3::uuid, 'Rent', 1, 100.00)",
        &[&line, &team, &other],
    );
    let hidden = owner
        .post(&format!("{SCHEDULES}/{other}/run"), current)
        .await;
    assert_eq!(hidden.status(), 404);
    // Not the answer of a route that does not exist.
    assert_ne!(hidden.detail(), "Not Found");
    assert_eq!(issuance_counts(&app), before);
    assert_eq!(
        app.value(
            "SELECT jsonb_build_array(next_date, has_issued) AS value
             FROM repeating_invoices WHERE id = $1::uuid",
            &[&other],
        ),
        json!(["2026-01-15", false])
    );
}

#[actix_web::test]
async fn test_repeating_run_revalidates_each_stored_line() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer_id = create_customer(&owner, "Legacy schedule customer").await;
    let before = issuance_counts(&app);

    for (description, price) in [("", "100"), ("A legacy zero-priced line", "0")] {
        let schedule = telephone_schedule(&owner, &customer_id).await;
        app.sql(
            "INSERT INTO repeating_invoice_lines
                (id, team_id, schedule_id, description, qty, unit_ex_vat, sort_order)
             SELECT gen_random_uuid(), team_id, id, $2, 1, $3::numeric, 1
             FROM repeating_invoices WHERE id = $1::uuid",
            &[text(&schedule["id"]), description, price],
        );
        let refused = owner
            .post(&format!("{}/run", path_of(&schedule)), Value::Null)
            .await;
        assert_eq!(refused.status(), 500, "{}", refused.text());
        assert_schedule_not_issued(&app, &owner, &schedule, &before).await;
    }
}

#[actix_web::test]
async fn test_repeating_run_rolls_back_at_deferred_schedule_check() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer_id = create_customer(&owner, "Deferred schedule customer").await;
    let schedule = telephone_schedule(&owner, &customer_id).await;
    let before = issuance_counts(&app);
    app.sql(
        "CREATE FUNCTION public.reject_deferred_advance() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
             RAISE check_violation USING MESSAGE = 'deferred schedule check';
         END $$",
        &[],
    );
    app.sql(
        "CREATE CONSTRAINT TRIGGER reject_deferred_advance AFTER UPDATE ON repeating_invoices
         DEFERRABLE INITIALLY DEFERRED FOR EACH ROW
         WHEN (OLD.next_date IS DISTINCT FROM NEW.next_date)
         EXECUTE FUNCTION public.reject_deferred_advance()",
        &[],
    );
    let refused = owner
        .post(&format!("{}/run", path_of(&schedule)), Value::Null)
        .await;
    assert_eq!(refused.status(), 500, "{}", refused.text());
    assert_schedule_not_issued(&app, &owner, &schedule, &before).await;
}

#[actix_web::test]
async fn test_schedule_edit_commits_before_a_failed_response_read() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer_id = create_customer(&owner, "Schedule edit customer").await;
    let schedule = telephone_schedule(&owner, &customer_id).await;
    let before = issuance_counts(&app);
    app.sql(
        "CREATE FUNCTION public.deny_edited_schedule_read() RETURNS trigger
         LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public AS $$
         BEGIN
             REVOKE SELECT ON public.repeating_invoices FROM fo_test_app;
             RETURN NEW;
         END $$",
        &[],
    );
    app.sql(
        "CREATE CONSTRAINT TRIGGER deny_edited_schedule_read AFTER UPDATE ON repeating_invoices
         DEFERRABLE INITIALLY DEFERRED FOR EACH ROW
         EXECUTE FUNCTION public.deny_edited_schedule_read()",
        &[],
    );

    let failed = owner
        .patch(&path_of(&schedule), json!({"name": "Committed name"}))
        .await;
    assert_eq!(failed.status(), 500, "{}", failed.text());
    assert_eq!(issuance_counts(&app), before);
    app.sql(
        "GRANT SELECT ON public.repeating_invoices TO fo_test_app",
        &[],
    );
    let saved = owner.get(&path_of(&schedule)).await.expect(200);
    assert_eq!(saved["name"], "Committed name");
    assert_eq!(saved["next_date"], schedule["next_date"]);
    assert_eq!(saved["has_issued"], false);
}

#[actix_web::test]
async fn test_bank_followup_over_loopback_http() {
    use std::net::TcpListener;

    use actix_web::HttpServer;
    use firstout_backend::app::create;

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = create_customer(&owner, "Loopback schedule customer").await;
    let schedule = telephone_schedule(&owner, &customer).await;
    let before = issuance_counts(&app);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let state = app.state().clone();
    let server = HttpServer::new(move || create(state.clone()))
        .workers(1)
        .listen(listener)
        .unwrap()
        .run();
    let handle = server.handle();
    let task = spawn(server);
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let token = app.token_for(crate::support::OWNER_EMAIL).sign();
    let post = |path| {
        client
            .post(format!("{base}{path}"))
            .header("Host", "test")
            .bearer_auth(&token)
    };

    let bank = post("/api/v1/bank-imports")
        .header("Content-Type", "multipart/form-data; boundary=smoke")
        .body(concat!(
            "--smoke\r\nContent-Disposition: form-data; name=\"file\"; filename=\"smoke.csv\"\r\n",
            "Content-Type: text/csv\r\n\r\nDate,Description,Amount\n2026-12- 7,Loopback receipt,25.00\n",
            "\r\n--smoke--\r\n",
        ))
        .send().await.unwrap();
    let status = bank.status();
    let detail = bank.json::<Value>().await.unwrap();
    assert_eq!(status, 201, "{detail}");
    assert_eq!(detail["lines"][0]["transaction_date"], "2026-12-07");

    let run = format!("{}/run", path_of(&schedule));
    let refused = post(run.as_str())
        .header("Content-Type", "application/json")
        .body("{")
        .send()
        .await
        .unwrap();
    assert_eq!(refused.status(), 422);
    assert_eq!(
        refused.json::<Value>().await.unwrap()["detail"][0]["type"],
        "json_invalid"
    );
    assert_schedule_not_issued(&app, &owner, &schedule, &before).await;

    let issued = post(run.as_str())
        .json(&json!({"expected_next_date": schedule["next_date"]}))
        .send()
        .await
        .unwrap();
    assert_eq!(issued.status(), 201);
    assert_eq!(
        issued.json::<Value>().await.unwrap()["schedule"]["next_date"],
        "2026-02-15"
    );
    handle.stop(true).await;
    task.await.unwrap().unwrap();
}
