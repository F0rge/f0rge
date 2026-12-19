//! VAT201 bi-monthly periods: lock snapshot, reopen, live vs frozen.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::support::{
    Client, Response, TestApp,
    factories::{
        customers::create_customer,
        invoices::create_invoice,
        ledger::{id_of, list, post_empty},
        vat201::create_vat_period,
    },
    pdf,
};

const PERIODS: &str = "/api/v1/vat201/periods";

fn path_of(period: &Value) -> String {
    format!("{PERIODS}/{}", id_of(period))
}

#[track_caller]
fn assert_not_locked(period: &Value) {
    assert!(period["status"].is_string());
    assert_ne!(period["status"], "locked");
}

#[actix_web::test]
async fn test_lock_freezes_one_period_other_stays_live() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = create_customer(&owner, "VAT201 Period Customer").await;
    let sell = async |day: &str, ex_vat: &str, what: &str| {
        create_invoice(&owner, &customer, day, ex_vat, what).await;
    };
    sell("2026-05-10", "1000.00", "May table").await;
    sell("2026-07-10", "2000.00", "July sofa").await;

    let may_jun = create_vat_period(&owner, "2026-05-01", "2026-06-30").await;
    let jul_aug = create_vat_period(&owner, "2026-07-01", "2026-08-31").await;
    let july = path_of(&jul_aug);
    let sales = |period: &Value| period["draft"]["standard_rated_supplies_ex_vat"].clone();

    let listed = owner.get(PERIODS).await.expect(200);
    let ids: BTreeSet<&str> = list(&listed).iter().map(id_of).collect();
    assert_eq!(ids, BTreeSet::from([id_of(&may_jun), id_of(&jul_aug)]));
    assert_eq!(list(&listed).len(), 2);

    assert_eq!(sales(&owner.get(&july).await.expect(200)), "2000.00");

    let lock = format!("{july}/lock");
    let locked = post_empty(&owner, &lock).await.expect(200);
    assert_eq!(locked["status"], "locked");
    assert_eq!(sales(&locked), "2000.00");
    assert!(locked["draft"]["output_tax"].is_string());

    assert_eq!(post_empty(&owner, &lock).await.status(), 409);

    sell("2026-07-20", "500.00", "July after lock").await;
    sell("2026-05-20", "300.00", "May after lock").await;

    let frozen = owner.get(&july).await.expect(200);
    assert_eq!(frozen["status"], "locked");
    assert_eq!(sales(&frozen), "2000.00");
    assert_eq!(frozen["draft"]["output_tax"], locked["draft"]["output_tax"]);

    let csv = owner.get(&format!("{july}/csv")).await;
    assert_eq!(csv.status(), 200);
    assert!(csv.header("content-type").unwrap().contains("text/csv"));
    assert!(csv.text().contains(",2300.00,"));
    assert!(!csv.text().contains(",2875.00,"));

    let pdf = owner.get(&format!("{july}/pdf")).await;
    assert_eq!(pdf.status(), 200);
    assert_eq!(pdf.header("content-type"), Some("application/pdf"));
    pdf::assert_openable(pdf.bytes());

    let live_may = owner.get(&path_of(&may_jun)).await.expect(200);
    assert_not_locked(&live_may);
    assert_eq!(sales(&live_may), "1300.00");

    let live = owner
        .get("/api/v1/reports/vat201?from=2026-07-01&to=2026-08-31")
        .await
        .expect(200);
    assert_eq!(live["standard_rated_supplies_ex_vat"], "2500.00");
}

#[actix_web::test]
async fn test_till_and_books_cannot_reopen_owner_can() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let period = create_vat_period(&owner, "2026-01-01", "2026-02-28").await;
    let path = path_of(&period);
    post_empty(&owner, &format!("{path}/lock"))
        .await
        .expect(200);
    let reopen = async |client: &Client, reason: &str| -> Response {
        let body = json!({"reason": reason});
        client.post(&format!("{path}/reopen"), body).await
    };

    let till = app.sign_in("till@example.com").await;
    assert_eq!(reopen(&till, "till reopen").await.status(), 403);
    let books = app.sign_in("books@example.com").await;
    assert_eq!(reopen(&books, "books reopen").await.status(), 403);
    let reopened = reopen(&owner, "correct figures").await.expect(200);
    assert_not_locked(&reopened);
    assert_eq!(reopened["reopen_reason"], "correct figures");
}

