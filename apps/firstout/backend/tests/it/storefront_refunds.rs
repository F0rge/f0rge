//! Refunds of paid storefront orders: staff ask, the payment provider decides, Firstout's
//! books follow the verified outcome once.

use actix_web::rt::spawn;
use chrono::{TimeDelta, Utc};
use firstout_backend::application::roles;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, OWNER_EMAIL, Response, TestApp,
    factories::{
        concurrency::RowLock,
        ledger::{list, post_empty},
        photos::sha256,
        rows::{business_with_owner, insert},
        skus::id,
        storefront::{
            HANDOFFS, PAID_ORDERS, count_rows, iso, mixed_order, offer_to_order, order_promise,
            paid_order, shop, staff_of,
        },
        values::{dec, decimal, text},
    },
    row,
};

const COMMANDS: &str = "/api/v1/ops-commerce/v1/refund-commands";
const EVENTS: &str = "/api/v1/ops-commerce/v1/refund-events";
const BOOKS: &str = "books@example.com";
/// What the provider calls the payment of `paid_order(.., "748")`.
const CAPTURE: &str = "gateway-ref-748-001";

/// A paid order the import has accepted.
struct Paid {
    app: TestApp,
    shop: Client,
    owner: Client,
    order: Value,
    handoff: Value,
    /// The chair, two in stock before the order.
    sku_id: String,
}

impl Paid {
    /// Python's `_import_stocked_handoff`: invoiced at once.
    async fn stocked() -> Self {
        Self::import(async |app, owner| paid_order(app, owner, "748").await).await
    }

    /// Python's `_import_uninvoiced_handoff`: made to order, so it waits for its goods.
    async fn made_to_order() -> Self {
        let paid = Self::import(async |app, owner| {
            let (mut order, sku_id) = paid_order(app, owner, "748").await;
            promise_to_make(owner, &mut order, &sku_id).await;
            (order, sku_id)
        });
        let paid = paid.await;
        assert_eq!(
            paid.handoff["lines"],
            json!([{
                "external_line_id": "line-1",
                "title": "Storefront chair 748",
                "sku": "STOREFRONT-CHAIR-748",
                "quantity": 1,
                "unit_ex_minor_zar": 100000,
                "total_minor_zar": 115000,
            }])
        );
        assert_eq!(paid.sales_order()["invoice_id"], Value::Null);
        paid
    }

    /// Python's `_import_mixed_uninvoiced_handoff`: the chair is held, a sofa is awaited.
    async fn mixed() -> Self {
        Self::import(async |app, owner| {
            let (sofa, name) = (
                "STOREFRONT-MTO-REFUND-754",
                "Storefront made-to-order refund sofa",
            );
            let (order, chair, _) = mixed_order(app, owner, "748", sofa, name).await;
            (order, chair)
        })
        .await
    }

    async fn import(make: impl AsyncFnOnce(&TestApp, &Client) -> (Value, String)) -> Self {
        let app = TestApp::new().await;
        let shop = shop(&app, false).await;
        let owner = staff_of(&app, &shop, OWNER_EMAIL);
        let (order, sku_id) = make(&app, &owner).await;
        let handoff = shop.post(PAID_ORDERS, order.clone()).await.expect(201);
        assert_eq!(handoff["status"], "imported");
        Self {
            app,
            shop,
            owner,
            order,
            handoff,
            sku_id,
        }
    }

    fn staff(&self, email: &str) -> Client {
        staff_of(&self.app, &self.shop, email)
    }

    fn path(&self) -> String {
        format!("{HANDOFFS}/{}/refunds", id(&self.handoff))
    }

    /// A staff request for a refund under a new key; `details` says of what.
    async fn ask(&self, staff: &Client, details: Value) -> Response {
        let mut body = json!({"idempotency_key": Uuid::new_v4()});
        for (name, value) in details.as_object().unwrap() {
            body[name] = value.clone();
        }
        staff.post(&self.path(), body).await
    }

    async fn status(&self, staff: &Client) -> Value {
        staff.get(&self.path()).await.expect(200)
    }

    async fn report(&self, event: &Value) -> Value {
        self.shop.post(EVENTS, event.clone()).await.expect(200)
    }

    /// The sales order as stored, money as text.
    fn sales_order(&self) -> Value {
        self.one(
            "SELECT status, invoice_id, location_id, amount_paid::text AS amount_paid
             FROM sales_orders WHERE id = $1::uuid",
            text(&self.handoff["sales_order_id"]),
        )
    }

    fn stored_handoff(&self) -> Value {
        self.one(
            "SELECT * FROM ops_commerce_orders WHERE id = $1::uuid",
            id(&self.handoff),
        )
    }

    fn refund(&self, refund_id: &Value) -> Value {
        let query = "SELECT * FROM ops_commerce_refunds WHERE id = $1::uuid";
        self.one(query, text(refund_id))
    }

