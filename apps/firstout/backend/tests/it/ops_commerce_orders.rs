//! Paid Storefront imports must remain idempotent and ledger-safe.

use actix_web::http::Method;
use chrono::Utc;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, OWNER_EMAIL, TestApp,
    clerk::Token,
    factories::{
        ledger::{create_books_period, post_empty},
        rows::column,
        skus::{id, set_sell_rule},
        stock::put_on_hand,
        storefront::{
            COMPANY_HEADER, HANDOFFS, PAID_ORDERS, count_rows, feed, made_to_order_sofa,
            mixed_order, offer_to_order, order_promise, paid_order, publish, shop, shop_with,
            staff_of, stocked_promise,
        },
        values::{dec, decimal, text},
    },
};

const MACHINE: &str = "/api/v1/ops-commerce/v1";
const ACTOR: &str = "storefront-integration@system.example.com";

async fn import(shop: &Client, order: &Value) -> Value {
    shop.post(PAID_ORDERS, order.clone()).await.expect(201)
}

/// The only row with this ID, with every column.
fn record(app: &TestApp, table: &str, id: &Value) -> Value {
    let found = format!("SELECT * FROM {table} WHERE id = $1::uuid");
    app.rows(&found, &[text(id)]).remove(0)
}

/// Units of a SKU on hand, at every location that has a row for it.
fn on_hand(app: &TestApp, sku_id: &str) -> Vec<Value> {
    let stock = "SELECT on_hand::float8 AS units FROM location_stock WHERE sku_id = $1::uuid";
    let rows = app.rows(stock, &[sku_id]);
    rows.into_iter()
        .map(|mut row| row["units"].take())
        .collect()
}

fn set_on_hand(app: &TestApp, sku_id: &str, units: i64) {
    for table in ["location_stock", "bin_stock"] {
        let change = format!("UPDATE {table} SET on_hand = $2::numeric WHERE sku_id = $1::uuid");
        app.sql(&change, &[sku_id, &units.to_string()]);
    }
}

#[actix_web::test]
async fn test_mixed_paid_order_imports_awaiting_stock_without_minting_mto_inventory() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let shop = shop(&app, false).await;
    let (order, stocked, sofa) = mixed_order(
        &app,
        &owner,
        "748",
        "STOREFRONT-MTO-752",
        "Made-to-order sofa",
    )
    .await;

    let mut missing_summary = order.clone();
    missing_summary["fulfillment_promise"] = Value::Null;
    let rejected = shop.post(PAID_ORDERS, missing_summary).await;
    assert_eq!(rejected.status(), 422);

    let response = import(&shop, &order).await;
    assert_eq!(response["status"], "imported");
    let kept = record(&app, "sales_orders", &response["sales_order_id"]);
    assert_eq!(kept["status"], "awaiting_stock");
    assert_eq!(kept["awaiting_stock"], true);
    assert_eq!(
        kept["fulfillment_promise"]["estimated_by"],
        order["fulfillment_promise"]["estimated_by"]
    );
    assert_eq!(count_rows(&app, "tax_invoices"), 0);
    assert_eq!(count_rows(&app, "ops_commerce_acknowledgements"), 2);
    assert_eq!(on_hand(&app, &stocked), [1.0]);
    assert!(on_hand(&app, &sofa).is_empty());
    let duplicate = shop.post(PAID_ORDERS, order).await.expect(200);
    assert_eq!(duplicate["id"], response["id"]);
    assert_eq!(count_rows(&app, "ops_commerce_acknowledgements"), 2);
}

#[actix_web::test]
async fn test_paid_handoff_posts_external_tender_once_and_acknowledges_stock_after_invoice() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let shop = shop(&app, false).await;
    let (order, sku_id) = paid_order(&app, &owner, "748").await;

    let imported = import(&shop, &order).await;
    assert_eq!(imported["status"], "imported");
    let duplicate = shop.post(PAID_ORDERS, order.clone()).await.expect(200);
    assert_eq!(duplicate["id"], imported["id"]);

    let mut changed = order.clone();
    changed["customer"]["phone"] = json!("+27119999999");
    changed["payment"]["reference"] = json!("mutated-gateway-reference");
    assert_eq!(shop.post(PAID_ORDERS, changed).await.status(), 409);
    let accepted = app.value(
        "SELECT to_jsonb(gateway_reference) AS value FROM ops_commerce_orders
         WHERE external_order_id = 'order-748-001'",
        &[],
    );
    assert_eq!(accepted, "gateway-ref-748-001");

    assert_eq!(count_rows(&app, "sales_orders"), 1);
    assert_eq!(count_rows(&app, "tax_invoices"), 1);
    assert_eq!(count_rows(&app, "sales_order_payments"), 0);
    let buyers = app.rows(
        "SELECT id FROM customers WHERE email = $1",
        &[text(&order["customer"]["email"])],
    );
    assert_eq!(buyers.len(), 1);
    assert_eq!(count_rows(&app, "ops_commerce_acknowledgements"), 1);

    // The stock movement is recorded against a system user nobody can sign in as.
    let actor = app.rows(
        "SELECT u.* FROM unit_cost_audit a JOIN users u ON u.id = a.changed_by_user_id
         WHERE a.source = 'storefront' LIMIT 1",
        &[],
    );
    let actor = actor
        .first()
        .expect("the import names who changed the cost");
    assert_eq!(actor["email"], ACTOR);
    assert_eq!(actor["is_disabled"], true);
    assert_eq!(actor["role"], "system");
    // Python's hash_password("known-test-password").
    app.sql(
        "UPDATE users SET password_hash = '$2b$12$u3AtHtaLgNJ8j/yXch.WFeqNBi/j5ysFAhklRTo2Md6Sx5FDdAxSi'
         WHERE id = $1::uuid",
        &[id(actor)],
    );
    let login = json!({"email": ACTOR, "password": "known-test-password"});
    let rejected_login = owner.post("/api/v1/auth/login", login).await;
    assert_eq!(rejected_login.status(), 400);
    let retired = Token::new(id(actor)).claim("ver", actor["token_version"].clone());
    let session = app
        .anonymous()
        .with_cookie("firstout_session", &retired.sign_with_secret());
    assert_eq!(session.get("/api/v1/auth/me").await.status(), 401);
    let actors = app.rows("SELECT id FROM users WHERE email = $1", &[ACTOR]);
    assert_eq!(actors.len(), 1);

    assert_eq!(on_hand(&app, &sku_id), [1.0]);

    let payment = record(&app, "journal_entries", &imported["payment_journal_id"]);
    assert_eq!(payment["source"], "storefront");
    let balances = app.rows(
        "SELECT a.code, l.debit_zar::text AS debit, l.credit_zar::text AS credit
         FROM journal_lines l JOIN accounts a ON a.id = l.account_id WHERE l.entry_id = $1::uuid",
        &[id(&payment)],
    );
    for (code, debit, credit) in [("1150", "1150.00", "0.00"), ("2300", "0.00", "1150.00")] {
        let line = balances.iter().find(|line| line["code"] == code).unwrap();
        assert_eq!(decimal(&line["debit"]), dec(debit), "{code}");
        assert_eq!(decimal(&line["credit"]), dec(credit), "{code}");
    }

    publish(&app, &sku_id);
    let published = feed(&shop, "").await;
    assert_eq!(published["products"][0]["available_quantity"], 1);
    assert_eq!(
        published["products"][0]["acknowledged_commitment_ids"],
        json!(["storefront:order-748-001:line-1"])
    );
}

