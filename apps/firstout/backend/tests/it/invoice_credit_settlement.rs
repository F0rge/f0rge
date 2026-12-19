//! A credit note reduces what is left to collect on its invoice, for every reader.

use std::collections::BTreeMap;

use actix_web::http::Method;
use rust_decimal::Decimal;
use serde_json::{Value, json};

use crate::sales_orders::open_held_order;
use crate::support::{
    Client, Response, TestApp,
    factories::{
        customers::create_customer,
        invoices::{free_line, issue_invoice},
        kits::dining_set,
        values::{dec, decimal, text},
    },
    row,
};

const ISSUED: &str = "2026-09-01";

async fn customer(client: &Client, name: &str, credit_limit: Option<&str>) -> String {
    let id = create_customer(client, name).await;
    if let Some(limit) = credit_limit {
        client
            .patch(
                &format!("/api/v1/customers/{id}"),
                json!({"credit_limit": limit}),
            )
            .await
            .expect(200);
    }
    id
}

/// An invoice for this many tables at 115.00 each including VAT.
async fn invoice(client: &Client, customer_id: &str, quantity: i64) -> Value {
    invoice_at(client, customer_id, quantity, "100.00").await
}

async fn invoice_at(client: &Client, customer_id: &str, quantity: i64, unit: &str) -> Value {
    let lines = json!([free_line("Table", quantity, unit)]);
    issue_invoice(client, customer_id, ISSUED, lines).await
}

async fn pay(client: &Client, invoice: &Value, amount: &str) -> Response {
    let payment = json!({
        "direction": "in",
        "invoice_id": invoice["id"],
        "amount": amount,
        "currency": "ZAR",
        "paid_on": "2026-09-02",
    });
    client.post("/api/v1/payments", payment).await
}

async fn credit(client: &Client, invoice: &Value) -> Value {
    let body = json!({"invoice_id": invoice["id"]});
    client.post("/api/v1/credit-notes", body).await.expect(201)
}

/// Returns this many of the invoice's first line and writes them off.
async fn partial_return(app: &TestApp, client: &Client, invoice: &Value, quantity: i64) {
    let location_id = app.location_id(client, "Bedfordview").await;
    let body = json!({
        "invoice_id": invoice["id"],
        "location_id": location_id,
        "reason": "damaged",
        "disposition": "write_off",
        "lines": [{"invoice_line_id": invoice["lines"][0]["id"], "qty": quantity}],
    });
    let created = client.post("/api/v1/returns", body).await.expect(201);
    let path = format!("/api/v1/returns/{}/complete", text(&created["id"]));
    client.post(&path, Value::Null).await.expect(200);
}

async fn detail(client: &Client, invoice: &Value) -> Value {
    let path = format!("/api/v1/invoices/{}", text(&invoice["id"]));
    client.get(&path).await.expect(200)
}

async fn customer_detail(client: &Client, customer_id: &str) -> Value {
    let path = format!("/api/v1/customers/{customer_id}");
    client.get(&path).await.expect(200)
}

/// The aged receivables on 10 September 2026: the total, and the balance by document.
async fn aged_lines(client: &Client) -> (Decimal, BTreeMap<String, String>) {
    let report = client
        .get("/api/v1/reports/aged-ar?as_of=2026-09-10")
        .await
        .expect(200);
    let lines = report["lines"].as_array().unwrap().iter();
    let lines = lines
        .map(|line| {
            (
                text(&line["document_number"]).to_owned(),
                text(&line["balance_zar"]).to_owned(),
            )
        })
        .collect();
    (decimal(&report["total_zar"]), lines)
}

/// What `aged_lines` should list: invoices and their balances.
fn balances(expected: &[(&Value, &str)]) -> BTreeMap<String, String> {
    let expected = expected.iter();
    expected
        .map(|(invoice, balance)| (number(invoice).to_owned(), (*balance).to_owned()))
        .collect()
}

fn number(invoice: &Value) -> &str {
    text(&invoice["invoice_number"])
}

async fn receivables(client: &Client) -> Decimal {
    let accounts = client.get("/api/v1/accounts").await.expect(200);
    decimal(&row(&accounts, "code", "1200")["balance_zar"])
}

