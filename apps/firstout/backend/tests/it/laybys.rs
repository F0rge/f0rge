//! V2-S6 layby tests.

use std::time::Duration;

use actix_web::{http::Method, rt::time};
use diesel::{RunQueryDsl, sql_query, sql_types::Text};
use rust_decimal::Decimal;
use serde_json::{Value, json};

use crate::support::{
    Client, Response, TestApp,
    factories::{
        accounts::balance,
        customers::customer,
        laybys::layby_payload,
        skus::{opening_sku, priced_sku},
        stock::{on_hand, put_on_hand},
        values::{dec, decimal},
    },
};

const LAYBYS: &str = "/api/v1/laybys";

/// The layby journeys start with costed showroom stock. Purchasing and transfer paths
/// have their own integration coverage.
pub(crate) async fn stocked_layby_sku(
    app: &TestApp,
    owner: &Client,
    reference: &str,
    qty: i64,
) -> (String, String) {
    let bedford = app.location_id(owner, "Bedfordview").await;
    let sku = opening_sku(owner, reference, &bedford, qty, "100.00", Some("1000.00")).await;
    (sku["id"].as_str().unwrap().to_owned(), bedford)
}

async fn create_customer(owner: &Client) -> String {
    customer("Layby Customer").create_id(owner).await
}

async fn till_user(app: &TestApp) -> Client {
    app.staff("till-s6-lb@example.com", "till").await
}

fn path_of(layby: &Value, action: &str) -> String {
    format!("{LAYBYS}/{}/{action}", layby["id"].as_str().unwrap())
}

#[actix_web::test]
async fn test_create_hold_stock_decreases_on_hand_and_posts_deposit() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (sku_id, bedford_id) = stocked_layby_sku(&app, &owner, "LB-HOLD", 2).await;
    let customer_id = create_customer(&owner).await;
    let deposits_before = balance(&owner, "2300").await;
    assert_eq!(on_hand(&owner, &sku_id, &bedford_id).await, 2.0);

    let till = till_user(&app).await;
    let body = till
        .post(
            LAYBYS,
            layby_payload(&customer_id, &bedford_id, &sku_id, "500.00"),
        )
        .await
        .expect(201);
    assert_eq!(body["status"], "open");
    assert_eq!(body["amount_paid"], "500.00");
    assert_eq!(body["total_inc_vat"], "1150.00");
    assert_eq!(body["balance"], "650.00");

    assert_eq!(on_hand(&owner, &sku_id, &bedford_id).await, 1.0);
    assert_eq!(
        balance(&owner, "2300").await,
        deposits_before - dec("500.00")
    );
}

#[actix_web::test]
async fn test_payment_to_ready_then_complete() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (sku_id, bedford_id) = stocked_layby_sku(&app, &owner, "LB-COMPLETE", 2).await;
    let customer_id = create_customer(&owner).await;
    let deposits_before = balance(&owner, "2300").await;
    let sales_before = balance(&owner, "4000").await;
    let vat_before = balance(&owner, "2200").await;

    let till = till_user(&app).await;
    let created = till
        .post(
            LAYBYS,
            layby_payload(&customer_id, &bedford_id, &sku_id, "500.00"),
        )
        .await
        .expect(201);
    let paid = till
        .post(
            &path_of(&created, "payments"),
            json!({"amount": "650.00", "tender": "card"}),
        )
        .await
        .expect(201);
    assert_eq!(paid["status"], "ready");
    assert_eq!(paid["amount_paid"], "1150.00");
    assert_eq!(on_hand(&owner, &sku_id, &bedford_id).await, 1.0);

    let body = till
        .post(&path_of(&created, "complete"), Value::Null)
        .await
        .expect(200);
    assert_eq!(body["status"], "completed");
    let invoice_id = body["invoice_id"].as_str().unwrap();
    let events = owner
        .request(Method::GET, "/api/v1/books-events")
        .query(&[("document_type", "invoice"), ("document_id", invoice_id)])
        .send()
        .await
        .json();
    let actions: Vec<&Value> = events
        .as_array()
        .unwrap()
        .iter()
        .map(|row| &row["action"])
        .collect();
    assert_eq!(actions, ["created"]);

    assert_eq!(on_hand(&owner, &sku_id, &bedford_id).await, 1.0);
    assert_eq!(balance(&owner, "2300").await, deposits_before);
    assert_eq!(
        balance(&owner, "4000").await - sales_before,
        dec("-1000.00")
    );
    assert_eq!(balance(&owner, "2200").await - vat_before, dec("-150.00"));
}