#[actix_web::test]
async fn test_paid_handoff_stock_conflict_is_durable_and_retry_acknowledges_only_after_commit() {
    let app = TestApp::new().await;
    let shop = shop(&app, false).await;
    let owner = staff_of(&app, &shop, OWNER_EMAIL);
    let (order, sku_id) = paid_order(&app, &owner, "748").await;
    set_on_hand(&app, &sku_id, 0);

    let handoff = shop.post(PAID_ORDERS, order).await.expect(202);
    assert_eq!(handoff["status"], "stock_conflict");
    assert_eq!(count_rows(&app, "ops_commerce_acknowledgements"), 0);
    assert_eq!(count_rows(&app, "tax_invoices"), 0);
    assert_eq!(count_rows(&app, "sales_order_payments"), 0);

    // The import invoices this order; staff invoicing it now would break every retry.
    let kept = record(&app, "ops_commerce_orders", &handoff["id"]);
    let order_path = format!("/api/v1/orders/{}", text(&kept["sales_order_id"]));
    let detail = owner.get(&order_path).await.json();
    assert_eq!(detail["storefront_handoff_status"], "stock_conflict");
    let manual = post_empty(&owner, &format!("{order_path}/invoice")).await;
    assert_eq!(manual.status(), 409);
    assert_eq!(
        manual.detail(),
        "This storefront order is invoiced by its import, which is stock conflict. \
         Retry the import instead."
    );
    assert_eq!(count_rows(&app, "tax_invoices"), 0);

    set_on_hand(&app, &sku_id, 1);
    let retry = format!("{HANDOFFS}/{}/retry", id(&handoff));
    let retried = post_empty(&owner, &retry).await.expect(200);
    assert_eq!(retried["status"], "imported");
    assert_eq!(count_rows(&app, "tax_invoices"), 1);
    assert_eq!(count_rows(&app, "ops_commerce_acknowledgements"), 1);
    assert_eq!(on_hand(&app, &sku_id), [0.0]);

    let detail = owner.get(&order_path).await.json();
    assert_eq!(detail["storefront_handoff_status"], "imported");

    let repeated = post_empty(&owner, &retry).await.expect(200);
    assert_eq!(repeated["status"], "imported");
    assert_eq!(count_rows(&app, "tax_invoices"), 1);
    assert_eq!(count_rows(&app, "ops_commerce_acknowledgements"), 1);
}

#[actix_web::test]
async fn test_paid_handoff_machine_and_staff_routes_enforce_their_own_permissions() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let shop = shop(&app, false).await;
    let (order, _) = paid_order(&app, &owner, "748").await;

    let wrong_token = shop.clone().with_bearer("wrong-instance-token");
    let wrong_host = shop.clone().with_header("host", "another-instance.test");
    let company = "00000000-0000-0000-0000-000000000001";
    let wrong_company = shop.clone().with_header(COMPANY_HEADER, company);
    for (caller, status) in [(wrong_token, 401), (wrong_host, 403), (wrong_company, 403)] {
        assert_eq!(
            caller.post(PAID_ORDERS, order.clone()).await.status(),
            status
        );
    }
    let mut other_body = order;
    other_body["company_id"] = json!("00000000-0000-0000-0000-000000000002");
    assert_eq!(shop.post(PAID_ORDERS, other_body).await.status(), 403);
    for table in ["ops_commerce_orders", "sales_orders", "tax_invoices"] {
        assert_eq!(count_rows(&app, table), 0, "{table}");
    }

    let books = staff_of(&app, &shop, "books@example.com");
    let nobody = books.clone().without_header("Authorization");
    assert_eq!(nobody.get(HANDOFFS).await.status(), 401);
    assert_eq!(books.get(HANDOFFS).await.status(), 200);
    let retry = format!("{HANDOFFS}/00000000-0000-4000-8000-000000000001/retry");
    assert_eq!(post_empty(&books, &retry).await.status(), 403);
}

#[actix_web::test]
async fn test_collection_status_is_staff_mutable_idempotent_and_acknowledged_per_company() {
    let app = TestApp::new().await;
    let shop = shop(&app, false).await;
    let owner = staff_of(&app, &shop, OWNER_EMAIL);
    let (mut order, _) = paid_order(&app, &owner, "748").await;
    order["fulfillment"]["type"] = json!("collection");
    order["fulfillment_promise"] = json!({
        "version": 1,
        "kind": "made_to_order",
        "accepted_at": "2026-09-29T10:00:00Z",
        "estimated_from": "2026-10-13",
        "estimated_by": "2026-10-27",
    });
    order["lines"][0]["fulfillment_promise"] = json!({
        "kind": "made_to_order",
        "offer_id": "b45f57d9-e635-4686-8efb-29088c544c3e",
        "min_lead_time_days": 14,
        "max_lead_time_days": 28,
        "estimated_from": "2026-10-13",
        "estimated_by": "2026-10-27",
        "expires_at": "2026-10-01T00:00:00Z",
    });
    let promise = &order["fulfillment_promise"];
    let handoff = import(&shop, &order).await;
    assert_eq!(handoff["fulfillment_status"], "confirmed");
    assert_eq!(handoff["fulfillment_promise"], *promise);
    let kept = app.rows(
        "SELECT o.fulfillment_promise AS order_promise, l.fulfillment_promise AS line_promise
         FROM sales_orders o JOIN sales_order_lines l ON l.sales_order_id = o.id
         WHERE o.fulfillment_promise IS NOT NULL",
        &[],
    );
    assert_eq!(kept[0]["order_promise"], *promise);
    assert_eq!(
        kept[0]["line_promise"],
        order["lines"][0]["fulfillment_promise"]
    );

    let path = format!("{HANDOFFS}/{}/collection-status", id(&handoff));
    let ready = || json!({"status": "ready_for_collection"});
    let books = staff_of(&app, &shop, "books@example.com");
    assert_eq!(books.patch(&path, ready()).await.status(), 403);

    let warehouse = staff_of(&app, &shop, "warehouse@example.com");
    let listed = warehouse.get(HANDOFFS).await.expect(200);
    let items = listed["items"].as_array().unwrap();
    assert!(items.iter().any(|item| item["id"] == handoff["id"]));
    let first = warehouse.patch(&path, ready()).await.expect(200);
    assert_eq!(first["fulfillment_status"], "ready_for_collection");

    let again = owner.patch(&path, ready()).await.expect(200);
    assert_eq!(again["fulfillment_status"], "ready_for_collection");
    let repeated = owner.patch(&path, ready()).await.expect(200);
    assert_eq!(
        repeated["fulfillment_revision"],
        again["fulfillment_revision"]
    );
    let collected = json!({"status": "collected"});
    let collected = owner.patch(&path, collected).await.expect(200);
    assert_eq!(collected["fulfillment_status"], "collected");
    assert_eq!(owner.patch(&path, ready()).await.status(), 409);
    assert_eq!(count_rows(&app, "ops_commerce_fulfillment_events"), 2);

    let events = format!("{MACHINE}/fulfillment-events");
    let pending = shop.get(&events).await.expect(200);
    let items = pending["items"].as_array().unwrap();
    let statuses: Vec<_> = items.iter().map(|item| &item["status"]).collect();
    assert_eq!(statuses, ["ready_for_collection", "collected"]);
    assert!(
        items
            .iter()
            .all(|item| item["fulfillment_promise"] == *promise)
    );
    let wrong_host = shop.clone().with_header("host", "another-instance.test");
    assert_eq!(wrong_host.get(&events).await.status(), 403);
    let company = "00000000-0000-0000-0000-000000000002";
    let wrong_company = shop.clone().with_header(COMPANY_HEADER, company);
    assert_eq!(wrong_company.get(&events).await.status(), 403);
    let acknowledge = format!("{events}/ack");
    let ids: Vec<_> = items.iter().map(|item| &item["event_id"]).collect();
    let wrong_token = shop.clone().with_bearer("wrong-instance-token");
    let bad_ack = wrong_token.post(&acknowledge, json!({"event_ids": [ids[0]]}));
    assert_eq!(bad_ack.await.status(), 401);
    let ack = shop.post(&acknowledge, json!({"event_ids": ids})).await;
    assert_eq!(ack.expect(200)["acknowledged"], 2);
    assert_eq!(shop.get(&events).await.json()["items"], json!([]));
}