#[actix_web::test]
async fn test_invalid_range_returns_400() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let dates = |from: &str, to: &str| json!({"period_from": from, "period_to": to});
    let one_month = dates("2026-07-01", "2026-07-31");
    assert_eq!(owner.post(PERIODS, one_month).await.status(), 400);
    let mid_month = dates("2026-07-15", "2026-09-14");
    assert_eq!(owner.post(PERIODS, mid_month).await.status(), 400);

    let created = create_vat_period(&owner, "2026-09-01", "2026-10-31").await;
    let duplicate = dates("2026-09-01", "2026-10-31");
    assert_eq!(owner.post(PERIODS, duplicate).await.status(), 409);
    assert_eq!(created["period_from"], "2026-09-01");
}

/// Live HTTP, synthetic documents, and one durable snapshot from overlapping lock requests.
#[actix_web::test]
async fn test_vat_period_over_loopback_serializes_lock_and_refuses_unsigned_post() {
    use actix_web::HttpServer;
    use firstout_backend::app::create;
    use std::{net::TcpListener, time::Duration};

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = create_customer(&owner, "Loopback VAT customer").await;
    create_invoice(
        &owner,
        &customer,
        "2026-03-10",
        "100.00",
        "Loopback VAT sale",
    )
    .await;
    let period = create_vat_period(&owner, "2026-03-01", "2026-04-30").await;

    let token = app.token_for("owner@example.com").sign();
    let state = app.state().clone();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = HttpServer::new(move || create(state.clone()))
        .workers(1)
        .disable_signals()
        .listen(listener)
        .unwrap()
        .run();
    let handle = server.handle();
    let serving = actix_web::rt::spawn(server);
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(
        reqwest::header::HOST,
        reqwest::header::HeaderValue::from_static("test"),
    );
    let http = reqwest::Client::builder()
        .default_headers(headers)
        .no_proxy()
        .timeout(Duration::from_secs(8))
        .build()
        .unwrap();
    assert_eq!(
        http.get(format!("{base}/api/v1/health"))
            .send()
            .await
            .unwrap()
            .status(),
        200
    );

    let path = format!("{base}{}", path_of(&period));
    let lock = format!("{path}/lock");
    let unsigned = http
        .post(&lock)
        .json(&json!({"lock_books": true}))
        .send()
        .await
        .unwrap();
    assert_eq!(unsigned.status(), 401);

    let signed = || {
        http.post(&lock)
            .bearer_auth(&token)
            .json(&json!({"lock_books": true}))
            .send()
    };
    let (a, b) = futures_util::future::join(signed(), signed()).await;
    let mut responses = [a.unwrap(), b.unwrap()];
    responses.sort_by_key(reqwest::Response::status);
    let [accepted, denied] = responses;
    let status = accepted.status();
    let body = accepted.text().await.unwrap();
    assert_eq!(status, 200, "{body}");
    let locked: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(locked["status"], "locked");
    assert_eq!(locked["draft"]["output_tax"], "15.00");
    assert_eq!(denied.status(), 409);
    assert_eq!(
        denied.json::<Value>().await.unwrap(),
        json!({"detail":"VAT201 period is already locked"})
    );

    let vat_sources = format!("{base}/api/v1/reports/vat-sources/{}", id_of(&period));
    let history = http
        .get(vat_sources)
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert_eq!(history.status(), 200);
    let history = history.json::<Value>().await.unwrap();
    assert_eq!(list(&history["events"]).len(), 1);
    assert_eq!(history["events"][0]["action"], "lock");
    assert_eq!(list(&history["documents"]).len(), 1);

    let pdf = http
        .get(format!("{path}/pdf"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert_eq!(pdf.status(), 200);
    let pdf = pdf.bytes().await.unwrap();
    pdf::assert_openable(&pdf);
    assert!(pdf::text(&pdf).contains("VAT201 worksheet"));

    handle.stop(true).await;
    serving.await.unwrap().unwrap();
}

#[actix_web::test]
async fn test_lock_refuses_invalid_bytes_without_filing() {
    use actix_web::http::Method;

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let period = create_vat_period(&owner, "2026-03-01", "2026-04-30").await;
    let id = id_of(&period);
    let path = path_of(&period);
    for (media, bytes, kind, loc) in [
        (
            "application/json",
            br#"{"lock_books":true"#.as_slice(),
            "json_invalid",
            json!(["body", 18]),
        ),
        (
            "text/plain",
            br#"{"lock_books":true}"#.as_slice(),
            "model_attributes_type",
            json!(["body"]),
        ),
        (
            "",
            b"null".as_slice(),
            "model_attributes_type",
            json!(["body"]),
        ),
        (
            "application/json",
            br#"{"lock_books":"maybe"}"#.as_slice(),
            "bool_parsing",
            json!(["body", "lock_books"]),
        ),
    ] {
        let mut request = owner
            .request(Method::POST, &format!("{path}/lock"))
            .bytes(media, bytes);
        if media.is_empty() {
            request = request.header("content-type", "");
        }
        let response = request.send().await;
        let error = response.expect(422);
        let issues = list(&error["detail"]);
        let [issue] = issues.as_slice() else {
            panic!("{error}");
        };
        assert_eq!(issue["type"], kind, "{error}");
        if kind == "json_invalid" {
            assert_eq!(issue["loc"][0], "body", "{error}");
            assert!(issue["loc"][1].is_number(), "{error}");
            assert_eq!(issue["msg"], "JSON decode error");
        } else {
            assert_eq!(issue["loc"], loc, "{error}");
        }
        assert_eq!(
            owner.get(&path).await.expect(200)["status"],
            period["status"]
        );
        let sources = owner
            .get(&format!("/api/v1/reports/vat-sources/{id}"))
            .await
            .expect(200);
        assert!(list(&sources["events"]).is_empty());
        assert!(list(&owner.get("/api/v1/books-periods").await.expect(200)).is_empty());
    }
    let period = owner
        .post(&format!("{path}/lock"), json!({"lock_books":true}))
        .await
        .expect(200);
    assert_eq!(period["status"], "locked");
    let periods = owner.get("/api/v1/books-periods").await.expect(200);
    assert_eq!(list(&periods).len(), 1);
    assert_eq!(periods[0]["status"], "locked");
}

#[actix_web::test]
async fn test_lock_defaults_preserve_absent_null_and_empty_object() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    for (from, to, body) in [
        ("2026-01-01", "2026-02-28", None),
        ("2026-03-01", "2026-04-30", Some(Value::Null)),
        ("2026-05-01", "2026-06-30", Some(json!({}))),
    ] {
        let period = create_vat_period(&owner, from, to).await;
        let path = format!("{}/lock", path_of(&period));
        let result = if let Some(body) = body {
            owner.post(&path, body).await
        } else {
            post_empty(&owner, &path).await
        };
        assert_eq!(result.expect(200)["status"], "locked");
    }
    assert!(list(&owner.get("/api/v1/books-periods").await.expect(200)).is_empty());
}

#[actix_web::test]
async fn test_saved_worksheet_requires_every_filed_total() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let period = create_vat_period(&owner, "2026-03-01", "2026-04-30").await;
    let id = id_of(&period);
    let path = path_of(&period);
    let snapshot = json!({
        "period_from": "2026-03-01", "period_to": "2026-04-30",
        "standard_rated_supplies_ex_vat": "2000.00", "output_tax": "300.00",
        "input_tax": "340.00", "net_vat_payable": "-40.00",
        "invoice_count": 2, "credit_note_count": 1,
    });
    let store = |value: &Value| {
        app.sql(
            "UPDATE vat201_periods SET status = 'locked', snapshot_json = $2::jsonb WHERE id = $1::uuid",
            &[id, &value.to_string()],
        );
    };
    store(&snapshot);
    let detail = owner.get(&path).await.expect(200);
    let totals = [
        "standard_rated_supplies_ex_vat",
        "output_tax",
        "input_tax",
        "net_vat_payable",
    ];
    for field in totals {
        assert_eq!(detail["draft"][field], snapshot[field]);
    }
    assert!(detail["draft"]["control"].is_null());
    let csv = owner.get(&format!("{path}/csv")).await;
    assert_eq!(csv.status(), 200);
    assert!(
        csv.text()
            .contains("Net invoiced sales (excl. VAT),2000.00")
    );
    let pdf = owner.get(&format!("{path}/pdf")).await;
    assert_eq!(pdf.status(), 200);
    assert!(pdf::text(pdf.bytes()).contains("Net invoiced sales (excl. VAT)"));
    for field in totals {
        let mut partial = snapshot.clone();
        partial.as_object_mut().unwrap().remove(field);
        store(&partial);
        for suffix in ["", "/csv", "/pdf"] {
            let response = owner.get(&format!("{path}{suffix}")).await;
            assert_eq!(
                response.status(),
                500,
                "{field}{suffix}: {}",
                response.text()
            );
            assert!(response.header("content-disposition").is_none());
        }
    }
    app.sql(
        "UPDATE vat201_periods SET snapshot_json = NULL WHERE id = $1::uuid",
        &[id],
    );
    let refusal = owner.get(&path).await;
    assert_eq!(refusal.status(), 409);
    assert_eq!(
        refusal.detail(),
        "Locked VAT201 period is missing a snapshot"
    );
}