#[actix_web::test]
async fn test_no_hold_stock_decrements_on_complete() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (sku_id, bedford_id) = stocked_layby_sku(&app, &owner, "LB-NOHOLD", 2).await;
    let customer_id = create_customer(&owner).await;

    let till = till_user(&app).await;
    let mut payload = layby_payload(&customer_id, &bedford_id, &sku_id, "1150.00");
    payload["hold_stock"] = json!(false);
    let created = till.post(LAYBYS, payload).await.expect(201);
    assert_eq!(created["status"], "ready");
    assert_eq!(on_hand(&owner, &sku_id, &bedford_id).await, 2.0);

    till.post(&path_of(&created, "complete"), Value::Null)
        .await
        .expect(200);
    assert_eq!(on_hand(&owner, &sku_id, &bedford_id).await, 1.0);
}

#[actix_web::test]
async fn test_cancel_held_layby_restores_stock_and_reverses_deposits() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (sku_id, bedford_id) = stocked_layby_sku(&app, &owner, "LB-CANCEL", 2).await;
    let customer_id = create_customer(&owner).await;
    let deposits_before = balance(&owner, "2300").await;

    let till = till_user(&app).await;
    let created = till
        .post(
            LAYBYS,
            layby_payload(&customer_id, &bedford_id, &sku_id, "500.00"),
        )
        .await
        .expect(201);
    let cancelled = till
        .post(&path_of(&created, "cancel"), Value::Null)
        .await
        .expect(200);
    assert_eq!(cancelled["status"], "cancelled");
    assert_eq!(on_hand(&owner, &sku_id, &bedford_id).await, 2.0);
    assert_eq!(balance(&owner, "2300").await, deposits_before);
}

#[actix_web::test]
async fn test_hold_blocked_during_stocktake() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (sku_id, bedford_id) = stocked_layby_sku(&app, &owner, "LB-LOCK", 2).await;
    let customer_id = create_customer(&owner).await;
    owner
        .post("/api/v1/stocktakes", json!({"location_id": bedford_id}))
        .await
        .expect(201);

    let till = till_user(&app).await;
    let created = till
        .post(
            LAYBYS,
            layby_payload(&customer_id, &bedford_id, &sku_id, "500.00"),
        )
        .await;
    assert_eq!(created.status(), 409);
    assert_eq!(created.json()["detail"], "Location is locked for stocktake");
}

#[actix_web::test]
async fn test_deposit_over_total_rejected_and_complete_while_open_conflicts() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (sku_id, bedford_id) = stocked_layby_sku(&app, &owner, "LB-VALID", 2).await;
    let customer_id = create_customer(&owner).await;

    let till = till_user(&app).await;
    let over = till
        .post(
            LAYBYS,
            layby_payload(&customer_id, &bedford_id, &sku_id, "1200.00"),
        )
        .await;
    assert_eq!(over.status(), 400);
    assert_eq!(over.json()["detail"], "Deposit cannot exceed layby total");

    let created = till
        .post(
            LAYBYS,
            layby_payload(&customer_id, &bedford_id, &sku_id, "500.00"),
        )
        .await
        .expect(201);
    let complete = till.post(&path_of(&created, "complete"), Value::Null).await;
    assert_eq!(complete.status(), 409);
    assert_eq!(complete.json()["detail"], "Layby is not ready to complete");
}

/// Waits until `expected` sessions of this test's database queue for a lock.
async fn wait_for_blocked(
    app: &TestApp,
    expected: i64,
    request: &actix_web::rt::task::JoinHandle<Response>,
) {
    let poll = async {
        loop {
            let blocked = app.value(
                "SELECT to_jsonb(count(*)) AS value FROM pg_stat_activity
                 WHERE datname = current_database() AND cardinality(pg_blocking_pids(pid)) > 0",
                &[],
            );
            if blocked.as_i64().unwrap() >= expected {
                return;
            }
            assert!(
                !request.is_finished(),
                "a request finished before the transaction it must wait for committed"
            );
            time::sleep(Duration::from_millis(10)).await;
        }
    };
    time::timeout(Duration::from_secs(10), poll)
        .await
        .expect("no request is waiting for a lock");
}