/// Python calls `record_delivery_transition(order, DELIVERED)` itself. Here staff complete a
/// delivery that was loaded before the integration was enabled, so no step was recorded.
#[actix_web::test]
async fn test_existing_paid_delivery_can_catch_up_directly_to_completed() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let shop = shop(&app, false).await;
    let (mut order, _) = paid_order(&app, &owner, "748").await;
    order["external_order_id"] = json!("order-753-existing-delivery");
    order["external_payment_id"] = json!("payment-753-existing-delivery");
    order["correlation_id"] = json!("storefront:order-753-existing-delivery");
    let created = import(&shop, &order).await;
    let handoff = record(&app, "ops_commerce_orders", &created["id"]);
    assert_eq!(handoff["fulfillment_status"], "confirmed");

    let delivery = json!({
        "source_type": "sales_order",
        "sales_order_id": handoff["sales_order_id"],
        "location_id": app.location_id(&owner, "Kramerville").await,
    });
    let delivery = owner.post("/api/v1/deliveries", delivery).await.expect(201);
    app.sql(
        "UPDATE deliveries SET status = 'loaded' WHERE id = $1::uuid",
        &[id(&delivery)],
    );
    assert_eq!(count_rows(&app, "ops_commerce_fulfillment_events"), 0);
    let complete = format!("/api/v1/deliveries/{}/complete", id(&delivery));
    post_empty(&owner, &complete).await.expect(200);

    let handoff = record(&app, "ops_commerce_orders", &created["id"]);
    assert_eq!(handoff["fulfillment_status"], "delivered");
    assert_eq!(handoff["fulfillment_revision"], 1);
    let events = app.rows("SELECT status FROM ops_commerce_fulfillment_events", &[]);
    assert_eq!(events, [json!({"status": "delivered"})]);
}

#[actix_web::test]
async fn test_paid_native_rounding_keeps_invoice_capture_and_refund_cents() {
    for quantities in [vec![2], vec![1, 1]] {
        let app = TestApp::new().await;
        let shop = shop(&app, false).await;
        let owner = staff_of(&app, &shop, OWNER_EMAIL);
        let (mut order, _) = paid_order(&app, &owner, "money-a").await;
        // Native Medusa VAT-inclusive totals for R1,000 x2 yield R260.87 VAT.
        // The whole-order cent is allocated by stable line ID rather than lost.
        let set = |line: &mut Value, fields: Value| {
            for (name, value) in fields.as_object().unwrap() {
                line[name] = value.clone();
            }
        };
        if quantities == [2] {
            set(
                &mut order["lines"][0],
                json!({
                    "quantity": 2,
                    "unit_ex_minor_zar": 86956,
                    "unit_ex_remainder_minor_zar": 1,
                    "ex_minor_zar": 173913,
                    "vat_minor_zar": 26087,
                    "total_minor_zar": 200000,
                }),
            );
        } else {
            let (other, _) = paid_order(&app, &owner, "money-b").await;
            let mut second = other["lines"][0].clone();
            set(
                &mut second,
                json!({
                    "external_line_id": "line-2",
                    "unit_ex_minor_zar": 86957,
                    "ex_minor_zar": 86957,
                    "vat_minor_zar": 13043,
                    "total_minor_zar": 100000,
                }),
            );
            set(
                &mut order["lines"][0],
                json!({
                    "unit_ex_minor_zar": 86956,
                    "ex_minor_zar": 86956,
                    "vat_minor_zar": 13044,
                    "total_minor_zar": 100000,
                }),
            );
            order["lines"].as_array_mut().unwrap().push(second);
        }
        set(
            &mut order["totals"],
            json!({
                "subtotal_ex_minor_zar": 173913,
                "tax_minor_zar": 26087,
                "total_minor_zar": 200000,
            }),
        );
        order["payment"]["amount_minor_zar"] = json!(200000);

        let first = import(&shop, &order).await;
        let repeated = shop.post(PAID_ORDERS, order.clone()).await.expect(200);
        assert_eq!(repeated["id"], first["id"]);
        let handoff = record(&app, "ops_commerce_orders", &first["id"]);
        // Python's `StorefrontPaidOrder.model_dump(mode="json")`: promises nobody gave are null.
        let mut snapshot = order.clone();
        snapshot["fulfillment_promise"] = Value::Null;
        for line in snapshot["lines"].as_array_mut().unwrap() {
            line["fulfillment_promise"] = Value::Null;
        }
        assert_eq!(handoff["payload"], snapshot);

        let sales_order_id = text(&handoff["sales_order_id"]);
        let invoice = app.rows(
            "SELECT i.id, i.total_inc_vat::text AS total, i.amount_paid::text AS paid,
                    i.subtotal_ex_vat::text AS subtotal, i.vat_amount::text AS vat
             FROM sales_orders o JOIN tax_invoices i ON i.id = o.invoice_id WHERE o.id = $1::uuid",
            &[sales_order_id],
        );
        let invoice = invoice.first().expect("the import invoices the order");
        assert_eq!(decimal(&invoice["total"]), dec("2000.00"));
        assert_eq!(decimal(&invoice["paid"]), dec("2000.00"));
        assert_eq!(decimal(&invoice["subtotal"]), dec("1739.13"));
        assert_eq!(decimal(&invoice["vat"]), dec("260.87"));
        let units = app.rows(
            "SELECT unit_ex_vat::text AS unit FROM sales_order_lines
             WHERE sales_order_id = $1::uuid ORDER BY notes",
            &[sales_order_id],
        );
        let units: Vec<_> = units.iter().map(|line| decimal(&line["unit"])).collect();
        let expected = ["869.56", "869.57"].map(dec);
        assert_eq!(units, expected[..quantities.len()]);
        let lines = app.rows(
            "SELECT ex_vat::text AS ex FROM invoice_lines WHERE invoice_id = $1::uuid ORDER BY ex_vat",
            &[id(invoice)],
        );
        let lines: Vec<_> = lines.iter().map(|line| decimal(&line["ex"])).collect();
        let mut paid: Vec<_> = snapshot["lines"]
            .as_array()
            .unwrap()
            .iter()
            .map(|line| dec(&line["ex_minor_zar"].to_string()) / dec("100"))
            .collect();
        paid.sort();
        assert_eq!(lines, paid);
        let commitments = app.rows(
            "SELECT id FROM ops_commerce_acknowledgements WHERE commitment_id LIKE $1",
            &[&format!(
                "storefront:{}:%",
                text(&order["external_order_id"])
            )],
        );
        assert_eq!(commitments.len(), quantities.len());

        // One unit of the first line is R1 000.00 of the paid snapshot. Python asks
        // `allocate_selected_line_refund`; staff can ask only before the order is invoiced,
        // so the order loses its invoice first.
        app.sql(
            "UPDATE sales_orders SET invoice_id = NULL, status = 'open' WHERE id = $1::uuid",
            &[sales_order_id],
        );
        let refund = json!({
            "idempotency_key": "b45f57d9-e635-4686-8efb-29088c544c3e",
            "selected_lines": [{"external_line_id": "line-1", "quantity": 1}],
        });
        let path = format!("{HANDOFFS}/{}/refunds", id(&first));
        let refund = owner.post(&path, refund).await.expect(200);
        assert_eq!(refund["amount_minor"], 100000);
        assert_eq!(refund["allocation"], json!({"line-1": 100000}));
    }
}