#[actix_web::test]
async fn test_vat_lock_refreshes_cost_visibility_after_concurrent_revocation() {
    use crate::{
        account_ledger::wait_for_advisory,
        support::factories::{ledger::account_ids, roles::create_role},
    };
    use diesel::{RunQueryDsl, connection::SimpleConnection, sql_query, sql_types::Text};
    use futures_util::future::join;

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let role = create_role(
        &owner,
        "Filing colleague",
        &["books.mutate", "stock.cost.view"],
    )
    .await;
    let clerk = app
        .staff(
            "filing-colleague@example.com",
            role["slug"].as_str().unwrap(),
        )
        .await;
    let ids = account_ids(&owner).await;
    let journal = owner
        .post(
            "/api/v1/journals",
            json!({
                "entry_date":"2026-03-07", "memo":"Internal cost adjustment", "status":"posted",
                "lines":[{"account_id":ids["2200"],"debit_zar":"12.50","credit_zar":"0"},
                         {"account_id":ids["1300"],"debit_zar":"0","credit_zar":"12.50"}]
            }),
        )
        .await
        .expect(201);
    let period = create_vat_period(&owner, "2026-03-01", "2026-04-30").await;
    let id = id_of(&period);
    let path = path_of(&period);
    let initial = owner.get(&path).await.expect(200);
    assert!(initial.to_string().contains("Internal cost adjustment"));
    let mut blocker = app.admin();
    blocker.batch_execute("BEGIN").unwrap();
    sql_query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind::<Text, _>(format!("vat201:{}", app.team_id()))
        .execute(&mut blocker)
        .unwrap();
    let revoke =
        async {
            wait_for_advisory(&app, "%pg_advisory_xact_lock%hashtextextended%").await;
            assert_eq!(app.sql(
            "DELETE FROM role_permissions WHERE role_id = $1::uuid AND key = 'stock.cost.view'",
            &[id_of(&role)],
        ), 1);
            blocker.batch_execute("COMMIT").unwrap();
        };
    let lock = format!("{path}/lock");
    let (answer, ()) = join(post_empty(&clerk, &lock), revoke).await;
    let saved = answer.expect(200);
    assert_eq!(saved["status"], "locked");
    let control = &saved["draft"]["control"];
    assert_eq!(control["closing"], initial["draft"]["control"]["closing"]);
    assert_eq!(control["restricted"], true, "{saved}");
    assert!(list(&control["other"]).is_empty());
    assert!(control.get("purchase_ids").is_none());
    assert!(!saved.to_string().contains(id_of(&journal)));
    let stored = app.value(
        "SELECT snapshot_json AS value FROM vat201_periods WHERE id = $1::uuid",
        &[id],
    );
    assert!(stored.to_string().contains(id_of(&journal)));
    assert!(stored["control"].get("purchase_ids").is_some());
    let read = clerk.get(&path).await.expect(200);
    assert_eq!(read["draft"]["control"], *control);
    let csv = clerk.get(&format!("{path}/csv")).await;
    assert_eq!(csv.status(), 200);
    assert!(!csv.text().contains("Internal cost adjustment"));
}