#[actix_web::test]
async fn test_full_credit_on_unpaid_invoice_leaves_nothing_owing() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer_id = customer(&owner, "Fully Credited Co", Some("200.00")).await;
    let invoice = invoice(&owner, &customer_id, 1).await;
    assert_eq!(invoice["balance"], "115.00");
    let credit_note = credit(&owner, &invoice).await;

    let credited = detail(&owner, &invoice).await;
    assert_eq!(credited["amount_credited"], "115.00");
    assert_eq!(credited["balance"], "0.00");
    assert_eq!(credited["payment_status"], "credited");
    assert_eq!(credited["status"], "credited");

    let listed = owner.get("/api/v1/invoices").await.expect(200);
    let item = row(&listed["items"], "id", text(&invoice["id"]));
    assert_eq!(item["amount_credited"], "115.00");
    assert_eq!(item["balance"], "0.00");
    assert_eq!(item["status"], "credited");

    let summary = owner.get("/api/v1/invoices/summary").await.expect(200);
    assert_eq!(summary["outstanding_count"], 0);
    assert_eq!(summary["on_statement_count"], 0);

    let refused = pay(&owner, &invoice, "115.00").await;
    assert_eq!(refused.status(), 400);
    assert_eq!(
        refused.detail(),
        format!(
            "{} has nothing left to pay: it was credited by {}.",
            number(&invoice),
            text(&credit_note["credit_note_number"])
        )
    );

    let (total, lines) = aged_lines(&owner).await;
    assert!(!lines.contains_key(number(&invoice)));
    assert_eq!(total, Decimal::ZERO);

    let buyer = customer_detail(&owner, &customer_id).await;
    assert_eq!(buyer["open_invoices_count"], 0);
    assert_eq!(decimal(&buyer["open_invoices_zar"]), Decimal::ZERO);

    // R115 credited no longer counts against the R200 limit, so a second R115 invoice fits.
    let chair = json!([free_line("Chair", 1, "100.00")]);
    issue_invoice(&owner, &customer_id, ISSUED, chair).await;
}

#[actix_web::test]
async fn test_partial_credit_by_return_leaves_the_remainder_to_pay() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer_id = customer(&owner, "Partial Return Co", None).await;
    let invoice = invoice(&owner, &customer_id, 3).await;
    assert_eq!(invoice["balance"], "345.00");
    partial_return(&app, &owner, &invoice, 1).await;

    let returned = detail(&owner, &invoice).await;
    assert_eq!(returned["amount_credited"], "115.00");
    assert_eq!(returned["balance"], "230.00");
    assert_eq!(returned["payment_status"], "unpaid");

    let (total, lines) = aged_lines(&owner).await;
    assert_eq!(lines[number(&invoice)], "230.00");
    let buyer = customer_detail(&owner, &customer_id).await;
    assert_eq!(decimal(&buyer["open_invoices_zar"]), dec("230.00"));

    let over = pay(&owner, &invoice, "230.01").await;
    assert_eq!(over.status(), 400);
    assert_eq!(
        over.detail(),
        format!(
            "Payment is more than the R 230.00 still owing on {}.",
            number(&invoice)
        )
    );
    pay(&owner, &invoice, "230.00").await.expect(201);

    let settled = detail(&owner, &invoice).await;
    assert_eq!(settled["balance"], "0.00");
    assert_eq!(settled["payment_status"], "paid");
    assert_eq!(settled["status"], "paid");
    assert_eq!(total, dec("230.00"));
    assert_eq!(receivables(&owner).await, dec("0.00"));

    // Nothing left to collect and something was sold: it can be delivered.
    let location_id = app.location_id(&owner, "Bedfordview").await;
    let delivery = owner
        .post(
            "/api/v1/deliveries",
            json!({
                "source_type": "invoice",
                "invoice_id": invoice["id"],
                "location_id": location_id,
            }),
        )
        .await
        .expect(201);
    // Only what was not returned goes out: 3 invoiced, 1 back on a completed return.
    let quantities = delivery["lines"].as_array().unwrap().iter();
    let quantities: Vec<&Value> = quantities.map(|line| &line["qty"]).collect();
    assert_eq!(quantities, [2]);

    // Payments, not the credit note, cleared it: no credit-note wording.
    let again = pay(&owner, &invoice, "1.00").await;
    assert_eq!(again.status(), 400);
    assert_eq!(again.detail(), "Invoice is already fully paid");
}