#[actix_web::test]
async fn test_later_mto_invoice_preserves_paid_rounding_delivery_and_deposit() {
    for mixed in [false, true] {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let shop = shop(&app, false).await;
        let (mut order, stocked_sku_id) = paid_order(&app, &owner, "mto-money").await;
        let sofa_ref = "STOREFRONT-MTO-MONEY";
        let sofa = made_to_order_sofa(&owner, sofa_ref, "Paid MTO sofa", "1000.00").await;
        let now = Utc::now();
        let promise = offer_to_order(&owner, &sofa, now).await;
        let mut stocked_line = order["lines"][0].take();
        stocked_line["fulfillment_promise"] = stocked_promise(now);
        let mto_line = json!({
            "external_line_id": "line-mto",
            "source_sku_id": sofa,
            "sku": sofa_ref,
            "title": "Paid MTO sofa",
            "quantity": 2,
            "unit_ex_minor_zar": 86956,
            "unit_ex_remainder_minor_zar": 1,
            "ex_minor_zar": 173913,
            "vat_minor_zar": 26087,
            "total_minor_zar": 200000,
            "fulfillment_promise": promise,
        });
        let kind = if mixed { "mixed" } else { "made_to_order" };
        order["fulfillment_promise"] = order_promise(kind, now, &promise);
        order["lines"] = if mixed {
            json!([mto_line, stocked_line])
        } else {
            json!([mto_line])
        };
        // What the stocked chair adds, in cents: before VAT, VAT, and both.
        let (ex, vat, total) = if mixed {
            (100000, 15000, 115000)
        } else {
            (0, 0, 0)
        };
        order["fulfillment"]["fee_ex_minor_zar"] = json!(10000);
        order["fulfillment"]["fee_vat_minor_zar"] = json!(1500);
        order["fulfillment"]["fee_total_minor_zar"] = json!(11500);
        order["totals"] = json!({
            "subtotal_ex_minor_zar": 173913 + ex,
            "tax_minor_zar": 27587 + vat,
            "delivery_ex_minor_zar": 10000,
            "delivery_tax_minor_zar": 1500,
            "delivery_total_minor_zar": 11500,
            "total_minor_zar": 211500 + total,
        });
        order["payment"]["amount_minor_zar"] = json!(211500 + total);
        let imported = import(&shop, &order).await;
        assert_eq!(imported["status"], "imported");
        let handoff = record(&app, "ops_commerce_orders", &imported["id"]);
        let kept = record(&app, "sales_orders", &handoff["sales_order_id"]);
        assert_eq!(kept["invoice_id"], Value::Null);
        assert_eq!(kept["awaiting_stock"], true);
        let place = text(&kept["location_id"]);
        let place = column(&app, "locations", "name", place);
        // Receive the paid MTO goods.
        put_on_hand(&app, &sofa, text(&place), "2", "100.00");

        // Database row order is not a paid line identity. Python reverses the loaded lines
        // and calls `_storefront_tax_snapshot`; here the sofa's stored line moves behind the
        // chair's, and the invoice below still gives each line its own paid amounts.
        app.sql(
            "UPDATE sales_order_lines SET created_at = created_at + interval '1 minute'
             WHERE sku_id = $1::uuid",
            &[&sofa],
        );
        let order_quantity = |quantity: i64| {
            let changed = app.sql(
                "UPDATE sales_order_lines SET qty = $2::int WHERE sku_id = $1::uuid",
                &[&sofa, &quantity.to_string()],
            );
            assert_eq!(changed, 1);
        };
        order_quantity(3);
        let invoice_path = format!("/api/v1/orders/{}/invoice", id(&kept));
        assert_eq!(post_empty(&owner, &invoice_path).await.status(), 409);
        assert_eq!(count_rows(&app, "tax_invoices"), 0);
        order_quantity(2);
        // The accepted money belongs to the order even if the current offer changes.
        let price = json!({"retail_inc_vat": "2300.00"});
        let sofa_path = format!("/api/v1/skus/{sofa}");
        owner.patch(&sofa_path, price).await.expect(200);
        let issued = post_empty(&owner, &invoice_path).await.expect(200);

        let invoice_id = text(&issued["invoice_id"]);
        let invoice = app.rows(
            "SELECT total_inc_vat::text AS total, amount_paid::text AS paid,
                    subtotal_ex_vat::text AS subtotal, vat_amount::text AS vat
             FROM tax_invoices WHERE id = $1::uuid",
            &[invoice_id],
        );
        let cents = |minor: i64| dec(&minor.to_string()) / dec("100");
        assert_eq!(decimal(&invoice[0]["total"]), cents(211500 + total));
        assert_eq!(decimal(&invoice[0]["paid"]), cents(211500 + total));
        assert_eq!(decimal(&invoice[0]["subtotal"]), cents(183913 + ex));
        assert_eq!(decimal(&invoice[0]["vat"]), cents(27587 + vat));
        let lines = app.rows(
            "SELECT sku_id, qty, unit_ex_vat::text AS unit, ex_vat::text AS ex,
                    vat_amount::text AS vat, inc_vat::text AS inc
             FROM invoice_lines WHERE invoice_id = $1::uuid",
            &[invoice_id],
        );
        assert_eq!(lines.len(), order["lines"].as_array().unwrap().len() + 1);
        let amounts = |sku_id: Value| {
            let line = lines.iter().find(|line| line["sku_id"] == sku_id).unwrap();
            ["ex", "vat", "inc"].map(|name| decimal(&line[name]))
        };
        let expected = ["1739.13", "260.87", "2000.00"].map(dec);
        assert_eq!(amounts(json!(sofa)), expected);
        let mto = lines.iter().find(|line| line["sku_id"] == sofa).unwrap();
        assert_eq!(mto["qty"], 2);
        assert_eq!(decimal(&mto["unit"]), dec("869.56"));
        if mixed {
            let expected = ["1000.00", "150.00", "1150.00"].map(dec);
            assert_eq!(amounts(json!(stocked_sku_id)), expected);
        }
        let expected = ["100.00", "15.00", "115.00"].map(dec);
        assert_eq!(amounts(Value::Null), expected);
        let receivable = app.rows(
            "SELECT sum(l.debit_zar - l.credit_zar)::text AS balance FROM journal_lines l
             JOIN accounts a ON a.id = l.account_id JOIN journal_entries e ON e.id = l.entry_id
             WHERE a.code = '1200' AND e.document_id IN ($1::uuid, $2::uuid)",
            &[id(&kept), invoice_id],
        );
        assert_eq!(decimal(&receivable[0]["balance"]), dec("0.00"));
        assert_eq!(post_empty(&owner, &invoice_path).await.status(), 409);
        assert_eq!(count_rows(&app, "tax_invoices"), 1);
    }
}