    fn one(&self, query: &str, id: &str) -> Value {
        let mut rows = self.app.rows(query, &[id]);
        assert_eq!(rows.len(), 1, "{query}");
        rows.remove(0)
    }

    /// Chairs on hand where the order is served from.
    fn chairs(&self) -> Value {
        self.app.value(
            "SELECT to_jsonb(s.on_hand::float8) AS value FROM location_stock s
             JOIN sales_orders o ON o.location_id = s.location_id
             WHERE o.id = $1::uuid AND s.sku_id = $2::uuid",
            &[text(&self.handoff["sales_order_id"]), &self.sku_id],
        )
    }

    /// Journals posted for refunds.
    fn journals_of(&self, refund_id: &Value) -> usize {
        let query = "SELECT id FROM journal_entries
                     WHERE document_id = $1::uuid AND source = 'storefront_refund'";
        self.app.rows(query, &[text(refund_id)]).len()
    }
}

async fn promise_to_make(owner: &Client, order: &mut Value, sku_id: &str) {
    let now = Utc::now();
    let promise = offer_to_order(owner, sku_id, now).await;
    order["fulfillment_promise"] = order_promise("made_to_order", now, &promise);
    order["lines"][0]["fulfillment_promise"] = promise;
}

/// Python's `_provider_event`: the provider paid `amount` back. `told_apart_by` gives the
/// event an identity of its own where the same refund is reported twice.
fn provider_event(
    provider_refund_id: &str,
    capture_id: &str,
    amount: i64,
    request_id: Option<&Value>,
    told_apart_by: Option<&str>,
) -> Value {
    let usual = format!("{provider_refund_id}:{capture_id}:{amount}");
    json!({
        "request_id": request_id,
        "provider_refund_id": provider_refund_id,
        "event_source": "response",
        "referenced_capture_id": capture_id,
        "event_timestamp": iso(Utc::now()),
        "amount_minor": amount,
        "currency_code": "ZAR",
        "result_code": "000.000.000",
        "outcome": "succeeded",
        "canonical_sha256": sha256(told_apart_by.unwrap_or(&usual).as_bytes()),
        "signature_verified": true,
    })
}

#[actix_web::test]
async fn malformed_refund_offsets_leave_the_request_available_for_a_valid_event() {
    let paid = Paid::made_to_order().await;
    let requested = paid
        .ask(&paid.staff(BOOKS), json!({"amount_minor": 57500}))
        .await
        .expect(200);
    let request_id = &requested["id"];
    let event = provider_event("refund-offset", CAPTURE, 57500, Some(request_id), None);
    let snapshot = || {
        (
            paid.refund(request_id),
            paid.sales_order(),
            count_rows(&paid.app, "ops_commerce_refund_events"),
            paid.journals_of(request_id),
        )
    };
    let before = snapshot();
    for at in ["2026-10-01T10:00:00+02:99", "2026-10-01T10:00:00+02:00x"] {
        let mut bad = event.clone();
        bad["event_timestamp"] = json!(at);
        let refused = paid.shop.post(EVENTS, bad).await.expect(422);
        assert_eq!(
            refused["detail"][0]["loc"],
            json!(["body", "event_timestamp"])
        );
        assert_eq!(refused["detail"][0]["type"], "datetime_from_date_parsing");
        assert_eq!(refused["detail"][0]["input"], at);
        assert_eq!(snapshot(), before);
    }
    assert_eq!(paid.report(&event).await["status"], "succeeded");
    assert_eq!(paid.journals_of(request_id), 1);
    assert_eq!(paid.sales_order()["amount_paid"], "575.00");
}