#[actix_web::test]
async fn test_pick_needs_only_the_kits_not_returned() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let kit = dining_set(&owner, "CRD-PICK").await;
    let customer_id = customer(&owner, "Kit Return Co", None).await;
    let lines = json!([{"description": "Dining set", "qty": 3, "sku_id": kit.parent["id"]}]);
    let invoice = issue_invoice(&owner, &customer_id, ISSUED, lines).await;
    partial_return(&app, &owner, &invoice, 1).await;
    let remainder = detail(&owner, &invoice).await;
    let paid = pay(&owner, &invoice, text(&remainder["balance"])).await;
    assert_eq!(paid.status(), 201);

    let pick = owner
        .post("/api/v1/picks", json!({"invoice_id": invoice["id"]}))
        .await
        .expect(201);
    assert_eq!(pick["kit_qty"], 2);
    let needs: BTreeMap<&str, i64> = pick["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| (text(&line["sku_id"]), line["qty_needed"].as_i64().unwrap()))
        .collect();
    assert_eq!(
        needs,
        BTreeMap::from([(text(&kit.table["id"]), 2), (text(&kit.chairs["id"]), 8)])
    );
}

#[actix_web::test]
async fn test_credit_on_one_invoice_is_not_netted_against_another() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer_id = customer(&owner, "Credit And Owing Co", Some("150.00")).await;
    let in_credit = invoice(&owner, &customer_id, 1).await;
    assert_eq!(pay(&owner, &in_credit, "115.00").await.status(), 201);
    credit(&owner, &in_credit).await;
    let owing = invoice(&owner, &customer_id, 1).await;

    let (total, lines) = aged_lines(&owner).await;
    assert_eq!(
        lines,
        balances(&[(&in_credit, "-115.00"), (&owing, "115.00")])
    );
    assert_eq!(total, dec("0.00"));
    assert_eq!(receivables(&owner).await, dec("0.00"));

    let buyer = customer_detail(&owner, &customer_id).await;
    assert_eq!(buyer["open_invoices_count"], 1);
    assert_eq!(decimal(&buyer["open_invoices_zar"]), dec("115.00"));

    // 115 owing + 115 new > 150: the R115 credit on the other invoice does not offset it.
    let chair = [free_line("Chair", 1, "100.00")];
    let body = json!({"customer_id": customer_id, "issue_date": ISSUED, "lines": chair});
    let blocked = owner.post("/api/v1/invoices", body).await;
    assert_eq!(blocked.status(), 409);
    assert_eq!(blocked.json()["detail"]["code"], "customer_credit_blocked");
}

/// `invoices_find` as an MCP client gets it. The Python test calls the action's handler
/// itself; here the owner's token and the `run_read` tool do.
async fn mcp_find_invoices(app: &TestApp, owner: &Client, query: &str) -> Value {
    let issued = owner
        .post(
            "/api/v1/mcp-tokens",
            json!({"name": "Work laptop", "expires_in_days": 30}),
        )
        .await
        .expect(201);
    let arguments = json!({"query": query, "limit": 25});
    let call = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": "run_read",
            "arguments": {"action": "invoices_find", "arguments": arguments},
        },
    });
    let answer = app
        .anonymous()
        .with_bearer(text(&issued["secret"]))
        .with_header("host", "localhost:8003")
        .with_header("accept", "application/json, text/event-stream")
        .post("/mcp", call)
        .await
        .expect(200);
    assert_eq!(answer["result"]["isError"], false, "{answer}");
    answer["result"]["structuredContent"].clone()
}

#[actix_web::test]
async fn test_mcp_invoice_lookup_matches_the_api() {
    let app = TestApp::with_config(|config| {
        config.mcp_public_url = "http://localhost:8003/mcp".into();
        config.mcp_token_signing_key = "synthetic-mcp-signing-key-32-bytes".into();
        config.clerk_secret_key = "fixture-mcp-clerk-key".into();
    })
    .await;
    let owner = app.owner().await;
    let customer_id = customer(&owner, "Mcp Credit Co", None).await;
    let credited = invoice(&owner, &customer_id, 1).await;
    credit(&owner, &credited).await;
    let partial = invoice(&owner, &customer_id, 3).await;
    partial_return(&app, &owner, &partial, 1).await;
    let plain = invoice(&owner, &customer_id, 1).await;

    let found = mcp_find_invoices(&app, &owner, "INV-").await;
    for invoice in [&credited, &partial, &plain] {
        let api = detail(&owner, invoice).await;
        let found = row(&found["items"], "invoice_number", number(invoice));
        assert_eq!(found["payment_status"], api["payment_status"]);
        assert_eq!(decimal(&found["balance"]), decimal(&api["balance"]));
    }
    let credited = row(&found["items"], "invoice_number", number(&credited));
    assert_eq!(credited["payment_status"], "credited");
}