#[actix_web::test]
async fn test_machine_order_receipts_require_scoped_durable_handoff_and_order() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let shop = shop(&app, false).await;
    let (order, _) = paid_order(&app, &owner, "receipt").await;
    let accepted = import(&shop, &order).await;
    assert_eq!(accepted["status"], "imported");
    let handoff = record(&app, "ops_commerce_orders", &accepted["id"]);
    let external_id = text(&order["external_order_id"]);
    let path = format!("{PAID_ORDERS}/status");
    let ask = |ids: Vec<String>| json!({"external_order_ids": ids});
    let mine = || ask(vec![external_id.to_owned()]);
    let receipt =
        |status: &str| json!({"items": [{"external_order_id": external_id, "status": status}]});
    let request = ask(vec!["order-receipt-missing".into(), external_id.into()]);
    assert_eq!(
        shop.post(&path, request.clone()).await.expect(200),
        json!({
            "items": [
                {"external_order_id": "order-receipt-missing", "status": "missing"},
                {"external_order_id": external_id, "status": "imported"},
            ]
        })
    );
    assert_eq!(count_rows(&app, "sales_orders"), 1);
    assert_eq!(count_rows(&app, "tax_invoices"), 1);
    for (status, result) in [
        ("stock_conflict", "stock_conflict"),
        ("failed", "failed"),
        ("processing", "failed"),
    ] {
        app.sql(
            "UPDATE ops_commerce_orders SET status = $2 WHERE id = $1::uuid",
            &[id(&handoff), status],
        );
        assert_eq!(shop.post(&path, mine()).await.json(), receipt(result));
    }
    let now = record(&app, "ops_commerce_orders", &handoff["id"]);
    assert_eq!(now["payload_sha256"], handoff["payload_sha256"]);
    assert_eq!(now["payload"], handoff["payload"]);
    let duplicate = ask(vec![external_id.into(), external_id.into()]);
    assert_eq!(shop.post(&path, duplicate).await.status(), 422);
    let oversized = ask((0..501).map(|n| format!("order-{n}")).collect());
    assert_eq!(shop.post(&path, oversized).await.status(), 422);
    let staff = staff_of(&app, &shop, OWNER_EMAIL);
    assert_eq!(staff.post(&path, request).await.status(), 401);

    let other = app.add_team("other-receipt-company").to_string();
    let other_shop = shop_with(&app, |c| c.ops_commerce_company_id = other.clone());
    let other_shop = other_shop.await.with_header(COMPANY_HEADER, &other);
    let elsewhere = other_shop.post(&path, mine()).await;
    assert_eq!(elsewhere.json(), receipt("missing"));

    app.sql(
        "DELETE FROM ops_commerce_orders WHERE id = $1::uuid",
        &[id(&handoff)],
    );
    record(&app, "sales_orders", &handoff["sales_order_id"]);
    let lost = shop.post(&path, mine()).await;
    assert_eq!(lost.json(), receipt("missing"));
}

#[actix_web::test]
async fn test_maintenance_fence_retries_machine_calls_without_any_business_writes() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let shop = shop(&app, false).await;
    let (order, _) = paid_order(&app, &owner, "maintenance").await;
    let counts = || {
        [
            "ops_commerce_orders",
            "ops_commerce_refunds",
            "ops_commerce_refund_events",
            "ops_commerce_acknowledgements",
            "ops_commerce_fulfillment_events",
            "sales_orders",
            "tax_invoices",
            "journal_entries",
        ]
        .map(|table| count_rows(&app, table))
    };
    let before = counts();
    app.sql("UPDATE teams SET status = 'maintenance'", &[]);
    let refund_event = json!({
        "provider_refund_id": "maintenance-refund",
        "event_source": "webhook",
        "referenced_capture_id": "maintenance-capture",
        "event_timestamp": "2026-11-14T12:00:00Z",
        "amount_minor": 100,
        "currency_code": "ZAR",
        "result_code": "success",
        "outcome": "succeeded",
        "canonical_sha256": "a".repeat(64),
        "signature_verified": true,
    });
    let outcome = "refund-commands/00000000-0000-0000-0000-000000000011/outcome";
    let events = json!({"event_ids": ["00000000-0000-0000-0000-000000000012"]});
    for (method, route, body) in [
        (Method::GET, "products", None),
        (Method::GET, "checkout-safety", None),
        (Method::POST, "orders", Some(order)),
        (Method::GET, "refund-commands", None),
        (Method::POST, outcome, Some(json!({"status": "pending"}))),
        (Method::POST, "fulfillment-events/ack", Some(events)),
        (Method::POST, "refund-events", Some(refund_event)),
    ] {
        let mut request = shop.request(method, &format!("{MACHINE}/{route}"));
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = request.send().await;
        assert_eq!(response.status(), 503, "{route}: {}", response.text());
    }
    assert_eq!(counts(), before);
}

#[actix_web::test]
async fn test_late_already_paid_order_is_recorded_after_sku_archive() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let shop = shop(&app, false).await;
    let (order, sku_id) = paid_order(&app, &owner, "archive-late").await;
    app.sql(
        "UPDATE skus SET is_archived = true WHERE id = $1::uuid",
        &[&sku_id],
    );
    let first = import(&shop, &order).await;
    let replay = shop.post(PAID_ORDERS, order).await.expect(200);
    assert_eq!(first["id"], replay["id"]);
    assert_eq!(count_rows(&app, "ops_commerce_orders"), 1);
    assert_eq!(column(&app, "skus", "is_archived", &sku_id), "true");
}

#[actix_web::test]
async fn malformed_capture_offsets_leave_the_paid_order_unrecorded() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let shop = shop(&app, false).await;
    let (order, sku_id) = paid_order(&app, &owner, "capture-offset").await;
    let snapshot = || {
        let counts = [
            "ops_commerce_orders",
            "sales_orders",
            "tax_invoices",
            "journal_entries",
            "ops_commerce_acknowledgements",
        ]
        .map(|table| count_rows(&app, table));
        (counts, on_hand(&app, &sku_id))
    };
    let before = snapshot();
    for at in [
        "2026-09-28T18:00:00+02:99",
        "2026-09-28T18:00:00+02:00trailing",
    ] {
        let mut bad = order.clone();
        bad["payment"]["captured_at"] = json!(at);
        let refused = shop.post(PAID_ORDERS, bad).await.expect(422);
        let reason = "unexpected extra characters at the end of the input";
        assert_eq!(
            refused["detail"],
            json!([{
                "type": "datetime_from_date_parsing",
                "loc": ["body", "payment", "captured_at"],
                "msg": format!("Input should be a valid datetime or date, {reason}"),
                "input": at,
                "ctx": {"error": reason}
            }])
        );
        assert_eq!(snapshot(), before);
    }
    assert_eq!(import(&shop, &order).await["status"], "imported");
    assert_eq!(on_hand(&app, &sku_id), [1.0]);
}