#[actix_web::test]
async fn test_books_refund_command_records_verified_partial_refund_once() {
    let paid = Paid::made_to_order().await;
    let books = paid.staff(BOOKS);
    let external_order_id = &paid.order["external_order_id"];

    let handoffs = books.get(HANDOFFS).await.expect(200);
    let line = &handoffs["items"][0]["lines"][0];
    assert_eq!(line["external_line_id"], "line-1");
    let requested = paid.ask(&books, json!({"amount_minor": 57500})).await;
    let requested = requested.expect(200);
    let request_id = &requested["id"];
    assert_eq!(requested["status"], "requested");

    assert_eq!(
        paid.status(&books).await["line_balances"],
        json!([{
            "external_line_id": "line-1",
            "title": "Storefront chair 748",
            "sku": "STOREFRONT-CHAIR-748",
            "original_quantity": 1,
            "remaining_quantity": 1,
            "original_amount_minor": 115000,
            "remaining_amount_minor": 57500,
        }])
    );

    let commands = paid.shop.get(COMMANDS).await.expect(200);
    let command = row(&commands["items"], "request_id", text(request_id));
    assert_eq!(command["handoff_id"], paid.handoff["id"]);
    assert_eq!(command["external_order_id"], *external_order_id);
    assert_eq!(command["original_transaction_id"], CAPTURE);
    assert_eq!(command["amount_minor"], 57500);

    let outcome = format!("{COMMANDS}/{}/outcome", text(request_id));
    let dispatching = paid.shop.post(&outcome, json!({"status": "dispatching"}));
    assert_eq!(dispatching.await.expect(200)["status"], "dispatching");

    let refund = "refund-partial-754";
    let event = provider_event(refund, CAPTURE, 57500, Some(request_id), None);
    let accepted = paid.report(&event).await;
    assert_eq!(accepted["status"], "succeeded");
    assert_eq!(accepted["provider_outcome"], "succeeded");
    assert_eq!(accepted["request_id"], *request_id);
    assert_eq!(accepted["external_order_id"], *external_order_id);

    assert_eq!(paid.report(&event).await["duplicate"], true);
    assert_eq!(paid.sales_order()["amount_paid"], "575.00");
    let stored = paid.refund(request_id);
    assert_eq!(stored["provider_amount_minor"], 57500);
    assert_ne!(stored["financial_journal_id"], Value::Null);
    assert_eq!(paid.journals_of(request_id), 1);

    let reason = Some("same-provider-id-conflicting-amount");
    let conflicting = provider_event(refund, CAPTURE, 58000, Some(request_id), reason);
    let conflict = paid.report(&conflicting).await;
    assert_eq!(conflict["status"], "needs_review");
    assert_eq!(conflict["request_id"], Value::Null);
    let stored = paid.refund(request_id);
    assert_eq!(stored["provider_amount_minor"], 57500);
    assert_eq!(stored["provider_outcome"], "succeeded");
    assert_eq!(count_rows(&paid.app, "ops_commerce_refund_events"), 2);
}

#[actix_web::test]
async fn test_out_of_band_success_does_not_claim_an_unbound_staff_intent() {
    let paid = Paid::made_to_order().await;
    let books = paid.staff(BOOKS);
    let requested = paid.ask(&books, json!({"amount_minor": 50000})).await;
    let local_request_id = requested.expect(200)["id"].clone();

    let event = provider_event("refund-out-of-band-754", CAPTURE, 50000, None, None);
    let recorded = paid.report(&event).await;
    assert_eq!(recorded["status"], "needs_review");
    assert_eq!(recorded["provider_outcome"], "succeeded");
    assert_ne!(recorded["request_id"], local_request_id);
    assert_eq!(
        recorded["external_order_id"],
        paid.order["external_order_id"]
    );

    let local = paid.refund(&local_request_id);
    assert_eq!(local["request_origin"], "staff");
    assert_eq!(local["provider_refund_id"], Value::Null);
    assert_ne!(local["requested_by_user_id"], Value::Null);
    let provider = paid.refund(&recorded["request_id"]);
    assert_eq!(provider["request_origin"], "provider");
    assert_eq!(provider["requested_by_user_id"], Value::Null);
    assert_eq!(provider["status"], "needs_review");
    assert_ne!(provider["financial_journal_id"], Value::Null);
    assert_eq!(paid.sales_order()["amount_paid"], "650.00");
}

