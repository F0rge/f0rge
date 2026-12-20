//! Write and response boundaries on disposable PostgreSQL.

use actix_web::rt;
use diesel::connection::SimpleConnection;
use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{
        accounts::balance,
        concurrency::RowLock,
        customers::retail_customer,
        laybys::layby_payload,
        skus::opening_sku,
        stock::on_hand,
        storefront::paid_order,
        values::{dec, decimal, text},
    },
};

struct Sale {
    customer: String,
    sku: String,
    location: String,
}

impl Sale {
    async fn new(app: &TestApp, owner: &Client, location: &str, price: &str) -> Self {
        let location = app.location_id(owner, location).await;
        let sku = opening_sku(owner, "ORDER-BOUNDARY", &location, 2, "100.00", Some(price)).await;
        Self {
            customer: retail_customer(owner, "Order Boundary Customer").await,
            sku: text(&sku["id"]).to_owned(),
            location,
        }
    }

    fn quote(&self) -> Value {
        json!({"customer_id": self.customer, "lines": [{"sku_id": self.sku, "qty": 1}]})
    }

    async fn create_quote(&self, owner: &Client) -> String {
        let quote = owner.post("/api/v1/quotes", self.quote()).await.expect(201);
        format!("/api/v1/quotes/{}", text(&quote["id"]))
    }

    fn accept(&self) -> Value {
        json!({
            "location_id": self.location, "hold_stock": true,
            "deposit": {"amount": "575.00", "tender": "eft"}
        })
    }

    async fn create_layby(&self, owner: &Client) -> Value {
        owner
            .post(
                "/api/v1/laybys",
                layby_payload(&self.customer, &self.location, &self.sku, "500.00"),
            )
            .await
            .expect(201)
    }

    async fn stock(&self, owner: &Client) -> f64 {
        on_hand(owner, &self.sku, &self.location).await
    }
}

fn install(app: &TestApp, sql: &str) {
    app.admin().batch_execute(sql).unwrap();
}

#[actix_web::test]
async fn failed_quote_reload_keeps_a_new_quote_and_its_lines() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sale = Sale::new(&app, &owner, "Kramerville", "1000.00").await;
    install(
        &app,
        "
        CREATE FUNCTION test_fail_quote_reload() RETURNS trigger LANGUAGE plpgsql
        SECURITY DEFINER SET search_path = pg_catalog, public AS $$
        BEGIN REVOKE SELECT ON public.quote_lines FROM fo_test_app; RETURN NEW; END $$;
        CREATE TRIGGER test_fail_quote_reload AFTER INSERT ON quote_lines
        FOR EACH ROW EXECUTE FUNCTION test_fail_quote_reload();
    ",
    );
    assert_eq!(
        owner.post("/api/v1/quotes", sale.quote()).await.status(),
        500
    );
    app.sql("GRANT SELECT ON quote_lines TO fo_test_app", &[]);
    let quotes = owner.get("/api/v1/quotes").await.expect(200);
    assert_eq!(quotes["total"], 1);
    let id = text(&quotes["items"][0]["id"]);
    let quote = owner.get(&format!("/api/v1/quotes/{id}")).await.expect(200);
    assert_eq!(quote["lines"][0]["sku_id"], sale.sku);
    assert_eq!(quote["total_inc_vat"], "1150.00");
}

#[actix_web::test]
async fn failed_acceptance_reload_keeps_the_order_deposit_and_stock_hold() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sale = Sale::new(&app, &owner, "Kramerville", "1000.00").await;
    let quote = sale.create_quote(&owner).await;
    install(
        &app,
        "
        CREATE FUNCTION test_fail_order_reload() RETURNS trigger LANGUAGE plpgsql
        SECURITY DEFINER SET search_path = pg_catalog, public AS $$
        BEGIN REVOKE SELECT ON public.sales_order_payments FROM fo_test_app; RETURN NEW; END $$;
        CREATE TRIGGER test_fail_order_reload AFTER UPDATE OF amount_paid ON sales_orders
        FOR EACH ROW EXECUTE FUNCTION test_fail_order_reload();
    ",
    );
    let bank = balance(&owner, "1100").await;
    let deposits = balance(&owner, "2300").await;
    assert_eq!(
        owner
            .post(&format!("{quote}/accept"), sale.accept())
            .await
            .status(),
        500
    );
    app.sql("GRANT SELECT ON sales_order_payments TO fo_test_app", &[]);
    let quote = owner.get(&quote).await.expect(200);
    assert_eq!(quote["status"], "accepted");
    let id = text(&quote["sales_order_id"]);
    let order = owner.get(&format!("/api/v1/orders/{id}")).await.expect(200);
    assert_eq!(order["status"], "open");
    assert_eq!(order["payments"].as_array().unwrap().len(), 1);
    assert_eq!(order["payments"][0]["amount"], "575.00");
    assert_eq!(sale.stock(&owner).await, 1.0);
    assert_eq!(balance(&owner, "1100").await - bank, dec("575.00"));
    assert_eq!(balance(&owner, "2300").await - deposits, dec("-575.00"));
}