/// Python keeps the first request's transaction open after its answer, so the second one
/// reaches PostgreSQL before those writes are visible. Here a request commits before it
/// answers, so the test holds the layby's row instead and lets both requests queue behind it:
/// both have started before either has written, and PostgreSQL serves them in order.
#[actix_web::test]
async fn test_concurrent_layby_mutations_post_once() {
    let cases = [
        (
            "payments",
            true,
            "500.00",
            1.0,
            [1150, -1150, 0, 0],
            "Payment would exceed layby total",
        ),
        (
            "complete",
            false,
            "1150.00",
            1.0,
            [1150, 0, -1000, -150],
            "Layby is not ready to complete",
        ),
        (
            "cancel",
            true,
            "500.00",
            2.0,
            [0, 0, 0, 0],
            "Layby cannot be cancelled",
        ),
    ];
    for (action, hold_stock, deposit, left, ledger, error) in cases {
        let app = TestApp::new().await;
        let client = app.owner().await;
        let location_id = app.location_id(&client, "Bedfordview").await;
        let chair = priced_sku(&client, "LB-RACE", "1000").await;
        let sku_id = chair["id"].as_str().unwrap();
        put_on_hand(&app, sku_id, "Bedfordview", "2", "200");
        let customer_id = create_customer(&client).await;
        let mut payload = layby_payload(&customer_id, &location_id, sku_id, deposit);
        payload["hold_stock"] = json!(hold_stock);
        let created = client.post(LAYBYS, payload).await.expect(201);
        let layby_id = created["id"].as_str().unwrap();
        let url = path_of(&created, action);

        let mut holder = app.admin();
        sql_query("BEGIN").execute(&mut holder).unwrap();
        let held = sql_query("SELECT id FROM laybys WHERE id = $1::uuid FOR UPDATE")
            .bind::<Text, _>(layby_id)
            .execute(&mut holder)
            .unwrap();
        assert_eq!(held, 1);

        let send = || {
            let request = client.request(Method::POST, &url);
            let request = match action {
                "payments" => request.json(json!({"amount": "650.00", "tender": "card"})),
                _ => request,
            };
            actix_web::rt::spawn(request.send())
        };
        let first = send();
        wait_for_blocked(&app, 1, &first).await;
        let second = send();
        wait_for_blocked(&app, 2, &second).await;
        sql_query("COMMIT").execute(&mut holder).unwrap();
        let limit = Duration::from_secs(10);
        let first = time::timeout(limit, first).await.unwrap().unwrap();
        let rejected = time::timeout(limit, second).await.unwrap().unwrap();
        first.expect(if action == "payments" { 201 } else { 200 });

        let detail = client.get(&format!("{LAYBYS}/{layby_id}")).await.json();
        let status = match action {
            "payments" => "ready",
            "complete" => "completed",
            _ => "cancelled",
        };
        assert_eq!(detail["status"], status, "{action}");
        let payments: Vec<Decimal> = detail["payments"]
            .as_array()
            .unwrap()
            .iter()
            .map(|payment| decimal(&payment["amount"]))
            .collect();
        let expected = match action {
            "payments" => vec![dec("500"), dec("650")],
            _ => vec![dec(deposit)],
        };
        assert_eq!(payments, expected, "{action}");
        assert_eq!(
            decimal(&detail["amount_paid"]),
            payments.iter().sum::<Decimal>(),
            "{action}"
        );
        let invoices: Vec<Value> = app
            .rows(
                "SELECT id FROM tax_invoices WHERE customer_id = $1::uuid",
                &[&customer_id],
            )
            .into_iter()
            .map(|row| row["id"].clone())
            .collect();
        let expected = match action {
            "complete" => vec![detail["invoice_id"].clone()],
            _ => vec![],
        };
        assert_eq!(invoices, expected, "{action}");
        assert_eq!(
            on_hand(&client, sku_id, &location_id).await,
            left,
            "{action}"
        );
        for (code, expected) in ["1100", "2300", "4000", "2200"].into_iter().zip(ledger) {
            assert_eq!(
                balance(&client, code).await,
                Decimal::from(expected),
                "{action} {code}"
            );
        }
        let status = if action == "payments" { 400 } else { 409 };
        assert_eq!(rejected.expect(status)["detail"], error, "{action}");
    }
}