#[actix_web::test]
async fn test_invoiced_refund_is_bounded_by_completed_return_credit_note() {
    let paid = Paid::stocked().await;
    let order = paid.sales_order();
    let invoice_id = text(&order["invoice_id"]);
    assert_eq!(order["amount_paid"], "1150.00");
    let invoice_lines = paid.app.rows(
        "SELECT id FROM invoice_lines WHERE invoice_id = $1::uuid",
        &[invoice_id],
    );
    assert_eq!(invoice_lines.len(), 1);

    // Bookkeepers of another business do not see the order at all.
    let (foreign_team, _) = business_with_owner(&paid.app, "refund-scope");
    for table in ["users", "memberships"] {
        paid.app.sql(
            &format!("UPDATE {table} SET role = 'books' WHERE team_id = $1::uuid"),
            &[&foreign_team],
        );
    }
    let foreign_team = foreign_team.parse().unwrap();
    let seeded = paid.app.state().tx(Some(foreign_team), roles::seed);
    seeded.unwrap_or_else(|cause| panic!("{cause}"));
    let small = || json!({"amount_minor": 1000});
    let foreign = paid.staff("refund-scope-owner@example.com");
    assert_eq!(paid.ask(&foreign, small()).await.status(), 404);
    let till = paid.staff("till@example.com");
    assert_eq!(paid.ask(&till, small()).await.status(), 403);

    let books = paid.staff(BOOKS);
    let before_return = paid.status(&books).await;
    assert_eq!(before_return["invoice_refund_eligible"], false);
    assert_eq!(paid.ask(&books, small()).await.status(), 409);

    assert_eq!(paid.chairs(), 1.0);
    let goods_back = json!({
        "invoice_id": invoice_id,
        "location_id": order["location_id"],
        "reason": "unwanted",
        "disposition": "restock",
        "lines": [{"invoice_line_id": invoice_lines[0]["id"], "qty": 1}],
    });
    let returns = "/api/v1/returns";
    let created = paid.owner.post(returns, goods_back.clone()).await;
    let complete = format!("{returns}/{}/complete", id(&created.expect(201)));
    let completed = post_empty(&paid.owner, &complete).await.expect(200);
    assert_eq!(completed["status"], "completed");
    let credit_note = paid.one(
        "SELECT total_inc_vat::text AS total FROM credit_notes WHERE id = $1::uuid",
        text(&completed["credit_note_id"]),
    );
    assert_eq!(credit_note["total"], "1150.00");
    assert_eq!(paid.chairs(), 2.0);
    let again = post_empty(&paid.owner, &complete).await;
    assert_eq!(again.status(), 409);
    assert_eq!(paid.chairs(), 2.0);
    let second_return = paid.owner.post(returns, goods_back).await;
    assert_eq!(second_return.status(), 409);

    let owner = &paid.owner;
    let selected = json!({"selected_lines": [{"external_line_id": "line-1", "quantity": 1}]});
    assert_eq!(paid.ask(owner, selected).await.status(), 409);
    let cancel = json!({"amount_minor": 115000, "cancel_order": true});
    assert_eq!(paid.ask(owner, cancel).await.status(), 409);
    let over_credit = json!({"amount_minor": 115001});
    assert_eq!(paid.ask(owner, over_credit).await.status(), 400);

    let first = paid.ask(owner, json!({"amount_minor": 60000})).await;
    let first = &first.expect(200)["id"];
    let refund = "refund-invoice-partial-754-a";
    let first_event = provider_event(refund, CAPTURE, 60000, Some(first), None);
    let accepted = paid.report(&first_event).await;
    assert_eq!(accepted["status"], "succeeded");
    assert_eq!(accepted["provider_outcome"], "succeeded");
    assert_eq!(accepted["resolution_code"], Value::Null);

    let reason = Some("linkage-mismatch-after-first-invoice-refund");
    let other_capture = "different-capture-reference";
    let mut mismatched = provider_event(refund, other_capture, 60000, Some(first), reason);
    mismatched["outcome"] = json!("failed");
    let mismatch = paid.report(&mismatched).await;
    assert_eq!(mismatch["status"], "needs_review");
    assert_eq!(mismatch["resolution_code"], "binding_capture_mismatch");
    assert_eq!(mismatch["request_id"], Value::Null);
    let stored = paid.refund(first);
    assert_eq!(stored["provider_refund_id"], refund);
    assert_eq!(stored["provider_amount_minor"], 60000);
    assert_eq!(stored["provider_outcome"], "succeeded");
    assert_eq!(stored["status"], "succeeded");
    // A replayed event for the same refund (above, and once more here) takes nothing more
    // off the invoice: only the first verified R600 counts.
    assert_eq!(paid.report(&first_event).await["duplicate"], true);
    let invoice = || {
        let query = "SELECT amount_paid::text AS paid, amount_credited::text AS credited,
                            (total_inc_vat - amount_paid - amount_credited)::text AS balance
                     FROM tax_invoices WHERE id = $1::uuid";
        paid.one(query, invoice_id)
    };
    assert_eq!(decimal(&invoice()["paid"]), dec("550.00"));

    let second = paid.ask(owner, json!({"amount_minor": 55000})).await;
    let second = &second.expect(200)["id"];
    let exhausted = paid.ask(owner, json!({"amount_minor": 1})).await;
    assert_eq!(exhausted.status(), 400);
    let refund = "refund-invoice-partial-754-b";
    let second_event = provider_event(refund, CAPTURE, 55000, Some(second), None);
    assert_eq!(paid.report(&second_event).await["status"], "succeeded");
    assert_eq!(paid.report(&second_event).await["duplicate"], true);

    let order = paid.sales_order();
    assert_eq!(order["status"], "invoiced");
    assert_eq!(order["amount_paid"], "0.00");
    // The refunds (Dr 1200) take the paid amount off the credited invoice: nothing is owed
    // either way, so it does not show as a customer in credit.
    let refunded = invoice();
    assert_eq!(decimal(&refunded["paid"]), dec("0.00"));
    assert_eq!(decimal(&refunded["credited"]), dec("1150.00"));
    assert_eq!(decimal(&refunded["balance"]), dec("0.00"));
    let shown = owner.get(&format!("/api/v1/invoices/{invoice_id}")).await;
    assert_eq!(decimal(&shown.expect(200)["balance"]), dec("0.00"));
    let handoff = paid.stored_handoff();
    assert_eq!(handoff["cancelled_at"], Value::Null);
    assert_eq!(handoff["captured_amount_minor"], 115000);
    assert_eq!(handoff["payload"]["totals"]["total_minor_zar"], 115000);
    assert_eq!(paid.chairs(), 2.0);
    let status = paid.status(owner).await;
    assert_eq!(status["confirmed_refund_minor"], 115000);
    assert_eq!(status["available_refund_minor"], 0);

    for (refund_id, amount) in [(first, "600.00"), (second, "550.00")] {
        let stored = paid.refund(refund_id);
        let lines = paid.app.rows(
            "SELECT a.code, l.debit_zar::text AS debit, l.credit_zar::text AS credit
             FROM journal_lines l JOIN accounts a ON a.id = l.account_id
             WHERE l.entry_id = $1::uuid ORDER BY a.code",
            &[text(&stored["financial_journal_id"])],
        );
        assert_eq!(
            lines,
            [
                json!({"code": "1150", "debit": "0.00", "credit": amount}),
                json!({"code": "1200", "debit": amount, "credit": "0.00"}),
            ]
        );
    }
    assert_eq!(paid.journals_of(first) + paid.journals_of(second), 2);
}