#[actix_web::test]
async fn deferred_acceptance_failure_rolls_back_the_quote_order_deposit_and_hold() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sale = Sale::new(&app, &owner, "Kramerville", "1000.00").await;
    let quote = sale.create_quote(&owner).await;
    install(
        &app,
        "
        CREATE FUNCTION test_refuse_order_deposit() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN RAISE EXCEPTION 'synthetic deferred deposit failure'; END $$;
        CREATE CONSTRAINT TRIGGER test_refuse_order_deposit AFTER INSERT ON sales_order_payments
        DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION test_refuse_order_deposit();
    ",
    );
    let deposits = balance(&owner, "2300").await;
    assert_eq!(
        owner
            .post(&format!("{quote}/accept"), sale.accept())
            .await
            .status(),
        500
    );
    assert_eq!(owner.get(&quote).await.expect(200)["status"], "draft");
    assert_eq!(owner.get("/api/v1/orders").await.expect(200)["total"], 0);
    assert_eq!(sale.stock(&owner).await, 2.0);
    assert_eq!(balance(&owner, "2300").await, deposits);
}

#[actix_web::test]
async fn order_payment_post_projects_the_prior_collection_and_updated_totals() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sale = Sale::new(&app, &owner, "Kramerville", "1000.00").await;
    let path = open_without_deposit(&owner, &sale).await;
    let deposits = balance(&owner, "2300").await;

    let mut previous = json!([]);
    for (day, amount, paid, due) in [
        ("2026-10-12T10:00:00Z", "300", "300", "850"),
        ("2026-10-13T10:00:00Z", "400", "700", "450"),
    ] {
        app.fakes().clock.freeze(day);
        let response = owner
            .post(
                &format!("{path}/payments"),
                json!({"amount": amount, "tender": "eft"}),
            )
            .await
            .expect(201);
        assert_eq!(response["payments"], previous);
        assert_eq!(response["status"], "open");
        assert_eq!(decimal(&response["amount_paid"]), dec(paid));
        assert_eq!(decimal(&response["balance"]), dec(due));
        let current = owner.get(&path).await.expect(200);
        assert_eq!(decimal(&current["amount_paid"]), dec(paid));
        assert_eq!(decimal(&current["balance"]), dec(due));
        let payments = current["payments"].as_array().unwrap();
        let before = previous.as_array().unwrap();
        assert_eq!(payments.len(), before.len() + 1);
        assert_eq!(&payments[..before.len()], before);
        let new = payments.last().unwrap();
        assert_eq!(decimal(&new["amount"]), dec(amount));
        assert_eq!(new["tender"], "eft");
        assert_eq!(new["paid_on"], &day[..10]);
        assert_payment_journal(&app, new);
        assert_eq!(balance(&owner, "2300").await - deposits, -dec(paid));
        previous = current["payments"].clone();
    }
}

async fn open_without_deposit(owner: &Client, sale: &Sale) -> String {
    let quote = sale.create_quote(owner).await;
    let opened = owner
        .post(
            &format!("{quote}/accept"),
            json!({"location_id": sale.location}),
        )
        .await
        .expect(200);
    format!("/api/v1/orders/{}", text(&opened["id"]))
}

fn assert_payment_journal(app: &TestApp, payment: &Value) {
    assert_eq!(
        app.value(
            "SELECT to_jsonb(count(*)) AS value FROM journal_entries WHERE document_id = $1::uuid",
            &[text(&payment["id"])],
        ),
        1,
    );
}

#[actix_web::test]
async fn final_layby_payment_post_keeps_the_prior_collection_and_updates_ready_totals() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sale = Sale::new(&app, &owner, "Bedfordview", "1000.00").await;
    let layby = sale.create_layby(&owner).await;
    let path = format!("/api/v1/laybys/{}", text(&layby["id"]));
    let previous = owner.get(&path).await.expect(200);
    assert_eq!(layby["payments"], previous["payments"]);
    let deposits = balance(&owner, "2300").await;
    app.fakes().clock.freeze("2026-10-15T10:00:00Z");
    let response = owner
        .post(
            &format!("{path}/payments"),
            json!({"amount":"650","tender":"card"}),
        )
        .await
        .expect(201);
    assert_eq!(response["status"], "ready");
    assert_eq!(response["payments"], previous["payments"]);
    assert_eq!(decimal(&response["amount_paid"]), dec("1150"));
    assert_eq!(decimal(&response["balance"]), dec("0"));
    let fresh = owner.get(&path).await.expect(200);
    let payments = fresh["payments"].as_array().unwrap();
    assert_eq!(payments.len(), 2);
    assert!(payments.contains(&previous["payments"][0]));
    let deposit = payments
        .iter()
        .find(|payment| payment["tender"] == "card")
        .unwrap();
    assert_eq!(decimal(&deposit["amount"]), dec("650"));
    assert_payment_journal(&app, deposit);
    assert_eq!(fresh["status"], "ready");
    assert_eq!(fresh["amount_paid"], response["amount_paid"]);
    assert_eq!(fresh["balance"], response["balance"]);
    assert_eq!(balance(&owner, "2300").await - deposits, dec("-650"));
    assert_eq!(sale.stock(&owner).await, 1.0);
}

