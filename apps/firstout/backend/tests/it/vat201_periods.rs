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