#[actix_web::test]
async fn test_post_invoice_provider_success_without_accepted_return_is_observed_for_review() {
    let paid = Paid::stocked().await;
    let before = paid.sales_order();
    assert_ne!(before["invoice_id"], Value::Null);

    let event = provider_event("refund-invoice-no-return-754", CAPTURE, 25000, None, None);
    let recorded = paid.report(&event).await;
    assert_eq!(recorded["status"], "needs_review");
    assert_eq!(recorded["provider_outcome"], "succeeded");
    assert_eq!(recorded["resolution_code"], Value::Null);
    assert_ne!(recorded["request_id"], Value::Null);

    let refund = paid.refund(&recorded["request_id"]);
    assert_eq!(refund["request_origin"], "provider");
    assert_eq!(refund["provider_outcome"], "succeeded");
    assert_eq!(refund["status"], "needs_review");
    assert_eq!(
        refund["failure_code"],
        "invoice_requires_accepted_return_reconciliation"
    );
    assert_eq!(refund["financial_journal_id"], Value::Null);
    let after = paid.sales_order();
    assert_eq!(
        decimal(&after["amount_paid"]),
        decimal(&before["amount_paid"]) - dec("250")
    );
    let credit_notes = paid.app.rows(
        "SELECT id FROM credit_notes WHERE invoice_id = $1::uuid",
        &[text(&before["invoice_id"])],
    );
    assert!(credit_notes.is_empty());
    assert_eq!(paid.journals_of(&refund["id"]), 0);
    let handoff = paid.stored_handoff();
    assert_eq!(handoff["captured_amount_minor"], 115000);
    assert_eq!(handoff["payload"]["totals"]["total_minor_zar"], 115000);
}

#[actix_web::test]
async fn test_unmatched_signed_refund_event_reports_binding_resolution_code() {
    let app = TestApp::new().await;
    let shop = shop(&app, false).await;
    let refund = "refund-unmatched-capture-754";
    let event = provider_event(refund, "unknown-capture-reference", 10000, None, None);
    let response = shop.post(EVENTS, event).await.expect(200);
    assert_eq!(response["status"], "needs_review");
    let code = "binding_capture_not_uniquely_matched";
    assert_eq!(response["resolution_code"], code);
    assert_eq!(response.get("request_id"), Some(&Value::Null));
    assert_eq!(response.get("handoff_id"), Some(&Value::Null));
    let observed = app.rows(
        "SELECT signature_verified, resolution_code FROM ops_commerce_refund_events
         WHERE provider_refund_id = $1",
        &[refund],
    );
    assert_eq!(
        observed,
        [json!({"signature_verified": true, "resolution_code": code})]
    );
}