#[actix_web::test]
async fn order_payment_response_failure_keeps_the_posted_deposit() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sale = Sale::new(&app, &owner, "Kramerville", "1000.00").await;
    let path = open_without_deposit(&owner, &sale).await;
    let deposits = balance(&owner, "2300").await;
    install(
        &app,
        "
        CREATE FUNCTION test_fail_sales_payment_reload() RETURNS trigger LANGUAGE plpgsql
        SECURITY DEFINER SET search_path = pg_catalog, public AS $$
        BEGIN REVOKE SELECT ON public.sales_order_payments FROM fo_test_app; RETURN NEW; END $$;
        CREATE TRIGGER test_fail_sales_payment_reload AFTER UPDATE OF amount_paid ON sales_orders
        FOR EACH ROW EXECUTE FUNCTION test_fail_sales_payment_reload();
    ",
    );
    assert_eq!(
        owner
            .post(
                &format!("{path}/payments"),
                json!({"amount":"300","tender":"cash"})
            )
            .await
            .status(),
        500,
    );
    app.sql("GRANT SELECT ON sales_order_payments TO fo_test_app", &[]);
    let fresh = owner.get(&path).await.expect(200);
    assert_eq!(fresh["status"], "open");
    assert_eq!(decimal(&fresh["amount_paid"]), dec("300"));
    assert_eq!(decimal(&fresh["balance"]), dec("850"));
    assert_eq!(fresh["payments"].as_array().unwrap().len(), 1);
    assert_eq!(decimal(&fresh["payments"][0]["amount"]), dec("300"));
    assert_payment_journal(&app, &fresh["payments"][0]);
    assert_eq!(balance(&owner, "2300").await - deposits, dec("-300"));
}

#[actix_web::test]
async fn concurrent_order_payments_project_the_collection_seen_under_the_order_lock() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sale = Sale::new(&app, &owner, "Kramerville", "1000.00").await;
    let path = open_without_deposit(&owner, &sale).await;
    let deposits = balance(&owner, "2300").await;
    let mut lock = RowLock::hold(
        &app,
        "SELECT id FROM sales_orders WHERE id = $1::uuid",
        path.rsplit('/').next().unwrap(),
    );
    let send = |amount: &'static str| {
        let owner = owner.clone();
        let path = format!("{path}/payments");
        rt::spawn(async move {
            owner
                .post(&path, json!({"amount": amount, "tender":"eft"}))
                .await
        })
    };
    let first = send("300");
    lock.wait_for_waiting(1).await;
    let second = send("400");
    lock.wait_for_waiting(2).await;
    lock.release();
    let first = first.await.unwrap().expect(201);
    let second = second.await.unwrap().expect(201);
    assert_eq!(first["payments"], json!([]));
    assert_eq!(decimal(&first["amount_paid"]), dec("300"));
    assert_eq!(decimal(&first["balance"]), dec("850"));
    assert_eq!(second["payments"].as_array().unwrap().len(), 1);
    assert_eq!(decimal(&second["payments"][0]["amount"]), dec("300"));
    assert_eq!(decimal(&second["amount_paid"]), dec("700"));
    assert_eq!(decimal(&second["balance"]), dec("450"));
    let fresh = owner.get(&path).await.expect(200);
    let payments = fresh["payments"].as_array().unwrap();
    assert_eq!(payments.len(), 2);
    assert!(payments.contains(&second["payments"][0]));
    for payment in payments {
        assert_payment_journal(&app, payment);
    }
    assert_eq!(balance(&owner, "2300").await - deposits, dec("-700"));
}

#[actix_web::test]
async fn failed_layby_payment_reload_keeps_the_final_payment_and_ready_status() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sale = Sale::new(&app, &owner, "Bedfordview", "1000.00").await;
    let layby = sale.create_layby(&owner).await;
    let path = format!("/api/v1/laybys/{}", text(&layby["id"]));
    install(
        &app,
        "
        CREATE FUNCTION test_fail_layby_reload() RETURNS trigger LANGUAGE plpgsql
        SECURITY DEFINER SET search_path = pg_catalog, public AS $$
        BEGIN REVOKE SELECT ON public.layby_payments FROM fo_test_app; RETURN NEW; END $$;
        CREATE TRIGGER test_fail_layby_reload AFTER UPDATE OF amount_paid ON laybys
        FOR EACH ROW EXECUTE FUNCTION test_fail_layby_reload();
    ",
    );
    let deposits = balance(&owner, "2300").await;
    assert_eq!(
        owner
            .post(
                &format!("{path}/payments"),
                json!({"amount":"650","tender":"card"})
            )
            .await
            .status(),
        500
    );
    app.sql("GRANT SELECT ON layby_payments TO fo_test_app", &[]);
    let layby = owner.get(&path).await.expect(200);
    assert_eq!(layby["status"], "ready");
    assert_eq!(layby["amount_paid"], "1150.00");
    assert_eq!(layby["payments"].as_array().unwrap().len(), 2);
    assert_eq!(balance(&owner, "2300").await - deposits, dec("-650.00"));
    assert_eq!(sale.stock(&owner).await, 1.0);
}