#[actix_web::test]
async fn test_long_worksheet_keeps_rows_notes_and_counts_on_a4_pages() {
    use crate::support::factories::roles::create_role;

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let period = create_vat_period(&owner, "2026-03-01", "2026-04-30").await;
    let path = path_of(&period);
    let mut snapshot = period["draft"].clone();
    snapshot["vendor_name"] = json!(
        "Étoile & <Atelier> Furniture and Hand-Finished Woodworking for the Southern African Retail Workshop"
    );
    snapshot["invoice_count"] = json!(47);
    snapshot["credit_note_count"] = json!(3);
    let fields = snapshot["fields"].as_array_mut().unwrap();
    assert_eq!(
        fields.iter().find(|f| f["number"] == "1").unwrap()["note"],
        "VAT included"
    );
    let source = uuid::Uuid::new_v4();
    let date = "2026-01-15";
    snapshot["late_items"] = Value::Array((1..=42).map(|i| json!({
        "id": uuid::Uuid::new_v4(), "number": format!("LateSale-{i:02}"), "credit": false,
        "party": "Synthetic customer", "date": date, "amount_ex": "100.00", "vat":"15.00",
        "supply_field": if i == 42 { Value::Null } else { json!("1") },
        "tax_field": Value::Null, "source_id":source, "source_from":"2026-01-01",
        "source_to":"2026-02-28", "target_id": period["id"],
    })).collect());
    let control = &mut snapshot["control"];
    control["late_purchases"] = json!([{
        "id":uuid::Uuid::new_v4(), "number":"HiddenCostFixture", "memo":null, "date":date, "amount":"12.50",
        "source_id":source, "source_from":"2026-01-01","source_to":"2026-02-28","target_id":period["id"]
    }]);
    app.sql(
        "UPDATE vat201_periods SET status='locked', snapshot_json=$2::jsonb WHERE id=$1::uuid",
        &[id_of(&period), &snapshot.to_string()],
    );
    let response = owner.get(&format!("{path}/pdf")).await;
    assert_eq!(response.status(), 200);
    assert_eq!(response.header("content-type"), Some("application/pdf"));
    assert_eq!(
        response.header("content-disposition"),
        Some("attachment; filename=\"vat201-2026-03-01-to-2026-04-30.pdf\"")
    );
    let file = lopdf::Document::load_mem(response.bytes()).unwrap();
    let pages = pdf::pages(response.bytes());
    assert!(pages.len() >= 2, "expected the worksheet to paginate");
    for (_, id) in file.get_pages() {
        let media = file
            .get_object(id)
            .unwrap()
            .as_dict()
            .unwrap()
            .get(b"MediaBox")
            .unwrap()
            .as_array()
            .unwrap();
        assert!((media[2].as_float().unwrap() - 595.276).abs() < 0.3);
        assert!((media[3].as_float().unwrap() - 841.89).abs() < 0.3);
    }
    assert!(pages.iter().all(|page| page.contains("SARS field")));
    let all = pages.join("\n");
    assert!(all.contains("Étoile & <Atelier>"), "{all}");
    assert!(all.contains("VAT included"));
    assert!(all.contains("HiddenCostFixture"));
    assert!(all.contains("VAT as filed"));
    assert!(pages.last().unwrap().contains("Invoices: 47"));
    assert!(pages.last().unwrap().contains("Credit notes: 3"));
    let sale_positions: Vec<_> = (1..=42)
        .map(|i| all.find(&format!("LateSale-{i:02}")).unwrap())
        .collect();
    assert!(sale_positions.windows(2).all(|pair| pair[0] < pair[1]));

    let role = create_role(&owner, "Worksheet reader", &["books.mutate"]).await;
    let clerk = app
        .staff(
            "worksheet-reader@example.com",
            role["slug"].as_str().unwrap(),
        )
        .await;
    let masked = clerk.get(&format!("{path}/pdf")).await;
    assert_eq!(masked.status(), 200);
    let content = pdf::text(masked.bytes());
    assert!(!content.contains("HiddenCostFixture"));
    assert!(
        content.contains("Reconcile these totals before completing your return in SARS eFiling.")
    );
    let csv = clerk.get(&format!("{path}/csv")).await;
    assert_eq!(csv.status(), 200);
    assert_eq!(csv.header("content-type"), Some("text/csv; charset=utf-8"));
    assert_eq!(
        csv.header("content-disposition"),
        Some("attachment; filename=\"vat201-2026-03-01-to-2026-04-30.csv\"")
    );
    assert!(!csv.text().contains("HiddenCostFixture"));
    for (ext, mime) in [
        ("csv", "text/csv; charset=utf-8"),
        ("pdf", "application/pdf"),
    ] {
        let live = clerk
            .get(&format!(
                "/api/v1/reports/vat201/{ext}?from=2026-03-01&to=2026-04-30"
            ))
            .await;
        assert_eq!(live.status(), 200);
        assert_eq!(live.header("content-type"), Some(mime));
        assert_eq!(
            live.header("content-disposition"),
            Some(
                format!("attachment; filename=\"vat201-draft-2026-03-01-to-2026-04-30.{ext}\"")
                    .as_str()
            )
        );
    }
}