#[actix_web::test]
async fn test_cancelled_order_keeps_refund_history_readable_and_late_event_does_not_release_twice()
{
    let paid = Paid::mixed().await;
    assert_eq!(paid.sales_order()["invoice_id"], Value::Null);
    assert_eq!(paid.chairs(), 1.0);

    let cancel = json!({"amount_minor": 230000, "cancel_order": true});
    let request = paid.ask(&paid.owner, cancel).await.expect(200);
    let refund = "refund-cancel-order-754";
    let event = provider_event(refund, CAPTURE, 230000, Some(&request["id"]), None);
    assert_eq!(paid.report(&event).await["status"], "succeeded");
    assert_eq!(paid.chairs(), 2.0);
    let order = paid.sales_order();
    assert_eq!(order["status"], "cancelled");
    assert_eq!(decimal(&order["amount_paid"]), dec("0"));
    let handoff = paid.stored_handoff();
    assert_ne!(handoff["cancelled_at"], Value::Null);
    assert_eq!(handoff["fulfillment_status"], "cancelled");
    assert_eq!(handoff["fulfillment_revision"], 1);

    let status = paid.status(&paid.owner).await;
    assert_eq!(status["confirmed_refund_minor"], 230000);
    assert_eq!(status["available_refund_minor"], 0);
    assert_eq!(list(&status["items"]).len(), 1);

    let reason = Some("late-webhook-same-refund-754");
    let mut late = provider_event(refund, CAPTURE, 230000, Some(&request["id"]), reason);
    late["event_source"] = json!("webhook");
    late["webhook_id"] = json!("provider-refund-webhook-late-754");
    let late = paid.report(&late).await;
    assert_eq!(late["status"], "succeeded");
    assert_eq!(late["resolution_code"], Value::Null);
    assert_eq!(paid.chairs(), 2.0);
    assert_eq!(paid.stored_handoff()["fulfillment_revision"], 1);
    let events = paid.app.rows(
        "SELECT id FROM ops_commerce_refund_events WHERE refund_id = $1::uuid",
        &[id(&request)],
    );
    assert_eq!(events.len(), 2);

    let refund = "refund-after-cancel-out-of-band-754";
    let out_of_band = provider_event(refund, CAPTURE, 1000, None, None);
    let out_of_band = paid.report(&out_of_band).await;
    assert_eq!(out_of_band["status"], "needs_review");
    assert_eq!(out_of_band["provider_outcome"], "succeeded");
    assert_eq!(out_of_band["resolution_code"], Value::Null);
    assert_ne!(out_of_band["request_id"], Value::Null);
    assert_eq!(paid.chairs(), 2.0);
    assert_eq!(paid.stored_handoff()["fulfillment_revision"], 1);
    let status = paid.status(&paid.owner).await;
    assert_eq!(status["available_refund_minor"], 0);
    assert_eq!(list(&status["items"]).len(), 2);
}

#[actix_web::test]
async fn test_refund_command_feed_does_not_starve_new_work_with_old_unknown_rows() {
    let paid = Paid::made_to_order().await;
    let oldest = Utc::now() - TimeDelta::days(1);
    for index in 0..105 {
        let created_at = iso(oldest + TimeDelta::seconds(index)).replace("+00:00", "");
        insert(
            &paid.app,
            "ops_commerce_refunds",
            json!({
                "company_id": paid.app.team_id(),
                "handoff_id": paid.handoff["id"],
                "sales_order_id": paid.handoff["sales_order_id"],
                "request_origin": "staff",
                "idempotency_key": format!("unresolved-{}", Uuid::new_v4()),
                "amount_minor": 1,
                "currency_code": "ZAR",
                "allocation": {},
                "selected_lines": {},
                "cancel_order": false,
                "status": if index % 2 == 1 { "unknown" } else { "pending" },
                "signature_verified": false,
                "sales_order_balance_adjusted": false,
                "created_at": created_at,
            }),
        );
    }

    let books = paid.staff(BOOKS);
    let request = paid.ask(&books, json!({"amount_minor": 1000})).await;
    let request = request.expect(200);
    let feed = paid.shop.get(&format!("{COMMANDS}?limit=100")).await;
    let feed = feed.expect(200);
    let waiting: Vec<_> = list(&feed["items"])
        .iter()
        .map(|item| &item["request_id"])
        .collect();
    assert_eq!(waiting, [&request["id"]]);
}

#[actix_web::test]
async fn test_unresolved_preinvoice_refund_blocks_invoice_until_terminal_provider_outcome() {
    for outcome in ["failed", "succeeded"] {
        let paid = Paid::made_to_order().await;
        // Serve the order from where its chair stands.
        let lines = paid.app.rows(
            "SELECT sku_id FROM sales_order_lines WHERE sales_order_id = $1::uuid",
            &[text(&paid.handoff["sales_order_id"])],
        );
        assert_eq!(lines, [json!({"sku_id": paid.sku_id})]);
        let kramerville = paid.app.location_id(&paid.owner, "Kramerville").await;
        paid.app.sql(
            "UPDATE sales_orders SET location_id = $2::uuid WHERE id = $1::uuid",
            &[text(&paid.handoff["sales_order_id"]), &kramerville],
        );
        assert!(paid.chairs().as_f64() > Some(0.0));
        let books = paid.staff(BOOKS);
        let request = paid.ask(&books, json!({"amount_minor": 50000})).await;
        let request = request.expect(200);

        let sales_order_id = text(&paid.handoff["sales_order_id"]);
        let invoice = format!("/api/v1/orders/{sales_order_id}/invoice");
        let blocked = post_empty(&paid.owner, &invoice).await;
        assert_eq!(blocked.status(), 409);

        let refund = format!("refund-before-invoice-{outcome}-754");
        let mut event = provider_event(&refund, CAPTURE, 50000, Some(&request["id"]), None);
        event["outcome"] = json!(outcome);
        assert_eq!(paid.report(&event).await["status"], outcome);

        let invoiced = post_empty(&paid.owner, &invoice).await.expect(200);
        assert_eq!(invoiced["status"], "invoiced");
        let paid_back = outcome == "succeeded";
        let kept = if paid_back { "650.00" } else { "1150.00" };
        assert_eq!(invoiced["amount_paid"], kept);
        let refund = paid.refund(&request["id"]);
        assert_eq!(refund["status"], outcome);
        assert_eq!(refund["financial_journal_id"].is_string(), paid_back);
    }
}