#[actix_web::test]
async fn failed_remainder_reload_keeps_invoice_ledger_and_remaining_withdrawal() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sale = Sale::new(&app, &owner, "Kramerville", "1000.00").await;
    let quote = sale.create_quote(&owner).await;
    let mut acceptance = sale.accept();
    acceptance["hold_stock"] = json!(false);
    let order = owner
        .post(&format!("{quote}/accept"), acceptance)
        .await
        .expect(200);
    let path = format!("/api/v1/orders/{}", text(&order["id"]));
    install(
        &app,
        "
        CREATE FUNCTION test_fail_invoiced_reload() RETURNS trigger LANGUAGE plpgsql
        SECURITY DEFINER SET search_path = pg_catalog, public AS $$
        BEGIN REVOKE SELECT ON public.sales_order_payments FROM fo_test_app; RETURN NEW; END $$;
        CREATE TRIGGER test_fail_invoiced_reload AFTER UPDATE OF invoice_id ON sales_orders
        FOR EACH ROW WHEN (NEW.invoice_id IS NOT NULL) EXECUTE FUNCTION test_fail_invoiced_reload();
    ",
    );
    let receivables = balance(&owner, "1200").await;
    let deposits = balance(&owner, "2300").await;
    let cogs = balance(&owner, "5000").await;
    assert_eq!(
        owner
            .post(&format!("{path}/invoice"), Value::Null)
            .await
            .status(),
        500
    );
    app.sql("GRANT SELECT ON sales_order_payments TO fo_test_app", &[]);
    let order = owner.get(&path).await.expect(200);
    assert_eq!(order["status"], "invoiced");
    assert_eq!(owner.get("/api/v1/invoices").await.expect(200)["total"], 1);
    assert_eq!(balance(&owner, "1200").await - receivables, dec("575.00"));
    assert_eq!(balance(&owner, "2300").await - deposits, dec("575.00"));
    assert_eq!(balance(&owner, "5000").await - cogs, dec("100.00"));
    assert_eq!(sale.stock(&owner).await, 1.0);
    assert_eq!(
        owner
            .post(&format!("{path}/invoice"), Value::Null)
            .await
            .status(),
        409
    );
    assert_eq!(owner.get("/api/v1/invoices").await.expect(200)["total"], 1);
}

#[actix_web::test]
async fn a_sent_quote_resend_cannot_overtake_a_cancellation() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sale = Sale::new(&app, &owner, "Kramerville", "1000.00").await;
    let quote = sale.create_quote(&owner).await;
    let mark = format!("{quote}/mark-sent");
    let sent = owner.post(&mark, Value::Null).await.expect(200);
    app.fakes().clock.freeze("2026-10-15T08:00:00Z");
    let resent = owner.post(&mark, Value::Null).await.expect(200);
    assert_eq!(resent["updated_at"], sent["updated_at"]);

    // The first SELECT starts with a snapshot of the sent quote. The cancellation
    // uses a different connection and bypasses the one-shot test barrier.
    install(
        &app,
        "
        CREATE SEQUENCE test_pause_quote_once;
        CREATE FUNCTION test_pause_quote_resend() RETURNS boolean LANGUAGE plpgsql
        SECURITY DEFINER SET search_path = pg_catalog, public AS $$
        BEGIN
            IF nextval('public.test_pause_quote_once') = 1 THEN
                PERFORM pg_advisory_xact_lock(97831153);
            END IF;
            RETURN true;
        END $$;
        CREATE POLICY test_pause_quote_resend ON quotes AS RESTRICTIVE
        FOR SELECT TO fo_test_app USING (test_pause_quote_resend());
    ",
    );
    let mut lock =
        RowLock::hold_as_written(&app, "SELECT pg_advisory_xact_lock($1::bigint)", "97831153");
    let again = owner.clone();
    let resend = rt::spawn(async move { again.post(&mark, Value::Null).await });
    lock.wait_for_waiting(1).await;
    let cancellation = owner
        .post(&format!("{quote}/cancel"), Value::Null)
        .await
        .expect(200);
    assert_eq!(cancellation["status"], "cancelled");
    lock.release();
    let response = resend.await.unwrap().expect(200);
    assert_eq!(response["status"], "sent");
    assert_eq!(response["updated_at"], sent["updated_at"]);
    assert_eq!(owner.get(&quote).await.expect(200)["status"], "cancelled");
    assert_eq!(
        owner
            .post(&format!("{quote}/accept"), sale.accept())
            .await
            .status(),
        409
    );
    assert_eq!(owner.get("/api/v1/orders").await.expect(200)["total"], 0);
}

#[actix_web::test]
async fn large_layby_quantities_reach_stock_validation_without_wrapping() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sale = Sale::new(&app, &owner, "Bedfordview", "0.01").await;
    let mut body = layby_payload(&sale.customer, &sale.location, &sale.sku, "25300000.00");
    body["hold_stock"] = json!(false);
    body["lines"] =
        json!([{"sku_id":sale.sku, "qty":1_100_000_000}, {"sku_id":sale.sku, "qty":1_100_000_000}]);
    let layby = owner.post("/api/v1/laybys", body).await.expect(201);
    assert_eq!(layby["status"], "ready");
    let path = format!("/api/v1/laybys/{}", text(&layby["id"]));
    let deposits = balance(&owner, "2300").await;
    assert_eq!(
        owner
            .post(&format!("{path}/complete"), Value::Null)
            .await
            .status(),
        409
    );
    assert_eq!(owner.get(&path).await.expect(200)["status"], "ready");
    assert_eq!(owner.get("/api/v1/invoices").await.expect(200)["total"], 0);
    assert_eq!(balance(&owner, "2300").await, deposits);
    assert_eq!(sale.stock(&owner).await, 2.0);
}