#[actix_web::test]
async fn test_paid_then_credited_invoice_is_a_negative_aged_ar_line() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer_id = customer(&owner, "In Credit Co", None).await;
    let invoice = invoice(&owner, &customer_id, 1).await;
    assert_eq!(pay(&owner, &invoice, "115.00").await.status(), 201);
    credit(&owner, &invoice).await;

    let credited = detail(&owner, &invoice).await;
    assert_eq!(credited["balance"], "-115.00");
    assert_eq!(credited["payment_status"], "credited");

    let (total, lines) = aged_lines(&owner).await;
    assert_eq!(lines[number(&invoice)], "-115.00");
    assert_eq!(total, dec("-115.00"));
    assert_eq!(receivables(&owner).await, dec("-115.00"));

    let buyer = customer_detail(&owner, &customer_id).await;
    assert_eq!(buyer["open_invoices_count"], 0);
    assert_eq!(decimal(&buyer["open_invoices_zar"]), Decimal::ZERO);

    // The paid list filter matches status "paid", so a credited invoice is not in it.
    let listed = owner.get("/api/v1/invoices").await.expect(200);
    let shown = row(&listed["items"], "id", text(&invoice["id"]));
    assert_eq!(shown["status"], "credited");
}

#[actix_web::test]
async fn test_aged_ar_total_equals_receivables_account() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer_id = customer(&owner, "Reconcile Co", None).await;
    let full = invoice(&owner, &customer_id, 1).await;
    let partial = invoice(&owner, &customer_id, 3).await;
    let paid = invoice_at(&owner, &customer_id, 1, "200.00").await;
    let open_part_paid = invoice_at(&owner, &customer_id, 1, "300.00").await;

    credit(&owner, &full).await;
    partial_return(&app, &owner, &partial, 1).await;
    assert_eq!(pay(&owner, &paid, "230.00").await.status(), 201);
    credit(&owner, &paid).await;
    assert_eq!(pay(&owner, &open_part_paid, "45.00").await.status(), 201);

    let (total, lines) = aged_lines(&owner).await;
    assert_eq!(
        lines,
        balances(&[
            (&partial, "230.00"),
            (&paid, "-230.00"),
            (&open_part_paid, "300.00"),
        ])
    );
    assert_eq!(total, dec("300.00"));
    assert_eq!(total, receivables(&owner).await);
}

#[actix_web::test]
async fn test_fully_credited_invoice_cannot_be_delivered_or_picked() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer_id = customer(&owner, "Credited Delivery Co", None).await;
    let invoice = invoice(&owner, &customer_id, 1).await;
    credit(&owner, &invoice).await;
    let location_id = app.location_id(&owner, "Bedfordview").await;
    let message = format!(
        "{} was credited in full, so there is nothing to fulfil.",
        number(&invoice)
    );

    let delivery = json!({
        "source_type": "invoice",
        "invoice_id": invoice["id"],
        "location_id": location_id,
    });
    let delivery = owner.post("/api/v1/deliveries", delivery).await;
    assert_eq!(delivery.status(), 400);
    assert_eq!(delivery.detail(), message);

    let pick = owner
        .post("/api/v1/picks", json!({"invoice_id": invoice["id"]}))
        .await;
    assert_eq!(pick.status(), 400);
    assert_eq!(pick.detail(), message);
}