/// Python lets two requests race. Here the paid order is held until both wait for it, so
/// they overlap every time.
#[actix_web::test]
async fn test_parallel_refund_requests_reserve_capture_balance_once() {
    let paid = Paid::made_to_order().await;
    let books = paid.staff(BOOKS);
    let held = "SELECT id FROM ops_commerce_orders WHERE id = $1::uuid";
    let mut lock = RowLock::hold(&paid.app, held, id(&paid.handoff));
    let requests = [(); 2].map(|()| {
        let (books, path) = (books.clone(), paid.path());
        let body = json!({"idempotency_key": Uuid::new_v4(), "amount_minor": 65000});
        spawn(async move { books.post(&path, body).await })
    });
    lock.wait_for_waiting(2).await;
    lock.release();
    let mut answers = Vec::new();
    for request in requests {
        answers.push(request.await.unwrap());
    }
    answers.sort_by_key(Response::status);
    let statuses: Vec<_> = answers.iter().map(Response::status).collect();
    assert_eq!(statuses, [200, 400], "{}", answers[1].text());
    assert_eq!(answers[0].json()["amount_minor"], 65000);

    let status = paid.status(&books).await;
    assert_eq!(status["reserved_refund_minor"], 65000);
    assert_eq!(status["available_refund_minor"], 50000);
    assert_eq!(list(&status["items"]).len(), 1);
}

#[actix_web::test]
async fn verified_post_invoice_refund_requires_completed_return_evidence_and_updates_receivables() {
    let paid = Paid::stocked().await;
    let order = paid.sales_order();
    let invoice_id = text(&order["invoice_id"]);
    let credit = paid
        .owner
        .post(
            "/api/v1/credit-notes",
            json!({"invoice_id": invoice_id, "reason": "Synthetic returned item"}),
        )
        .await
        .expect(201);
    let request = || json!({"amount_minor": 50_000});
    assert_eq!(paid.ask(&paid.owner, request()).await.status(), 409);

    // Stage only till's evidence in this fixture. The inherited end-to-end case separately
    // exercises the real create and complete return routes.
    let evidence = insert(
        &paid.app,
        "stock_returns",
        json!({
            "return_number": "RT-FIXTURE",
            "invoice_id": invoice_id,
            "location_id": order["location_id"],
            "credit_note_id": credit["id"],
            "reason": "unwanted",
            "disposition": "restock",
            "status": "draft",
            "created_by_user_id": paid.app.person(OWNER_EMAIL),
        }),
    );
    assert_eq!(
        paid.status(&paid.owner).await["invoice_refund_eligible"],
        false
    );
    assert_eq!(paid.ask(&paid.owner, request()).await.status(), 409);
    paid.app.sql(
        "UPDATE stock_returns SET status = 'completed' WHERE id = $1::uuid",
        &[&evidence],
    );
    let accepted = paid.ask(&paid.owner, request()).await.expect(200);
    let refund_id = &accepted["id"];
    let event = provider_event(
        "completed-return-evidence",
        CAPTURE,
        50_000,
        Some(refund_id),
        None,
    );
    assert_eq!(paid.report(&event).await["status"], "succeeded");
    assert_eq!(paid.report(&event).await["duplicate"], true);
    assert_eq!(paid.journals_of(refund_id), 1);
    let invoice = paid.one(
        "SELECT amount_paid::text AS paid FROM tax_invoices WHERE id = $1::uuid",
        invoice_id,
    );
    assert_eq!(invoice["paid"], "650.00");
    assert_eq!(paid.sales_order()["amount_paid"], "650.00");
    assert_eq!(
        paid.status(&paid.owner).await["invoice_refund_available_minor"],
        65_000
    );
    assert_eq!(paid.chairs(), 1.0);
}