#[actix_web::test]
async fn remainder_invoice_validates_the_entire_persisted_paid_payload() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (mut payload, sku) = paid_order(&app, &owner, "stored-paid").await;
    let location = app.location_id(&owner, "Kramerville").await;
    let customer = retail_customer(&owner, "Stored paid customer").await;
    let quote = owner.post("/api/v1/quotes", json!({
        "customer_id": customer,
        "lines": [{"sku_id":sku, "qty":2, "unit_ex_vat":"869.56", "notes":"Storefront line line-1"}]
    })).await.expect(201);
    let order = owner
        .post(
            &format!("/api/v1/quotes/{}/accept", text(&quote["id"])),
            json!({"location_id":location}),
        )
        .await
        .expect(200);
    let id = text(&order["id"]);
    app.sql("UPDATE sales_orders SET subtotal_ex_vat=1839.13, vat_amount=275.87, total_inc_vat=2115.00 WHERE id=$1::uuid", &[id]);
    let path = format!("/api/v1/orders/{id}");
    let posted = owner
        .post(
            &format!("{path}/payments"),
            json!({"amount":"2115.00", "tender":"eft"}),
        )
        .await
        .expect(201);
    assert_eq!(posted["payments"], json!([]));
    assert_eq!(decimal(&posted["amount_paid"]), dec("2115"));
    let paid = owner.get(&path).await.expect(200);
    let deposit = text(&paid["payments"][0]["id"]);

    let line = &mut payload["lines"][0];
    line["quantity"] = json!(2);
    line["unit_ex_minor_zar"] = json!(86956);
    line["unit_ex_remainder_minor_zar"] = json!(1);
    line["ex_minor_zar"] = json!(173913);
    line["vat_minor_zar"] = json!(26087);
    line["total_minor_zar"] = json!(200000);
    line["fulfillment_promise"] = json!({
        "kind":"made_to_order", "offer_id":uuid::Uuid::new_v4(),
        "min_lead_time_days":28, "max_lead_time_days":42,
        "estimated_from":"2026-10-28", "estimated_by":"2026-11-11",
        "expires_at":"2026-10-05T00:00:00Z"
    });
    payload["fulfillment_promise"] = json!({
        "version":1, "kind":"made_to_order", "accepted_at":"2026-09-28T18:00:00Z",
        "estimated_from":"2026-10-28", "estimated_by":"2026-11-11"
    });
    payload["totals"] = json!({
        "subtotal_ex_minor_zar":173913, "tax_minor_zar":27587,
        "delivery_ex_minor_zar":10000, "delivery_tax_minor_zar":1500,
        "delivery_total_minor_zar":11500, "total_minor_zar":211500
    });
    payload["fulfillment"]["fee_ex_minor_zar"] = json!(10000);
    payload["fulfillment"]["fee_vat_minor_zar"] = json!(1500);
    payload["fulfillment"]["fee_total_minor_zar"] = json!(11500);
    payload["payment"]["amount_minor_zar"] = json!(211500);

    app.sql(
        "INSERT INTO ops_commerce_orders (
           id, created_at, updated_at, company_id, channel, external_order_id, external_payment_id,
           gateway_provider, gateway_reference, currency_code, captured_amount_minor, payload_sha256,
           payload, correlation_id, status, attempt_count, sales_order_id, payment_journal_id
         )
         SELECT gen_random_uuid(), now(), now(), s.team_id, 'storefront', 'order-stored-paid',
           'payment-stored-paid', 'synthetic', 'synthetic-capture', 'ZAR', 211500, repeat('0',64),
           $3::jsonb, 'stored-paid', 'imported', 1, s.id, j.id
         FROM sales_orders s CROSS JOIN journal_entries j
         WHERE s.id = $1::uuid AND j.document_id = $2::uuid",
        &[id, deposit, &payload.to_string()],
    );
    let journals = || {
        app.value(
            "SELECT to_jsonb(count(*)) AS value FROM journal_entries",
            &[],
        )
    };
    let count = journals();
    let deposits = balance(&owner, "2300").await;
    let receivables = balance(&owner, "1200").await;
    let mut wrong_capture = payload.clone();
    wrong_capture["payment"]["amount_minor_zar"] = json!(211499);
    let mut missing_cent = payload.clone();
    missing_cent["lines"][0]
        .as_object_mut()
        .unwrap()
        .remove("unit_ex_remainder_minor_zar");
    let mut duplicate = payload.clone();
    duplicate["lines"]
        .as_array_mut()
        .unwrap()
        .insert(0, payload["lines"][0].clone());
    let mut same_identity = payload.clone();
    let mut free_duplicate = payload["lines"][0].clone();
    for field in [
        "unit_ex_minor_zar",
        "unit_ex_remainder_minor_zar",
        "ex_minor_zar",
        "vat_minor_zar",
        "total_minor_zar",
    ] {
        free_duplicate[field] = json!(0);
    }
    same_identity["lines"]
        .as_array_mut()
        .unwrap()
        .insert(0, free_duplicate);
    let mut invalid_promise = payload.clone();
    invalid_promise["fulfillment_promise"]["estimated_by"] = json!("2026-11-12");

    for invalid in [
        wrong_capture,
        missing_cent,
        duplicate,
        same_identity,
        invalid_promise,
    ] {
        app.sql(
            "UPDATE ops_commerce_orders SET payload=$2::jsonb WHERE sales_order_id=$1::uuid",
            &[id, &invalid.to_string()],
        );
        assert_eq!(
            owner
                .post(&format!("{path}/invoice"), Value::Null)
                .await
                .status(),
            500
        );
        assert_eq!(
            owner.get(&path).await.expect(200)["invoice_id"],
            Value::Null
        );
        assert_eq!(on_hand(&owner, &sku, &location).await, 2.0);
        assert_eq!(balance(&owner, "2300").await, deposits);
        assert_eq!(balance(&owner, "1200").await, receivables);
        assert_eq!(journals(), count);
    }

    app.sql(
        "UPDATE ops_commerce_orders SET payload=$2::jsonb WHERE sales_order_id=$1::uuid",
        &[id, &payload.to_string()],
    );
    let order = owner
        .post(&format!("{path}/invoice"), Value::Null)
        .await
        .expect(200);
    let invoice = owner
        .get(&format!("/api/v1/invoices/{}", text(&order["invoice_id"])))
        .await
        .expect(200);
    assert_eq!(decimal(&invoice["lines"][0]["ex_vat"]), dec("1739.13"));
    assert_eq!(decimal(&invoice["lines"][0]["vat_amount"]), dec("260.87"));
    assert_eq!(decimal(&invoice["lines"][0]["inc_vat"]), dec("2000.00"));
    assert_eq!(invoice["lines"][1]["description"], "Storefront delivery");
    assert_eq!(decimal(&invoice["lines"][1]["inc_vat"]), dec("115.00"));
    assert_eq!(balance(&owner, "1200").await, receivables);
    assert_eq!(
        decimal(&app.value(
            "SELECT to_jsonb(on_hand::text) AS value FROM location_stock
             WHERE sku_id = $1::uuid AND location_id = $2::uuid",
            &[&sku, &location],
        )),
        dec("0")
    );
    assert_eq!(
        owner
            .post(&format!("{path}/invoice"), Value::Null)
            .await
            .status(),
        409
    );
    assert_eq!(owner.get("/api/v1/invoices").await.expect(200)["total"], 1);
}

