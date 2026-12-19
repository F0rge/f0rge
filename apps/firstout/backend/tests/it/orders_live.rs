//! Exercises quote acceptance and its rollback through a loopback HTTP listener.

use actix_web::HttpServer;
use firstout_backend::app;
use serde_json::{Value, json};

use crate::support::{
    OWNER_EMAIL, TestApp,
    factories::{
        customers::retail_customer,
        skus::opening_sku,
        values::{dec, decimal},
    },
    pdf,
};

fn local_listener(fixture: &TestApp) -> (String, reqwest::Client, actix_web::dev::ServerHandle) {
    let state = fixture.state().clone();
    let server = HttpServer::new(move || app::create(state.clone()))
        .workers(1)
        .bind(("127.0.0.1", 0))
        .unwrap();
    let base = format!("http://{}/api/v1", server.addrs()[0]);
    let server = server.run();
    let handle = server.handle();
    actix_web::rt::spawn(server);
    let client = reqwest::Client::builder()
        .default_headers(reqwest::header::HeaderMap::from_iter([(
            reqwest::header::HOST,
            reqwest::header::HeaderValue::from_static("test"),
        )]))
        .build()
        .unwrap();

    (base, client, handle)
}

#[actix_web::test]
async fn quote_acceptance_over_http_posts_one_deposit_and_one_stock_hold() {
    let fixture = TestApp::new().await;
    let owner = fixture.owner().await;
    let customer = retail_customer(&owner, "Loopback Customer").await;
    let location = fixture.location_id(&owner, "Kramerville").await;
    let sku = opening_sku(
        &owner,
        "LIVE-ORDER",
        &location,
        2,
        "100.00",
        Some("1000.00"),
    )
    .await;
    let token = fixture.token_for(OWNER_EMAIL).sign();
    let (base, client, handle) = local_listener(&fixture);

    let quote = client
        .post(format!("{base}/quotes"))
        .bearer_auth(&token)
        .json(&json!({"customer_id": customer, "lines": [{"sku_id": sku["id"], "qty": 1}]}))
        .send()
        .await
        .unwrap();
    let status = quote.status();
    let quote: Value = quote.json().await.unwrap();
    assert_eq!(status, 201, "{quote}");
    let quote_id = quote["id"].as_str().unwrap();

    let printed = client
        .get(format!("{base}/quotes/{quote_id}/pdf"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert_eq!(printed.status(), 200);
    assert_eq!(printed.headers()["content-type"], "application/pdf");
    assert!(pdf::text(&printed.bytes().await.unwrap()).contains("Loopback Customer"));

    let template = owner
        .get("/api/v1/settings/document-template")
        .await
        .expect(200);
    let sample = client
        .post(format!("{base}/settings/document-template/preview"))
        .bearer_auth(&token)
        .json(&json!({"template": template["template"], "kind": "quote", "sample_id": quote_id}))
        .send()
        .await
        .unwrap();
    assert_eq!(sample.status(), 200);
    let sample = pdf::text(&sample.bytes().await.unwrap());
    assert!(sample.contains("Loopback Customer"));
    assert!(sample.contains(quote["quote_number"].as_str().unwrap()));

    let accept = format!("{base}/quotes/{quote_id}/accept");
    let refused = client
        .post(&accept)
        .bearer_auth(&token)
        .json(&json!({
            "location_id": location, "hold_stock": true,
            "deposit": {"amount": "1150.01", "tender": "eft"}
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(refused.status(), 400);
    assert_eq!(
        refused.json::<Value>().await.unwrap()["detail"],
        "Deposit cannot exceed remaining balance"
    );
    assert_eq!(
        fixture.value(
            "SELECT to_jsonb(count(*)) AS value FROM sales_orders WHERE quote_id = $1::uuid",
            &[quote_id],
        ),
        0
    );
    assert_eq!(
        fixture.value(
            "SELECT to_jsonb(status) AS value FROM quotes WHERE id = $1::uuid",
            &[quote_id],
        ),
        "draft"
    );

    let accepted = client
        .post(&accept)
        .bearer_auth(&token)
        .json(&json!({
            "location_id": location, "hold_stock": true,
            "deposit": {"amount": "575", "tender": "eft"}
        }))
        .send()
        .await
        .unwrap();
    let status = accepted.status();
    let order: Value = accepted.json().await.unwrap();
    assert_eq!(status, 200, "{order}");
    handle.stop(false).await;
    assert_eq!(order["quote_id"], quote_id);
    assert_eq!(order["so_number"], "SO-0001");
    assert_eq!(order["lines"][0]["held_qty"], 1);
    assert_eq!(decimal(&order["balance"]), dec("575"));
    let payment_id = order["payments"][0]["id"].as_str().unwrap();
    let postings = fixture.rows(
        "SELECT a.code, j.debit_zar::text AS debit, j.credit_zar::text AS credit
         FROM journal_entries e JOIN journal_lines j ON j.entry_id = e.id
         JOIN accounts a ON a.id = j.account_id
         WHERE e.document_id = $1::uuid ORDER BY a.code",
        &[payment_id],
    );
    assert_eq!(postings.len(), 2);
    assert_eq!(postings[0]["code"], "1100");
    assert_eq!(decimal(&postings[0]["debit"]), dec("575"));
    assert_eq!(postings[1]["code"], "2300");
    assert_eq!(decimal(&postings[1]["credit"]), dec("575"));
}

#[actix_web::test]
async fn layby_over_http_renders_refuses_and_completes_after_the_final_payment() {
    use crate::support::factories::{accounts::balance, laybys::layby_payload, stock::on_hand};

    let fixture = TestApp::new().await;
    let owner = fixture.owner().await;
    let customer = retail_customer(&owner, "Loopback Layby Customer").await;
    let (sku, location) = super::laybys::stocked_layby_sku(&fixture, &owner, "LIVE-LAYBY", 2).await;
    let token = fixture.token_for(OWNER_EMAIL).sign();
    let (base, client, handle) = local_listener(&fixture);
    let initial_deposits = balance(&owner, "2300").await;

    let request = layby_payload(&customer, &location, &sku, "500.00");
    let created = client
        .post(format!("{base}/laybys"))
        .bearer_auth(&token)
        .json(&request)
        .send()
        .await
        .unwrap();
    let created_status = created.status();
    let created: Value = created.json().await.unwrap();
    assert_eq!(created_status, 201, "{created}");
    assert_eq!(created["amount_paid"], "500.00");
    let path = format!("{base}/laybys/{}", created["id"].as_str().unwrap());

    let printed = client
        .get(format!("{path}/pdf"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert_eq!(printed.status(), 200);
    assert_eq!(printed.headers()["content-type"], "application/pdf");
    let words = pdf::text(&printed.bytes().await.unwrap());
    assert!(words.contains("Loopback Layby Customer"));
    assert!(words.contains("Balance: 650.00"));

    let refused = client
        .post(format!("{path}/complete"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert_eq!(refused.status(), 409);
    assert_eq!(
        refused.json::<Value>().await.unwrap()["detail"],
        "Layby is not ready to complete"
    );

    let paid = client
        .post(format!("{path}/payments"))
        .bearer_auth(&token)
        .json(&json!({"amount":"650","tender":"card"}))
        .send()
        .await
        .unwrap();
    assert_eq!(paid.status(), 201);
    assert_eq!(paid.json::<Value>().await.unwrap()["status"], "ready");
    let completed = client
        .post(format!("{path}/complete"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert_eq!(completed.status(), 200);
    let completed: Value = completed.json().await.unwrap();
    assert_eq!(completed["status"], "completed");

    let again = client
        .post(format!("{base}/laybys"))
        .bearer_auth(&token)
        .json(&request)
        .send()
        .await
        .unwrap();
    assert_eq!(again.status(), 201);
    let again: Value = again.json().await.unwrap();
    let cancelled = client
        .post(format!(
            "{base}/laybys/{}/cancel",
            again["id"].as_str().unwrap()
        ))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert_eq!(cancelled.status(), 200);
    assert_eq!(
        cancelled.json::<Value>().await.unwrap()["status"],
        "cancelled"
    );
    handle.stop(false).await;

    let invoice = owner
        .get(&format!(
            "/api/v1/invoices/{}",
            completed["invoice_id"].as_str().unwrap()
        ))
        .await
        .expect(200);
    assert_eq!(decimal(&invoice["amount_paid"]), dec("1150.00"));
    assert_eq!(decimal(&invoice["total_inc_vat"]), dec("1150.00"));
    assert_eq!(on_hand(&owner, &sku, &location).await, 1.0);
    assert_eq!(balance(&owner, "2300").await, initial_deposits);
}