/// Python walks the lines as they were asked for, so the first bad one names the refusal.
#[actix_web::test]
async fn selected_lines_are_checked_in_the_order_of_the_request() {
    let paid = Paid::made_to_order().await;
    let too_many = json!({"external_line_id": "line-1", "quantity": 2});
    let unknown = json!({"external_line_id": "a-missing", "quantity": 1});
    for (lines, refusal) in [
        (
            json!([too_many, unknown]),
            "Selected Storefront line exceeds its remaining balance",
        ),
        (
            json!([unknown, too_many]),
            "Selected Storefront line does not belong to this order",
        ),
    ] {
        let refused = paid
            .ask(&paid.owner, json!({"selected_lines": lines}))
            .await;
        assert_eq!(refused.status(), 400, "{}", refused.text());
        assert_eq!(refused.detail(), refusal);
    }
    assert_eq!(count_rows(&paid.app, "ops_commerce_refunds"), 0);
}

#[actix_web::test]
async fn later_refund_delivery_finishes_release_when_the_original_worker_has_not() {
    use super::ops_commerce_orders::StorefrontPause;

    let paid = Paid::mixed().await;
    let partial = paid
        .ask(&paid.owner, json!({"amount_minor": 30_000}))
        .await
        .expect(200);
    let partial_event = provider_event(
        "first-partial-refund",
        CAPTURE,
        30_000,
        Some(&partial["id"]),
        None,
    );
    assert_eq!(paid.report(&partial_event).await["status"], "succeeded");
    assert_eq!(paid.sales_order()["amount_paid"], "2000.00");
    assert_eq!(paid.chairs(), 1.0);

    let cancellation = paid
        .ask(
            &paid.owner,
            json!({"amount_minor": 200_000, "cancel_order": true}),
        )
        .await
        .expect(200);
    let request_id = &cancellation["id"];
    let event = provider_event(
        "remaining-cancellation-refund",
        CAPTURE,
        200_000,
        Some(request_id),
        None,
    );
    let (pause, delayed) = StorefrontPause::arm(
        &paid.app,
        "CREATE POLICY fixture_pause_cancellation ON ops_commerce_orders AS RESTRICTIVE FOR SELECT
         USING (CASE WHEN current_setting('application_name') = 'storefront-checkpoint-fixture'
                      AND cancelled_at IS NULL AND EXISTS (
                          SELECT 1 FROM ops_commerce_refunds r
                          WHERE r.handoff_id = ops_commerce_orders.id AND r.cancel_order
                              AND r.status = 'succeeded' AND r.financial_journal_id IS NOT NULL
                      )
                     THEN fixture_pause_storefront() ELSE true END)",
    )
    .await;
    let first = spawn({
        let event = event.clone();
        async move { delayed.post(EVENTS, event).await }
    });
    pause.blocked(&paid.app).await;

    // The application role is now waiting before the physical release. Fresh reads see the
    // committed financial stage, including the zero deposit and the single refund journal.
    let settled = paid.refund(request_id);
    assert_eq!(settled["status"], "succeeded");
    assert_eq!(settled["sales_order_balance_adjusted"], true);
    assert_ne!(settled["financial_journal_id"], Value::Null);
    assert_eq!(paid.journals_of(request_id), 1);
    assert_eq!(paid.sales_order()["amount_paid"], "0.00");
    assert_ne!(paid.sales_order()["status"], "cancelled");
    assert_eq!(paid.stored_handoff()["cancelled_at"], Value::Null);
    assert_eq!(paid.chairs(), 1.0);

    let duplicate = paid.report(&event).await;
    assert_eq!(duplicate["duplicate"], true);
    assert_eq!(duplicate["status"], "succeeded");
    assert_eq!(paid.chairs(), 1.0);
    assert_eq!(paid.stored_handoff()["cancelled_at"], Value::Null);

    // An independently observed delivery of the same provider refund can resume cancellation.
    let mut later = provider_event(
        "remaining-cancellation-refund",
        CAPTURE,
        200_000,
        Some(request_id),
        Some("distinct verified delivery"),
    );
    later["event_source"] = json!("webhook");
    later["webhook_id"] = json!("fixture-later-cancellation-webhook");
    let completed = paid.report(&later).await;
    assert_eq!(completed["duplicate"], false);
    assert_eq!(completed["status"], "succeeded");
    assert_eq!(paid.chairs(), 2.0);
    assert_eq!(paid.sales_order()["status"], "cancelled");
    assert_eq!(paid.stored_handoff()["fulfillment_revision"], 1);

    pause.release();
    let original = first.await.unwrap().expect(200);
    assert_eq!(original["status"], "succeeded");
    for replay in [&event, &later, &partial_event] {
        assert_eq!(paid.report(replay).await["duplicate"], true);
    }
    assert_eq!(paid.chairs(), 2.0);
    assert_eq!(paid.journals_of(request_id), 1);
    assert_eq!(paid.journals_of(&partial["id"]), 1);
    assert_eq!(paid.stored_handoff()["fulfillment_revision"], 1);
    assert_eq!(count_rows(&paid.app, "ops_commerce_fulfillment_events"), 1);
    assert_eq!(count_rows(&paid.app, "ops_commerce_refund_events"), 3);
}