#[test]
fn order_document_routes_declare_binary_pdf_and_logout_has_only_a_204() {
    let contract = serde_json::to_value(firstout_backend::app::openapi()).unwrap();
    let paths = &contract["paths"];
    for (path, method) in [
        ("/api/v1/quotes/{quote_id}/pdf", "get"),
        ("/api/v1/laybys/{layby_id}/pdf", "get"),
        ("/api/v1/settings/document-template/preview", "post"),
    ] {
        let media = &paths[path][method]["responses"]["200"]["content"];
        assert!(media.get("application/json").is_none(), "{path}");
        assert_eq!(
            media["application/pdf"]["schema"]["type"], "string",
            "{path}"
        );
        assert_eq!(
            media["application/pdf"]["schema"]["format"], "binary",
            "{path}"
        );
    }
    let logout = paths["/api/v1/portal/logout"]["post"]["responses"]
        .as_object()
        .unwrap();
    assert_eq!(logout.keys().collect::<Vec<_>>(), ["204"]);
}

#[actix_web::test]
async fn tenant_boundaries_reject_foreign_mutations_and_roll_back_foreign_location() {
    use crate::support::OWNER_EMAIL;

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let other_team = app.add_team("order-boundary-other");
    app.sql(
        "INSERT INTO memberships (id, user_id, team_id, role, permission_source, is_disabled, is_legacy_home, created_at, updated_at)
         VALUES (gen_random_uuid(), $1::uuid, $2::uuid, 'owner', 'legacy', false, false, now(), now())",
        &[&app.person(OWNER_EMAIL).to_string(), &other_team.to_string()],
    );
    let other = app.anonymous().with_bearer(
        &app.token_for(OWNER_EMAIL)
            .organisation("org_order-boundary-other", "order-boundary-other")
            .sign(),
    );
    let other_location = uuid::Uuid::new_v4().to_string();
    app.sql(
        "INSERT INTO locations (id, team_id, name, type, is_archived, created_at, updated_at)
         VALUES ($1::uuid, $2::uuid, 'Other Warehouse', 'warehouse', false, now(), now())",
        &[&other_location, &other_team.to_string()],
    );
    let sale = Sale::new(&app, &owner, "Bedfordview", "1000.00").await;
    let foreign_quote = sale.create_quote(&owner).await;
    let accepted_quote = sale.create_quote(&owner).await;
    let order = owner
        .post(
            &format!("{accepted_quote}/accept"),
            json!({"location_id":sale.location}),
        )
        .await
        .expect(200);
    let order = format!("/api/v1/orders/{}", text(&order["id"]));
    let layby = sale.create_layby(&owner).await;
    let layby = format!("/api/v1/laybys/{}", text(&layby["id"]));
    owner
        .post(
            &format!("{layby}/payments"),
            json!({"amount":"650","tender":"card"}),
        )
        .await
        .expect(201);

    let journals = || {
        app.rows("SELECT team_id, count(*) AS entries FROM journal_entries GROUP BY team_id ORDER BY team_id", &[])
    };
    let count = journals();
    assert_eq!(
        other
            .post(&format!("{foreign_quote}/accept"), json!({}))
            .await
            .status(),
        404
    );
    assert_eq!(
        other
            .post(
                &format!("{order}/payments"),
                json!({"amount":"1","tender":"eft"})
            )
            .await
            .status(),
        404
    );
    assert_eq!(
        other
            .post(&format!("{order}/invoice"), Value::Null)
            .await
            .status(),
        404
    );
    assert_eq!(
        other
            .post(&format!("{layby}/complete"), Value::Null)
            .await
            .status(),
        404
    );
    let invalid = owner.post(
        &format!("{foreign_quote}/accept"),
        json!({"location_id":other_location, "hold_stock":false, "deposit":{"amount":"575","tender":"eft"}}),
    ).await;
    assert_eq!(invalid.status(), 500, "{}", invalid.text());
    assert_eq!(
        owner.get(&foreign_quote).await.expect(200)["status"],
        "draft"
    );
    assert_eq!(owner.get("/api/v1/orders").await.expect(200)["total"], 1);
    assert_eq!(owner.get(&order).await.expect(200)["amount_paid"], "0.00");
    assert_eq!(owner.get(&layby).await.expect(200)["status"], "ready");
    assert_eq!(sale.stock(&owner).await, 1.0);
    assert_eq!(journals(), count);
}