#[actix_web::test]
async fn malformed_stock_report_offset_preserves_the_previous_report() {
    let app = TestApp::new().await;
    let shop = shop(&app, false).await;
    let path = format!("{MACHINE}/stock-requests");
    let sku = Uuid::new_v4();
    let report = |waiting: i64, at: &str| {
        json!({"items": [{
            "source_sku_id": sku, "waiting": waiting, "oldest_at": at
        }]})
    };
    shop.put(&path, report(3, "2026-03-04T05:06:07+02:00"))
        .await
        .expect(200);
    let rows = || app.rows("SELECT * FROM storefront_stock_request_reports", &[]);
    let before = rows();
    assert!(!before.is_empty());
    let refused = shop
        .put(&path, report(1, "2026-03-04T05:06:07+02:99"))
        .await
        .expect(422);
    assert_eq!(
        refused["detail"][0]["loc"],
        json!(["body", "items", 0, "oldest_at"])
    );
    assert_eq!(refused["detail"][0]["type"], "datetime_from_date_parsing");
    assert_eq!(rows(), before);
}

#[actix_web::test]
async fn test_paid_order_captured_in_locked_books_period_is_retryable_and_writes_nothing() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let shop = shop(&app, false).await;
    let (mut order, _) = paid_order(&app, &owner, "books-locked").await;
    // Half past midnight on 1 September in the shop.
    order["payment"]["captured_at"] = json!("2026-08-31T22:30:00Z");
    let period = create_books_period(&owner, "2026-09-01", "2026-09-30").await;
    let lock = format!("/api/v1/books-periods/{}/lock", id(&period));
    post_empty(&owner, &lock).await.expect(200);

    let counts = || {
        ["sales_orders", "ops_commerce_orders", "journal_entries"]
            .map(|table| count_rows(&app, table))
    };
    let before = counts();
    let refused = shop.post(PAID_ORDERS, order).await;
    // 503, not 409: the storefront retries with backoff instead of marking it terminal.
    assert_eq!(refused.status(), 503, "{}", refused.text());
    assert_eq!(counts(), before);
}

/// The shop enforces the rule before payment; a paid order is always recorded.
#[actix_web::test]
async fn test_paid_order_imports_even_when_its_quantity_breaks_the_selling_rule() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let shop = shop(&app, false).await;
    let (order, sku_id) = paid_order(&app, &owner, "sell-rule").await;
    set_sell_rule(&app, &sku_id, 2, 4);
    import(&shop, &order).await;
    let lines = app.rows(
        "SELECT qty FROM sales_order_lines WHERE sku_id = $1::uuid",
        &[&sku_id],
    );
    assert_eq!(lines, [json!({"qty": 1})]);
}

#[actix_web::test]
async fn late_acknowledgement_failure_rolls_back_invoice_and_components_then_retries_once() {
    use crate::support::factories::skus::{opening_sku, put_bom};

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let shop = shop(&app, false).await;
    let (order, parent) = paid_order(&app, &owner, "atomic-kit").await;
    let location = app.location_id(&owner, "Kramerville").await;
    let table = opening_sku(&owner, "ATOMIC-TABLE", &location, 2, "200.00", None).await;
    let chair = opening_sku(&owner, "ATOMIC-CHAIR", &location, 4, "50.00", None).await;
    put_bom(&owner, &parent, &[(id(&table), 1), (id(&chair), 2)]).await;
    let component_rows = || {
        app.rows(
            "SELECT sku_id, on_hand::float8 AS units FROM bin_stock
             WHERE sku_id IN ($1::uuid, $2::uuid) ORDER BY sku_id",
            &[id(&table), id(&chair)],
        )
    };
    let components_before = component_rows();
    let audit_before = count_rows(&app, "unit_cost_audit");
    let journals_before = count_rows(&app, "journal_entries");
    app.sql(
        "ALTER TABLE ops_commerce_acknowledgements
         ADD CONSTRAINT fixture_reject_late_ack CHECK (false) NOT VALID",
        &[],
    );
    let failed = shop.post(PAID_ORDERS, order.clone()).await.expect(202);
    assert_eq!(failed["status"], "failed");
    assert_eq!(failed["failure_code"], "handoff_processing_failed");
    assert_eq!(count_rows(&app, "sales_orders"), 1);
    assert_eq!(count_rows(&app, "tax_invoices"), 0);
    assert_eq!(count_rows(&app, "ops_commerce_acknowledgements"), 0);
    assert_eq!(count_rows(&app, "unit_cost_audit"), audit_before);
    assert_eq!(count_rows(&app, "journal_entries"), journals_before + 1);
    assert_eq!(component_rows(), components_before);
    assert!(record(&app, "sales_orders", &failed["sales_order_id"])["invoice_id"].is_null());

    app.sql(
        "ALTER TABLE ops_commerce_acknowledgements DROP CONSTRAINT fixture_reject_late_ack",
        &[],
    );
    let imported = shop.post(PAID_ORDERS, order.clone()).await.expect(200);
    assert_eq!(imported["status"], "imported");
    assert_eq!(imported["id"], failed["id"]);
    assert_eq!(imported["payment_journal_id"], failed["payment_journal_id"]);
    assert_eq!(shop.post(PAID_ORDERS, order).await.expect(200), imported);
    assert_eq!(count_rows(&app, "sales_orders"), 1);
    assert_eq!(count_rows(&app, "tax_invoices"), 1);
    assert_eq!(count_rows(&app, "ops_commerce_acknowledgements"), 1);
    assert_eq!(count_rows(&app, "unit_cost_audit"), audit_before + 2);
    assert_eq!(on_hand(&app, id(&table)), [1.0]);
    assert_eq!(on_hand(&app, id(&chair)), [2.0]);
}

