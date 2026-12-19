//! Fulfilment checks that are independent of the purchasing, till and storefront HTTP ports.

use actix_web::HttpServer;
use firstout_backend::app;
use serde_json::{Value, json};

use crate::support::{
    OWNER_EMAIL, TestApp,
    factories::{fulfilment::accepted_order, ledger::id_of, skus::opening_sku},
    pdf,
};

#[actix_web::test]
async fn transfer_dispatch_and_receipt_over_loopback() {
    let fixture = TestApp::new().await;
    let owner = fixture.owner().await;
    let source = fixture.location_id(&owner, "Kramerville").await;
    let destination = fixture.location_id(&owner, "Bedfordview").await;
    let sku = opening_sku(&owner, "LIVE-TRANSFER", &source, 4, "125.00", Some("345.00")).await;
    let token = fixture.token_for(OWNER_EMAIL).sign();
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
        .no_proxy()
        .default_headers(reqwest::header::HeaderMap::from_iter([(
            reqwest::header::HOST,
            reqwest::header::HeaderValue::from_static("test"),
        )]))
        .build()
        .unwrap();
    let payload = json!({
        "from_location_id": source, "to_location_id": destination,
        "lines": [{"sku_id": sku["id"], "qty": "1.25"}],
    });
    let missing_staff = client.post(format!("{base}/transfers")).json(&payload).send().await.unwrap();
    assert_eq!(missing_staff.status(), 401);

    let draft = client.post(format!("{base}/transfers")).bearer_auth(&token).json(&payload).send().await.unwrap();
    assert_eq!(draft.status(), 201);
    let draft: Value = draft.json().await.unwrap();
    assert_eq!(draft["status"], "draft");
    assert!(draft["lines"][0]["unit_cost_zar"].is_null());
    let endpoint = format!("{base}/transfers/{}", id_of(&draft));
    let dispatched = client.post(format!("{endpoint}/dispatch")).bearer_auth(&token).send().await.unwrap();
    assert_eq!(dispatched.status(), 200);
    let dispatched: Value = dispatched.json().await.unwrap();
    assert_eq!(dispatched["status"], "in_transit");
    assert_eq!(dispatched["lines"][0]["unit_cost_zar"], "125.0000");
    let line = id_of(&dispatched["lines"][0]);

    let wrong = client.post(format!("{endpoint}/receive")).bearer_auth(&token)
        .json(&json!({"lines": [{"line_id": line, "qty_received": 1.0}]})).send().await.unwrap();
    assert_eq!(wrong.status(), 400);
    assert_eq!(wrong.json::<Value>().await.unwrap()["detail"], "qty_received must equal qty_dispatched");

    let received = client.post(format!("{endpoint}/receive")).bearer_auth(&token)
        .json(&json!({"lines": [{"line_id": line, "qty_received": 1.25}]})).send().await.unwrap();
    assert_eq!(received.status(), 200);
    let received: Value = received.json().await.unwrap();
    assert_eq!(received["status"], "received");
    assert_eq!(received["lines"][0]["qty_received"], 1.25);
    let file = client.get(format!("{endpoint}/pdf")).bearer_auth(&token).send().await.unwrap();
    assert_eq!(file.status(), 200);
    assert_eq!(file.headers()["content-type"], "application/pdf");
    assert!(pdf::text(&file.bytes().await.unwrap()).contains("LIVE-TRANSFER"));
    handle.stop(false).await;
}

#[actix_web::test]
async fn delivery_transition_rolls_back_if_its_storefront_event_cannot_be_saved() {
    let fixture = TestApp::new().await;
    let owner = fixture.owner().await;
    let location = fixture.location_id(&owner, "Kramerville").await;
    let sku = opening_sku(&owner, "EVENT-DELIVERY", &location, 3, "100.00", Some("1000.00")).await;
    let order = accepted_order(
        &owner, "Delivery Event Customer", json!([{"sku_id": sku["id"], "qty": 1}]),
        json!({"location_id": location, "deposit": {"amount": 575, "tender": "eft"}}),
    ).await;
    let payment_id = id_of(&order["payments"][0]);
    fixture.sql(
        "INSERT INTO ops_commerce_orders (
            id, company_id, channel, external_order_id, external_payment_id, gateway_provider,
            gateway_reference, currency_code, captured_amount_minor, payload_sha256, payload,
            correlation_id, status, attempt_count, sales_order_id, payment_journal_id,
            fulfillment_status, fulfillment_revision, created_at, updated_at
        )
        SELECT gen_random_uuid(), team_id, 'storefront', 'synthetic-order', 'synthetic-capture',
          'synthetic', 'synthetic-ref', 'ZAR', 57500, repeat('a', 64),
          '{"fulfillment":{"type":"delivery"}}', 'synthetic-correlation', 'imported',
          1, $1::uuid, id, 'confirmed', 0, now(), now()
        FROM journal_entries WHERE document_id = $2::uuid",
        &[id_of(&order), payment_id],
    );
    let delivery = owner.post("/api/v1/deliveries", json!({
        "source_type": "sales_order", "sales_order_id": order["id"], "location_id": location
    })).await.expect(201);
    let endpoint = format!("/api/v1/deliveries/{}", id_of(&delivery));
    fixture.sql(
        "ALTER TABLE ops_commerce_fulfillment_events ADD CONSTRAINT fixture_refuses_event CHECK (false)",
        &[],
    );
    let refused = owner.post(&format!("{endpoint}/pack"), json!({"carton_count": 2})).await;
    assert_eq!(refused.status(), 500, "{}", refused.text());
    let retained = owner.get(&endpoint).await.expect(200);
    assert_eq!(retained["status"], "draft");
    assert!(retained["carton_count"].is_null());
    assert_eq!(
        fixture.rows("SELECT fulfillment_status, fulfillment_revision FROM ops_commerce_orders", &[]),
        [json!({"fulfillment_status": "confirmed", "fulfillment_revision": 0})],
    );

    fixture.sql("ALTER TABLE ops_commerce_fulfillment_events DROP CONSTRAINT fixture_refuses_event", &[]);
    let packed = owner.post(&format!("{endpoint}/pack"), json!({"carton_count": 2})).await.expect(200);
    assert_eq!(packed["status"], "packed");
    assert_eq!(packed["carton_count"], 2);
    assert_eq!(
        fixture.rows("SELECT status, revision FROM ops_commerce_fulfillment_events", &[]),
        [json!({"status": "ready_for_delivery", "revision": 1})],
    );
}