#[actix_web::test]
async fn late_storefront_ack_failure_rolls_back_a_picked_kit_then_retry_withdraws_once() {
    use diesel::{RunQueryDsl, sql_query, sql_types::Text};
    use firstout_backend::{
        application::{Tx, sales_orders},
        domain::{cost_audit::UnitCostAuditSource, error::Result},
    };

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let user = app.create_staff(crate::support::OWNER_EMAIL, "owner");
    let location = app.location_id(&owner, "Kramerville").await;
    let kit = crate::support::factories::kits::dining_set(&owner, "LATE-ACK").await;
    let table = text(&kit.table["id"]);
    let chairs = text(&kit.chairs["id"]);
    let parent = text(&kit.parent["id"]);
    let (mut payload, _) = paid_order(&app, &owner, "late-ack").await;
    payload["lines"][0] = json!({
        "external_line_id":"line-1", "source_sku_id":parent, "quantity":1,
        "sku":"LATE-ACK-SET", "title":"Late acknowledgement kit",
        "unit_ex_minor_zar":500000, "ex_minor_zar":500000, "vat_minor_zar":75000,
        "total_minor_zar":575000
    });
    payload["totals"]["subtotal_ex_minor_zar"] = json!(500000);
    payload["totals"]["tax_minor_zar"] = json!(75000);
    payload["totals"]["total_minor_zar"] = json!(575000);
    payload["payment"]["amount_minor_zar"] = json!(575000);
    for (sku, qty) in [(table, "2"), (chairs, "8")] {
        crate::support::factories::stock::put_on_hand(&app, sku, "Kramerville", qty, "100.00");
    }
    let customer = retail_customer(&owner, "Late acknowledgement customer").await;
    let quote = owner
        .post(
            "/api/v1/quotes",
            json!({
                "customer_id":customer,
                "lines":[{"sku_id":parent,"qty":1,"notes":"Storefront line line-1"}]
            }),
        )
        .await
        .expect(201);
    let order = owner
        .post(
            &format!("/api/v1/quotes/{}/accept", text(&quote["id"])),
            json!({
                "location_id":location, "deposit":{"amount":"5750","tender":"eft"}
            }),
        )
        .await
        .expect(200);
    let order_id = text(&order["id"]);
    let handoff = uuid::Uuid::new_v4().to_string();
    let pick = uuid::Uuid::new_v4().to_string();
    let deposit = text(&order["payments"][0]["id"]);

    app.sql(
        "INSERT INTO ops_commerce_orders (
           id, created_at, updated_at, company_id, channel, external_order_id, external_payment_id,
           gateway_provider, gateway_reference, currency_code, captured_amount_minor, payload_sha256,
           payload, correlation_id, status, attempt_count, sales_order_id, payment_journal_id
         )
         SELECT $4::uuid, now(), now(), s.team_id, 'storefront', 'order-late-ack', 'payment-late-ack',
           'synthetic', 'synthetic-capture', 'ZAR', 575000, repeat('0',64), $3::jsonb,
           'late-ack', 'processing', 1, s.id, j.id
         FROM sales_orders s CROSS JOIN journal_entries j
         WHERE s.id = $1::uuid AND j.document_id = $2::uuid",
        &[order_id, deposit, &payload.to_string(), &handoff],
    );
    app.sql(
        "INSERT INTO picks (id, number, source_type, source_id, kit_sku_id, kit_qty, status, sales_order_line_id, created_at, updated_at)
         SELECT $1::uuid, 'PCK-LATE-ACK', 'sales_order', sales_order_id, sku_id, 1, 'confirmed', id, now(), now()
         FROM sales_order_lines WHERE sales_order_id=$2::uuid",
        &[&pick, order_id],
    );
    for (sku, qty) in [(table, "1"), (chairs, "4")] {
        app.sql(
            "WITH line AS (
               INSERT INTO pick_lines (id,pick_id,sku_id,qty_needed,created_at,updated_at)
               VALUES (gen_random_uuid(),$1::uuid,$2::uuid,$3::int,now(),now()) RETURNING id
             )
             INSERT INTO pick_allocations (id,pick_line_id,location_id,qty,created_at,updated_at)
             SELECT gen_random_uuid(),id,$4::uuid,$3::int,now(),now() FROM line",
            &[&pick, sku, qty, &location],
        );
    }

    fn ack(tx: &mut Tx<'_>, sku: &str, commitment: &str, qty: &str) -> Result<()> {
        sql_query(
            "INSERT INTO ops_commerce_acknowledgements
              (id,commitment_id,source_sku_id,quantity,created_at,updated_at)
             VALUES (gen_random_uuid(),$1,$2::uuid,$3::int,now(),now())",
        )
        .bind::<Text, _>(commitment)
        .bind::<Text, _>(sku)
        .bind::<Text, _>(qty)
        .execute(&mut **tx)?;
        Ok(())
    }

    let order = order_id.parse().unwrap();
    let state = app.state();
    let cogs = balance(&owner, "5000").await;
    let receivables = balance(&owner, "1200").await;
    let deposits = balance(&owner, "2300").await;
    let audit_count = || {
        app.value(
            "SELECT to_jsonb(count(*)) AS value FROM unit_cost_audit",
            &[],
        )
    };
    let audits = audit_count();
    let mut callback_started = false;
    let issue = |should_fail: bool, callback_started: &mut bool| {
        state.tx(Some(app.team_id()), |tx| {
            sales_orders::create_remainder_invoice(
                tx,
                order,
                user,
                UnitCostAuditSource::Storefront,
                |tx, _| {
                    ack(tx, table, "late-ack-table", "1")?;
                    sql_query("UPDATE ops_commerce_orders SET status='imported' WHERE id=$1::uuid")
                        .bind::<Text, _>(&handoff)
                        .execute(&mut **tx)?;
                    *callback_started = true;
                    ack(
                        tx,
                        chairs,
                        "late-ack-chairs",
                        if should_fail { "0" } else { "4" },
                    )
                },
            )
        })
    };
    assert!(issue(true, &mut callback_started).is_err());
    assert!(callback_started);
    assert_eq!(on_hand(&owner, table, &location).await, 2.0);
    assert_eq!(on_hand(&owner, chairs, &location).await, 8.0);
    assert_eq!(audit_count(), audits);
    assert_eq!(balance(&owner, "5000").await, cogs);
    assert_eq!(balance(&owner, "1200").await, receivables);
    assert_eq!(balance(&owner, "2300").await, deposits);
    assert_eq!(owner.get("/api/v1/invoices").await.expect(200)["total"], 0);
    assert_eq!(
        app.value(
            "SELECT to_jsonb(invoice_id) AS value FROM picks WHERE id=$1::uuid",
            &[&pick]
        ),
        Value::Null
    );
    assert_eq!(
        app.value(
            "SELECT to_jsonb(status) AS value FROM ops_commerce_orders WHERE id=$1::uuid",
            &[&handoff]
        ),
        "processing"
    );
    assert_eq!(
        app.value(
            "SELECT to_jsonb(count(*)) AS value FROM ops_commerce_acknowledgements",
            &[]
        ),
        0
    );

    let completed = issue(false, &mut callback_started).unwrap();
    let invoice = completed.invoice_id.unwrap().to_string();
    assert_eq!(
        app.value(
            "SELECT to_jsonb(invoice_id) AS value FROM picks WHERE id=$1::uuid",
            &[&pick]
        ),
        invoice
    );
    assert_eq!(
        app.value(
            "SELECT to_jsonb(status) AS value FROM ops_commerce_orders WHERE id=$1::uuid",
            &[&handoff]
        ),
        "imported"
    );
    assert_eq!(
        app.value(
            "SELECT to_jsonb(count(*)) AS value FROM ops_commerce_acknowledgements",
            &[]
        ),
        2
    );
    assert_eq!(on_hand(&owner, table, &location).await, 1.0);
    assert_eq!(on_hand(&owner, chairs, &location).await, 4.0);
    assert_eq!(balance(&owner, "5000").await - cogs, dec("500.00"));
    assert_eq!(balance(&owner, "1200").await, receivables);
    assert_eq!(balance(&owner, "2300").await - deposits, dec("5750.00"));
    callback_started = false;
    assert!(issue(false, &mut callback_started).is_err());
    assert!(!callback_started);
    assert_eq!(owner.get("/api/v1/invoices").await.expect(200)["total"], 1);
}