#[actix_web::test]
async fn storefront_capture_and_replay_over_loopback_reject_wrong_host() {
    use actix_web::HttpServer;
    use firstout_backend::{app, state::AppState};

    let fixture = TestApp::new().await;
    let owner = fixture.owner().await;
    let (order, sku_id) = paid_order(&fixture, &owner, "http-smoke").await;
    let company = fixture.team_id().to_string();
    let mut config = fixture.state().config().clone();
    config.ops_commerce_token = "storefront-loopback-fixture".into();
    config.ops_commerce_company_id = company.clone();
    config.ops_commerce_allowed_host = "test".into();
    let state = AppState::new(
        config,
        fixture.state().ports().clone(),
        fixture.state().db().clone(),
    );
    let server = HttpServer::new(move || app::create(state.clone()))
        .workers(1)
        .bind(("127.0.0.1", 0))
        .unwrap();
    let endpoint = format!("http://{}{PAID_ORDERS}", server.addrs()[0]);
    let server = server.run();
    let handle = server.handle();
    actix_web::rt::spawn(server);
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let send = |host: &str| {
        client
            .post(&endpoint)
            .header(reqwest::header::HOST, host)
            .header(COMPANY_HEADER, &company)
            .bearer_auth("storefront-loopback-fixture")
            .json(&order)
            .send()
    };

    let denied = send("wrong.example.test").await.unwrap();
    assert_eq!(denied.status(), 403);
    assert_eq!(
        denied.json::<Value>().await.unwrap()["detail"],
        "Wrong operational host"
    );
    assert_eq!(count_rows(&fixture, "ops_commerce_orders"), 0);
    let created = send("test").await.unwrap();
    assert_eq!(created.status(), 201);
    let first: Value = created.json().await.unwrap();
    let replay = send("test").await.unwrap();
    handle.stop(false).await;
    assert_eq!(replay.status(), 200);
    assert_eq!(replay.json::<Value>().await.unwrap(), first);
    assert_eq!(first["status"], "imported");
    assert_eq!(count_rows(&fixture, "tax_invoices"), 1);
    assert_eq!(count_rows(&fixture, "ops_commerce_acknowledgements"), 1);
    assert_eq!(on_hand(&fixture, &sku_id), [1.0]);
}

#[actix_web::test]
async fn unreadable_import_response_keeps_capture_invoice_and_acknowledgement_committed() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let shop = shop(&app, false).await;
    let (order, sku_id) = paid_order(&app, &owner, "response-read").await;

    // Keep the row visible to the transaction that imported it, but refuse its first
    // post-commit read. The fixture owner can still inspect the durable writes.
    app.sql(
        "CREATE FUNCTION fixture_allow_handoff_write() RETURNS trigger LANGUAGE plpgsql
         AS $$ BEGIN
           PERFORM set_config('fixture.visible_handoff', '1', true);
           RETURN NEW;
         END; $$",
        &[],
    );
    app.sql(
        "CREATE TRIGGER fixture_allow_handoff_write BEFORE UPDATE ON ops_commerce_orders
         FOR EACH ROW WHEN (OLD.status <> 'imported' AND NEW.status = 'imported')
         EXECUTE FUNCTION fixture_allow_handoff_write()",
        &[],
    );
    app.sql(
        "CREATE POLICY fixture_refuse_response ON ops_commerce_orders AS RESTRICTIVE FOR SELECT
         USING (status <> 'imported' OR current_setting('fixture.visible_handoff', true) = '1')",
        &[],
    );
    let refused = shop.post(PAID_ORDERS, order.clone()).await;
    assert_eq!(refused.status(), 404);
    assert_eq!(refused.detail(), "Storefront handoff not found");
    assert_eq!(count_rows(&app, "sales_orders"), 1);
    assert_eq!(count_rows(&app, "tax_invoices"), 1);
    assert_eq!(count_rows(&app, "ops_commerce_acknowledgements"), 1);
    assert_eq!(on_hand(&app, &sku_id), [1.0]);
    let stored = app.rows(
        "SELECT id, payment_journal_id, status FROM ops_commerce_orders",
        &[],
    );
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0]["status"], "imported");

    app.sql(
        "DROP POLICY fixture_refuse_response ON ops_commerce_orders",
        &[],
    );
    let replayed = shop.post(PAID_ORDERS, order).await.expect(200);
    assert_eq!(replayed["id"], stored[0]["id"]);
    assert_eq!(
        replayed["payment_journal_id"],
        stored[0]["payment_journal_id"]
    );
    assert_eq!(count_rows(&app, "tax_invoices"), 1);
    assert_eq!(count_rows(&app, "ops_commerce_acknowledgements"), 1);
    assert_eq!(on_hand(&app, &sku_id), [1.0]);
}

/// Python commits the status and its event, then reads the order again for the response.
#[actix_web::test]
async fn unreadable_collection_response_keeps_the_status_and_its_event_committed() {
    let app = TestApp::new().await;
    let shop = shop(&app, false).await;
    let owner = staff_of(&app, &shop, OWNER_EMAIL);
    let (mut order, _) = paid_order(&app, &owner, "collection-read").await;
    order["fulfillment"]["type"] = json!("collection");
    let handoff = import(&shop, &order).await;

    // As above: the writing transaction still sees its row, the one after it does not.
    app.sql(
        "CREATE FUNCTION fixture_allow_collection_write() RETURNS trigger LANGUAGE plpgsql
         AS $$ BEGIN
           PERFORM set_config('fixture.visible_handoff', '1', true);
           RETURN NEW;
         END; $$",
        &[],
    );
    app.sql(
        "CREATE TRIGGER fixture_allow_collection_write BEFORE UPDATE ON ops_commerce_orders
         FOR EACH ROW EXECUTE FUNCTION fixture_allow_collection_write()",
        &[],
    );
    app.sql(
        "CREATE POLICY fixture_refuse_collection_response ON ops_commerce_orders
         AS RESTRICTIVE FOR SELECT USING (fulfillment_status = 'confirmed'
           OR current_setting('fixture.visible_handoff', true) = '1')",
        &[],
    );
    let path = format!("{HANDOFFS}/{}/collection-status", id(&handoff));
    let ready = || json!({"status": "ready_for_collection"});
    let unread = owner.patch(&path, ready()).await;
    assert_eq!(unread.status(), 500, "{}", unread.text());
    let stored = record(&app, "ops_commerce_orders", &handoff["id"]);
    assert_eq!(stored["fulfillment_status"], "ready_for_collection");
    assert_eq!(stored["fulfillment_revision"], 1);
    assert_eq!(count_rows(&app, "ops_commerce_fulfillment_events"), 1);

    app.sql(
        "DROP POLICY fixture_refuse_collection_response ON ops_commerce_orders",
        &[],
    );
    let retried = owner.patch(&path, ready()).await.expect(200);
    assert_eq!(retried["fulfillment_status"], "ready_for_collection");
    assert_eq!(retried["fulfillment_revision"], 1);
    assert_eq!(count_rows(&app, "ops_commerce_fulfillment_events"), 1);
}

/// The date is a field rule, so it is reported beside other faults and before the duplicates.
#[actix_web::test]
async fn stock_report_lists_implausible_dates_beside_other_faults() {
    let app = TestApp::new().await;
    let shop = shop(&app, false).await;
    let path = format!("{MACHINE}/stock-requests");
    let sku = Uuid::new_v4();
    let item = |waiting: i64, oldest_at: &str| json!({"source_sku_id": sku, "waiting": waiting, "oldest_at": oldest_at});
    let (good, old) = ("2026-08-01T10:00:00Z", "2019-08-01T10:00:00Z");
    let report = json!({"items": [item(3, good)]});
    shop.put(&path, report).await.expect(200);
    let before = app.rows("SELECT * FROM storefront_stock_request_reports", &[]);

    let date = "Value error, oldest_at must be between 2020 and now";
    for (items, faults) in [
        (
            json!([item(0, old)]),
            json!([
                [
                    0,
                    "waiting",
                    "Input should be greater than or equal to 1",
                    0
                ],
                [0, "oldest_at", date, old]
            ]),
        ),
        (
            json!([item(1, good), item(1, old)]),
            json!([[1, "oldest_at", date, old]]),
        ),
    ] {
        let refused = shop.put(&path, json!({"items": items})).await.expect(422);
        let found: Vec<_> = refused["detail"]
            .as_array()
            .unwrap()
            .iter()
            .map(|fault| {
                let at = |index: usize| fault["loc"][index].clone();
                assert_eq!([at(0), at(1)], ["body", "items"]);
                json!([at(2), at(3), fault["msg"], fault["input"]])
            })
            .collect();
        assert_eq!(json!(found), faults);
    }
    assert_eq!(
        app.rows("SELECT * FROM storefront_stock_request_reports", &[]),
        before
    );
}

