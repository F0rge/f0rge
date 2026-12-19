//! Fulfilment checks that are independent of the purchasing, till and storefront HTTP ports.

use actix_web::HttpServer;
use firstout_backend::app;
use serde_json::{Value, json};

use crate::support::{
    OWNER_EMAIL, TestApp,
    factories::{
        fulfilment::accepted_order, ledger::id_of, skus::opening_sku, stock::on_hand_or_zero,
    },
    pdf,
};

#[actix_web::test]
async fn transfer_dispatch_and_receipt_over_loopback() {
    let fixture = TestApp::new().await;
    let owner = fixture.owner().await;
    let source = fixture.location_id(&owner, "Kramerville").await;
    let destination = fixture.location_id(&owner, "Bedfordview").await;
    let sku = opening_sku(
        &owner,
        "LIVE-TRANSFER",
        &source,
        4,
        "125.00",
        Some("345.00"),
    )
    .await;
    let sku_id = id_of(&sku);
    let token = fixture.token_for(OWNER_EMAIL).sign();
    fixture
        .staff("warehouse-transfer-loopback@example.com", "warehouse")
        .await;
    let warehouse = fixture
        .token_for("warehouse-transfer-loopback@example.com")
        .sign();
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
    let missing_staff = client
        .post(format!("{base}/transfers"))
        .json(&payload)
        .send()
        .await
        .unwrap();
    assert_eq!(missing_staff.status(), 401);

    let draft = client
        .post(format!("{base}/transfers"))
        .bearer_auth(&token)
        .json(&payload)
        .send()
        .await
        .unwrap();
    assert_eq!(draft.status(), 201);
    let draft: Value = draft.json().await.unwrap();
    assert_eq!(draft["status"], "draft");
    assert!(draft["lines"][0]["unit_cost_zar"].is_null());
    let endpoint = format!("{base}/transfers/{}", id_of(&draft));
    let dispatched = client
        .post(format!("{endpoint}/dispatch"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert_eq!(dispatched.status(), 200);
    let dispatched: Value = dispatched.json().await.unwrap();
    assert_eq!(dispatched["status"], "in_transit");
    assert_eq!(dispatched["lines"][0]["unit_cost_zar"], "125.0000");
    let line = id_of(&dispatched["lines"][0]);
    assert_eq!(on_hand_or_zero(&owner, sku_id, &source).await, 2.75);
    assert_eq!(on_hand_or_zero(&owner, sku_id, &destination).await, 0.0);
    let masked = client
        .get(&endpoint)
        .bearer_auth(&warehouse)
        .send()
        .await
        .unwrap();
    assert_eq!(masked.status(), 200);
    assert!(masked.json::<Value>().await.unwrap()["lines"][0]["unit_cost_zar"].is_null());

    let wrong = client
        .post(format!("{endpoint}/receive"))
        .bearer_auth(&token)
        .json(&json!({"lines": [{"line_id": line, "qty_received": 1.0}]}))
        .send()
        .await
        .unwrap();
    assert_eq!(wrong.status(), 400);
    assert_eq!(
        wrong.json::<Value>().await.unwrap()["detail"],
        "qty_received must equal qty_dispatched"
    );

    let received = client
        .post(format!("{endpoint}/receive"))
        .bearer_auth(&token)
        .json(&json!({"lines": [{"line_id": line, "qty_received": 1.25}]}))
        .send()
        .await
        .unwrap();
    assert_eq!(received.status(), 200);
    let received: Value = received.json().await.unwrap();
    assert_eq!(received["status"], "received");
    assert_eq!(received["lines"][0]["qty_received"], 1.25);
    assert_eq!(on_hand_or_zero(&owner, sku_id, &destination).await, 1.25);
    let file = client
        .get(format!("{endpoint}/pdf"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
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
    let sku = opening_sku(
        &owner,
        "EVENT-DELIVERY",
        &location,
        3,
        "100.00",
        Some("1000.00"),
    )
    .await;
    let order = accepted_order(
        &owner,
        "Delivery Event Customer",
        json!([{"sku_id": sku["id"], "qty": 1}]),
        json!({"location_id": location, "deposit": {"amount": 575, "tender": "eft"}}),
    )
    .await;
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
          $3::jsonb, 'synthetic-correlation', 'imported',
          1, $1::uuid, id, 'confirmed', 0, now(), now()
        FROM journal_entries WHERE document_id = $2::uuid",
        &[
            id_of(&order),
            payment_id,
            r#"{"fulfillment":{"type":"delivery"}}"#,
        ],
    );
    let mut delivery_input = json!({
        "source_type": "sales_order", "sales_order_id": order["id"], "location_id": location,
        "carton_count": -1,
    });
    owner
        .post("/api/v1/deliveries", delivery_input.clone())
        .await
        .expect(422);
    delivery_input["carton_count"] = json!(2_147_483_648_i64);
    let delivery = owner
        .post("/api/v1/deliveries", delivery_input)
        .await
        .expect(201);
    assert!(delivery["carton_count"].is_null());
    let endpoint = format!("/api/v1/deliveries/{}", id_of(&delivery));
    fixture.sql(
        "ALTER TABLE ops_commerce_fulfillment_events ADD CONSTRAINT fixture_refuses_event CHECK (false)",
        &[],
    );
    let refused = owner
        .post(&format!("{endpoint}/pack"), json!({"carton_count": 2}))
        .await;
    assert_eq!(refused.status(), 500, "{}", refused.text());
    let retained = owner.get(&endpoint).await.expect(200);
    assert_eq!(retained["status"], "draft");
    assert!(retained["carton_count"].is_null());
    assert_eq!(
        fixture.rows(
            "SELECT fulfillment_status, fulfillment_revision FROM ops_commerce_orders",
            &[]
        ),
        [json!({"fulfillment_status": "confirmed", "fulfillment_revision": 0})],
    );

    fixture.sql(
        "ALTER TABLE ops_commerce_fulfillment_events DROP CONSTRAINT fixture_refuses_event",
        &[],
    );
    let packed = owner
        .post(&format!("{endpoint}/pack"), json!({"carton_count": 2}))
        .await
        .expect(200);
    assert_eq!(packed["status"], "packed");
    assert_eq!(packed["carton_count"], 2);
    assert_eq!(
        fixture.rows(
            "SELECT status, revision FROM ops_commerce_fulfillment_events",
            &[]
        ),
        [json!({"status": "ready_for_delivery", "revision": 1})],
    );
}

#[actix_web::test]
async fn reserved_invoice_pick_confirms_stock_cost_and_reservation_together() {
    use firstout_backend::application::{picks, till_invoice_pick};
    use uuid::Uuid;

    use crate::support::factories::{
        customers::retail_customer,
        invoices::issue_invoice,
        values::{dec, decimal},
    };

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let from = app.location_id(&owner, "Kramerville").await;
    let till = app.location_id(&owner, "Bedfordview").await;
    let item = opening_sku(
        &owner,
        "TILL-RESERVED-PICK",
        &from,
        4,
        "125.00",
        Some("345.00"),
    )
    .await;
    let customer = retail_customer(&owner, "Reserved Pick Customer").await;
    let invoice = issue_invoice(
        &owner,
        &customer,
        "2026-01-31",
        json!([{"sku_id": item["id"], "qty": 2, "description": "Reserved Pick Chair"}]),
    )
    .await;
    let parse = |text: &str| Uuid::parse_str(text).unwrap();
    let invoice_id = parse(id_of(&invoice));
    let sku_id = parse(id_of(&item));
    let pick = app.tx(|tx| {
        till_invoice_pick::reserve(tx, invoice_id, parse(&till), &[(sku_id, 2)])?;
        picks::stage_till_invoice_pick(tx, invoice_id, parse(&customer), vec![(sku_id, 2)])
    });
    let reserved = app.state().tx(Some(app.team_id()), |tx| {
        till_invoice_pick::assert_picks_confirmed(
            tx,
            invoice_id,
            invoice["invoice_number"].as_str().unwrap(),
        )
    });
    assert!(
        reserved
            .unwrap_err()
            .to_string()
            .contains("before processing a return")
    );
    assert_eq!(on_hand_or_zero(&owner, id_of(&item), &from).await, 4.0);

    let confirmed = owner
        .post(&format!("/api/v1/picks/{pick}/confirm"), json!({}))
        .await
        .expect(200);
    assert_eq!(confirmed["status"], "confirmed");
    assert_eq!(on_hand_or_zero(&owner, id_of(&item), &from).await, 2.0);
    app.tx(|tx| till_invoice_pick::assert_picks_confirmed(tx, invoice_id, "fixture invoice"));
    assert_eq!(
        app.value(
            "SELECT to_jsonb(count(*)) AS value FROM stock_reservations
         WHERE holder_kind = 'invoice' AND holder_id = $1::uuid",
            &[id_of(&invoice)]
        ),
        0
    );
    assert_eq!(decimal(&app.value(
        "SELECT to_jsonb(unit_cost_zar::text) AS value FROM invoice_lines WHERE invoice_id = $1::uuid",
        &[id_of(&invoice)],
    )), dec("125.00"));
    let postings = app.rows(
        "SELECT a.code, j.debit_zar::text AS debit, j.credit_zar::text AS credit
         FROM journal_entries e JOIN journal_lines j ON j.entry_id = e.id JOIN accounts a ON a.id = j.account_id
         WHERE e.document_id = $1::uuid AND e.memo LIKE 'COGS for till pick%' ORDER BY a.code",
        &[id_of(&invoice)],
    );
    assert_eq!(postings.len(), 2);
    assert_eq!(postings[0]["code"], "1300");
    assert_eq!(decimal(&postings[0]["credit"]), dec("250.00"));
    assert_eq!(postings[1]["code"], "5000");
    assert_eq!(decimal(&postings[1]["debit"]), dec("250.00"));
}

#[actix_web::test]
async fn invoice_and_layby_picks_expand_the_bom_rows_already_read() {
    use std::time::Duration;

    use crate::support::factories::{
        concurrency::RowLock,
        customers::retail_customer,
        laybys::layby_payload,
        skus::{priced_sku, put_bom},
    };

    for source in ["invoice", "layby"] {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let warehouse = app.location_id(&owner, "Kramerville").await;
        let component = opening_sku(
            &owner,
            "RACE-COMPONENT",
            &warehouse,
            6,
            "50.00",
            Some("100.00"),
        )
        .await;
        let kit = priced_sku(&owner, "RACE-KIT", "500.00").await;
        put_bom(&owner, id_of(&kit), &[(id_of(&component), 3)]).await;
        let customer = retail_customer(&owner, "BOM Snapshot Customer").await;
        let document = if source == "invoice" {
            owner
                .post(
                    "/api/v1/invoices",
                    json!({
                        "customer_id": customer,
                        "issue_date": "2026-09-01",
                        "payment": {"tender": "cash", "paid_on": "2026-09-01"},
                        "lines": [{"sku_id": kit["id"], "qty": 1, "description": "Snapshot kit"}],
                    }),
                )
                .await
                .expect(201)
        } else {
            let mut input = layby_payload(&customer, &warehouse, id_of(&kit), "100.00");
            input["hold_stock"] = json!(false);
            owner.post("/api/v1/laybys", input).await.expect(201)
        };
        let mut pick_input = json!({});
        pick_input[format!("{source}_id")] = document["id"].clone();

        // The restricted reader pauses while evaluating the row it found. The admin
        // edits only this disposable database and commits before that SELECT returns.
        app.sql(
            "CREATE FUNCTION fixture_wait_for_bom_edit() RETURNS boolean VOLATILE
             LANGUAGE plpgsql AS $$
             BEGIN
                 PERFORM pg_advisory_xact_lock(607119::bigint);
                 RETURN true;
             END;
             $$",
            &[],
        );
        app.sql(
            "CREATE POLICY fixture_bom_read_barrier ON sku_bom_lines AS RESTRICTIVE
             FOR SELECT USING (fixture_wait_for_bom_edit())",
            &[],
        );
        let mut edit =
            RowLock::hold_as_written(&app, "SELECT pg_advisory_xact_lock($1::bigint)", "607119");
        let (reader, request) = (owner.clone(), pick_input.clone());
        let creating =
            actix_web::rt::spawn(async move { reader.post("/api/v1/picks", request).await });
        edit.wait_for_waiting(1).await;
        assert_eq!(
            app.value(
                "SELECT to_jsonb(count(*)) AS value FROM pg_stat_activity
                 WHERE datname = current_database() AND wait_event = 'advisory'
                   AND query LIKE '%sku_bom_lines%'",
                &[],
            ),
            1,
            "{source}: the first recipe SELECT must have found a row",
        );
        edit.change(
            "DELETE FROM sku_bom_lines WHERE parent_sku_id = $1::uuid",
            id_of(&kit),
        );
        edit.release();

        let pick = actix_web::rt::time::timeout(Duration::from_secs(10), creating)
            .await
            .expect("pick request timed out")
            .unwrap()
            .expect(201);
        assert_eq!(pick["kit_sku_id"], kit["id"], "{source}");
        let saved = owner
            .get(&format!("/api/v1/picks/{}", id_of(&pick)))
            .await
            .expect(200);
        assert_eq!(saved["lines"].as_array().unwrap().len(), 1, "{source}");
        assert_eq!(saved["lines"][0]["sku_id"], component["id"]);
        assert_eq!(saved["lines"][0]["qty_needed"], 3);

        let later = owner.post("/api/v1/picks", pick_input).await.expect(400);
        assert_eq!(later["detail"], "Document has no kit lines");
        assert_eq!(
            app.value("SELECT to_jsonb(count(*)) AS value FROM picks", &[]),
            1,
            "{source}: the later request must leave no pick",
        );
    }
}