#[actix_web::test]
async fn deferred_layby_completion_failure_keeps_ready_deposits_and_on_hand() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sale = Sale::new(&app, &owner, "Bedfordview", "1000.00").await;
    let mut body = layby_payload(&sale.customer, &sale.location, &sale.sku, "1150.00");
    body["hold_stock"] = json!(false);
    let layby = owner.post("/api/v1/laybys", body).await.expect(201);
    let path = format!("/api/v1/laybys/{}", text(&layby["id"]));
    let deposits = balance(&owner, "2300").await;
    let receivables = balance(&owner, "1200").await;
    let cogs = balance(&owner, "5000").await;
    install(
        &app,
        "
        CREATE FUNCTION test_refuse_layby_completion() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN RAISE EXCEPTION 'synthetic deferred layby completion failure'; END $$;
        CREATE CONSTRAINT TRIGGER test_refuse_layby_completion AFTER UPDATE ON laybys
        DEFERRABLE INITIALLY DEFERRED FOR EACH ROW WHEN (NEW.invoice_id IS NOT NULL)
        EXECUTE FUNCTION test_refuse_layby_completion();
    ",
    );
    assert_eq!(
        owner
            .post(&format!("{path}/complete"), Value::Null)
            .await
            .status(),
        500
    );
    let layby = owner.get(&path).await.expect(200);
    assert_eq!(layby["status"], "ready");
    assert_eq!(layby["invoice_id"], Value::Null);
    assert_eq!(layby["amount_paid"], "1150.00");
    assert_eq!(sale.stock(&owner).await, 2.0);
    assert_eq!(balance(&owner, "2300").await, deposits);
    assert_eq!(balance(&owner, "1200").await, receivables);
    assert_eq!(balance(&owner, "5000").await, cogs);
    assert_eq!(owner.get("/api/v1/invoices").await.expect(200)["total"], 0);
}