/// Python leaves this to the column default: the shop's prices include VAT, and the order and
/// its invoice print them so.
#[actix_web::test]
async fn paid_orders_and_their_invoices_show_prices_including_vat() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let shop = shop(&app, false).await;
    let (order, _) = paid_order(&app, &owner, "vat-basis").await;
    let handoff = import(&shop, &order).await;
    let sales_order = record(&app, "sales_orders", &handoff["sales_order_id"]);
    assert_eq!(sales_order["prices_include_vat"], true);
    let invoice = record(&app, "tax_invoices", &sales_order["invoice_id"]);
    assert_eq!(invoice["prices_include_vat"], true);
}

/// Block one real request at its marked PostgreSQL read in this test's disposable database.
pub(super) struct StorefrontPause(crate::support::factories::concurrency::RowLock);

impl StorefrontPause {
    const NAME: &str = "storefront-checkpoint-fixture";
    const TOKEN: &str = "storefront-checkpoint-test-token";

    pub(super) async fn arm(app: &TestApp, policy: &str) -> (Self, Client) {
        use firstout_backend::{app::InProcess, infrastructure::db::Db, state::AppState};

        app.sql(
            "CREATE FUNCTION fixture_pause_storefront() RETURNS boolean VOLATILE
             LANGUAGE plpgsql AS $$ BEGIN
                 PERFORM pg_advisory_xact_lock(hashtext('storefront-checkpoint-fixture'));
                 RETURN true;
             END; $$",
            &[],
        );
        app.sql(policy, &[]);
        let lock = crate::support::factories::concurrency::RowLock::hold_as_written(
            app,
            "SELECT pg_advisory_xact_lock(hashtext($1))",
            Self::NAME,
        );

        let mut url = reqwest::Url::parse(&app.app_url()).unwrap();
        url.query_pairs_mut()
            .append_pair("application_name", Self::NAME);
        let mut config = app.state().config().clone();
        config.ops_commerce_token = Self::TOKEN.into();
        config.ops_commerce_company_id = app.team_id().to_string();
        config.ops_commerce_allowed_host = "test".into();
        let state = AppState::new(
            config,
            app.state().ports().clone(),
            Db::new(url.as_str(), 2, None),
        );
        let client = Client::new(InProcess::new(state).await)
            .with_bearer(Self::TOKEN)
            .with_header(COMPANY_HEADER, &app.team_id().to_string());
        (Self(lock), client)
    }

    pub(super) async fn blocked(&self, app: &TestApp) {
        actix_web::rt::time::timeout(std::time::Duration::from_secs(10), async {
            loop {
                let waiting = app.value(
                    "SELECT to_jsonb(EXISTS (
                         SELECT 1 FROM pg_stat_activity
                         WHERE datname = current_database() AND application_name = $1
                             AND wait_event_type = 'Lock' AND wait_event = 'advisory'
                     )) AS value",
                    &[Self::NAME],
                );
                if waiting == true {
                    return;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the request should reach the marked post-commit read");
    }

    pub(super) fn release(self) {
        self.0.release();
    }
}

#[actix_web::test]
async fn expired_storefront_claim_cannot_rewrite_an_invoiced_order() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let machine = shop(&app, false).await;
    let (order, sku) = paid_order(&app, &owner, "expired-claim").await;
    let preferred = app.location_id(&owner, "Kramerville").await;
    let alternate = app.location_id(&owner, "Bedfordview").await;
    app.sql(
        "INSERT INTO team_settings (id, team_id, vat_rate, home_currency, default_receive_location_id)
         VALUES (gen_random_uuid(), $1::uuid, 0.15, 'ZAR', $2::uuid)
         ON CONFLICT (team_id) DO UPDATE
         SET default_receive_location_id = EXCLUDED.default_receive_location_id",
        &[&app.team_id().to_string(), &preferred],
    );
    app.fakes().clock.freeze("2026-12-19T12:00:00Z");
    set_on_hand(&app, &sku, 0);
    let captured = machine.post(PAID_ORDERS, order.clone()).await.expect(202);
    assert_eq!(captured["status"], "stock_conflict");
    set_on_hand(&app, &sku, 1);
    put_on_hand(&app, &sku, "Bedfordview", "1", "200.00");
    let (pause, delayed) = StorefrontPause::arm(
        &app,
        "CREATE POLICY fixture_pause_selection ON locations AS RESTRICTIVE FOR SELECT
         USING (CASE WHEN current_setting('application_name') = 'storefront-checkpoint-fixture'
                     THEN fixture_pause_storefront() ELSE true END)",
    )
    .await;
    let first = actix_web::rt::spawn({
        let order = order.clone();
        async move { delayed.post(PAID_ORDERS, order).await }
    });
    pause.blocked(&app).await;
    let processing = machine.post(PAID_ORDERS, order.clone()).await.expect(202);
    assert_eq!(processing["status"], "processing");
    assert_eq!(processing["attempt_count"], 2);

    app.fakes().clock.advance(chrono::TimeDelta::minutes(3));
    let winner = machine.post(PAID_ORDERS, order).await.expect(200);
    assert_eq!(winner["status"], "imported");
    assert_eq!(winner["attempt_count"], 3);
    let sales_order = &winner["sales_order_id"];
    let before_resume = record(&app, "sales_orders", sales_order);
    pause.release();

    assert_eq!(before_resume["location_id"], preferred);
    assert_eq!(before_resume["awaiting_stock"], false);

    let replay = first.await.unwrap().expect(200);
    assert_eq!(replay, winner);
    let after_resume = record(&app, "sales_orders", sales_order);
    assert_eq!(after_resume["location_id"], preferred);
    assert_eq!(after_resume["awaiting_stock"], false);
    assert_eq!(after_resume["invoice_id"], before_resume["invoice_id"]);
    assert_eq!(count_rows(&app, "tax_invoices"), 1);
    assert_eq!(count_rows(&app, "ops_commerce_acknowledgements"), 1);
    assert_eq!(
        app.value(
            "SELECT to_jsonb(count(*)) AS value FROM journal_entries WHERE source = 'storefront'",
            &[],
        ),
        1,
    );
    assert_eq!(
        app.value(
            "SELECT to_jsonb(COALESCE((
                SELECT on_hand::float8 FROM location_stock
                WHERE sku_id = $1::uuid AND location_id = $2::uuid
             ), 0)) AS value",
            &[&sku, &preferred],
        ),
        0.0
    );
    assert_eq!(
        crate::support::factories::stock::on_hand(&owner, &sku, &alternate).await,
        1.0
    );
}