#[actix_web::test]
async fn test_bank_split_is_limited_to_the_balance_after_credit() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer_id = customer(&owner, "Bank Split Credit Co", None).await;
    let credited = invoice(&owner, &customer_id, 1).await;
    let credit_note = credit(&owner, &credited).await;
    let partial = invoice(&owner, &customer_id, 3).await;
    partial_return(&app, &owner, &partial, 1).await;

    let statement = b"Date,Description,Reference,Amount\n\
        2026-09-02,Receipt,REF,230.00\n2026-09-03,Receipt,REF2,345.00\n";
    let upload = owner
        .request(Method::POST, "/api/v1/bank-imports")
        .multipart(&[], &[("file", "bank.csv", "text/csv", statement)]);
    let bank_import = upload.send().await.expect(201);
    let line = row(&bank_import["lines"], "amount_zar", "230.00");
    let big = row(&bank_import["lines"], "amount_zar", "345.00");
    let suggested: BTreeMap<&str, &str> = line["document_suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|found| {
            (
                text(&found["document_number"]),
                text(&found["outstanding_zar"]),
            )
        })
        .collect();
    assert!(!suggested.contains_key(number(&credited)));
    assert_eq!(suggested[number(&partial)], "230.00");

    let path = |line: &Value, action: &str| {
        format!(
            "/api/v1/bank-imports/{}/lines/{}/{action}",
            text(&bank_import["id"]),
            text(&line["id"])
        )
    };
    let allocations = json!([
        {"invoice_id": credited["id"], "amount": "115.00"},
        {"invoice_id": partial["id"], "amount": "115.00"},
    ]);
    let to_credited = owner
        .post(&path(line, "split"), json!({"allocations": allocations}))
        .await;
    assert_eq!(to_credited.status(), 400);
    assert_eq!(
        to_credited.detail(),
        format!(
            "{} has nothing left to pay: it was credited by {}.",
            number(&credited),
            text(&credit_note["credit_note_number"])
        )
    );
    let to_partial = json!({"invoice_id": partial["id"]});
    let too_much = owner
        .post(&path(big, "match-document"), to_partial.clone())
        .await;
    assert_eq!(too_much.status(), 400);
    assert_eq!(
        too_much.detail(),
        format!(
            "Payment is more than the R 230.00 still owing on {}.",
            number(&partial)
        )
    );
    owner
        .post(&path(line, "match-document"), to_partial)
        .await
        .expect(200);
    assert_eq!(detail(&owner, &partial).await["balance"], "0.00");
}

#[actix_web::test]
async fn test_voiding_a_payment_on_a_part_credited_invoice_reopens_the_remainder() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer_id = customer(&owner, "Void After Credit Co", None).await;
    let invoice = invoice(&owner, &customer_id, 3).await;
    partial_return(&app, &owner, &invoice, 1).await;
    let payment = pay(&owner, &invoice, "230.00").await.expect(201);
    let path = format!("/api/v1/payments/{}/void", text(&payment["id"]));
    owner
        .post(&path, json!({"reason": "bounced"}))
        .await
        .expect(200);
    let reopened = detail(&owner, &invoice).await;
    assert_eq!(reopened["balance"], "230.00");
    assert_eq!(reopened["payment_status"], "unpaid");
}

#[actix_web::test]
async fn test_quote_and_sales_order_carry_their_links() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let held = open_held_order(&app, &owner, "SO-LINKS", None).await;
    let (order, sku_id) = (held.order, held.sku_id);
    let quote_id = text(&order["quote_id"]);
    assert_eq!(order.get("invoice_number"), Some(&Value::Null));
    assert_eq!(order.get("storefront_handoff_status"), Some(&Value::Null));

    let quote = owner
        .get(&format!("/api/v1/quotes/{quote_id}"))
        .await
        .expect(200);
    assert_eq!(quote["sales_order_id"], order["id"]);
    assert_eq!(quote["so_number"], order["so_number"]);
    let listed = owner.get("/api/v1/quotes").await.expect(200);
    let item = row(&listed["items"], "id", quote_id);
    assert_eq!(item["sales_order_id"], order["id"]);
    assert_eq!(item["so_number"], order["so_number"]);

    let path = format!("/api/v1/orders/{}/invoice", text(&order["id"]));
    let invoiced = owner.post(&path, Value::Null).await.expect(200);
    let path = format!("/api/v1/invoices/{}", text(&invoiced["invoice_id"]));
    let invoice = owner.get(&path).await.expect(200);
    assert_eq!(invoiced["invoice_number"], invoice["invoice_number"]);

    let lines = json!([{"sku_id": sku_id, "qty": 1}]);
    let other = owner
        .post(
            "/api/v1/quotes",
            json!({"customer_id": order["customer_id"], "lines": lines}),
        )
        .await
        .expect(201);
    assert_eq!(other.get("sales_order_id"), Some(&Value::Null));
    assert_eq!(other.get("so_number"), Some(&Value::Null));
}
