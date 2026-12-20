//! Suggest and match bank lines to open invoices and bills. The three tests of the ranking
//! itself are `unit_pending` rows.

use std::collections::BTreeSet;

use rust_decimal::Decimal;
use serde_json::{Value, json};

use crate::support::{
    Client, Response, TestApp,
    factories::{
        bank::{
            BANK_IMPORTS, customer_invoice, import_path, line_path, payment_lines, receipt,
            supplier_bill, upload, upload_to,
        },
        ledger::{account_balances, account_ids, create_books_period, id_of, list, post_empty},
        values::{dec, decimal},
    },
    row,
};

const PAYMENTS: &str = "/api/v1/payments";
const CONFIRM: &str = "/api/v1/bank-imports/auto-match/confirm";

async fn zar_bill(owner: &Client, name: &str, unit_amount: &str, approval_status: &str) -> Value {
    let status = json!({"approval_status": approval_status});
    supplier_bill(owner, name, "ZAR", unit_amount, status).await
}

/// Python's `_upload(account_code=...)`.
async fn upload_for(owner: &Client, account_code: &str, csv: &str) -> Value {
    upload_to(owner, &account_ids(owner).await[account_code], csv).await
}

fn text<'a>(record: &'a Value, field: &str) -> &'a str {
    record[field]
        .as_str()
        .unwrap_or_else(|| panic!("no text {field}: {record}"))
}

async fn invoice_detail(owner: &Client, invoice: &Value) -> Value {
    owner
        .get(&format!("/api/v1/invoices/{}", id_of(invoice)))
        .await
        .expect(200)
}

async fn payments(owner: &Client) -> Value {
    owner.get(PAYMENTS).await.expect(200)
}

async fn statement_of(owner: &Client, statement: &Value) -> Value {
    owner.get(&import_path(statement)).await.expect(200)
}

async fn match_document(owner: &Client, statement: &Value, body: Value) -> Response {
    let path = format!("{}/match-document", line_path(statement, 0));
    owner.post(&path, body).await
}

/// The matches of an automatic match, not yet posted.
async fn preview(owner: &Client) -> Value {
    let path = format!("{BANK_IMPORTS}/auto-match/preview");
    post_empty(owner, &path).await.expect(200)["matches"].clone()
}

fn confirm_payload<'a>(preview: impl IntoIterator<Item = &'a Value>) -> Value {
    let (mut line_ids, mut targets) = (Vec::new(), json!({}));
    for item in preview {
        line_ids.push(item["line_id"].clone());
        targets[text(item, "line_id")] =
            json!({"kind": item["kind"], "document_id": item["document_id"]});
    }
    json!({"line_ids": line_ids, "expected_targets": targets})
}

async fn record_receipt(owner: &Client, invoice: &Value, paid_on: &str) -> Value {
    owner
        .post(PAYMENTS, receipt(invoice, "115.00", paid_on))
        .await
        .expect(201)
}

#[track_caller]
fn assert_unmatched(line: &Value) {
    assert_eq!(line["matched_payment_id"], Value::Null);
    assert_eq!(line["allocations"], json!([]));
}

#[track_caller]
fn assert_all_reconciled(payments: &Value, count: usize) {
    let payments = list(&payments["items"]);
    assert_eq!(payments.len(), count);
    assert!(
        payments
            .iter()
            .all(|payment| payment["is_reconciled"] == true),
        "{payments:?}"
    );
}

#[track_caller]
fn assert_no_auto_match(line: &Value) {
    let suggestions = list(&line["document_suggestions"]);
    assert!(!suggestions.is_empty());
    assert!(
        suggestions.iter().all(|item| item["auto_match"] == false),
        "{suggestions:?}"
    );
}

#[actix_web::test]
async fn test_suggestions_rank_exact_invoice_and_bill() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let exact = customer_invoice(&owner, "Exact Rank Customer", "1000.00").await;
    customer_invoice(&owner, "Partial Rank Customer", "2000.00").await;
    let bill = zar_bill(&owner, "Rank Supplier", "100.00", "approved").await;
    let (total, owed) = (text(&exact, "total_inc_vat"), text(&bill, "amount_zar"));
    let csv = format!(
        "Date,Description,Reference,Amount\n\
         2026-09-02,EFT {},REF1,{total}\n\
         2026-09-03,Pay {},REF2,-{owed}\n\
         2026-09-04,Partial Rank Customer deposit,REF3,400.00",
        text(&exact, "invoice_number"),
        text(&bill, "bill_number"),
    );
    let uploaded = upload(&owner, &csv).await;
    let suggestions =
        |amount: &str| &row(&uploaded["lines"], "amount_zar", amount)["document_suggestions"];

    let money_in = suggestions(total);
    assert_eq!(money_in[0]["document_number"], exact["invoice_number"]);
    assert_eq!(money_in[0]["auto_match"], true);
    let confidence = |index: usize| money_in[index]["confidence"].as_i64().unwrap();
    assert!(confidence(0) > confidence(1));
    assert!(text(&money_in[0], "reason").contains("exact outstanding balance"));

    let money_out = suggestions(&format!("-{owed}"));
    assert_eq!(money_out[0]["kind"], "bill");
    assert_eq!(money_out[0]["document_number"], bill["bill_number"]);
    assert_eq!(money_out[0]["auto_match"], true);

    let partial = suggestions("400.00");
    assert_eq!(partial[0]["auto_match"], false);
    assert!(text(&partial[0], "reason").contains("part of the outstanding balance"));
}

#[actix_web::test]
async fn test_match_document_posts_a_partial_payment() {
    for (account_code, other_code) in [("1100", "1120"), ("1120", "1100")] {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let invoice = customer_invoice(&owner, "Partial Match Customer", "1000.00").await;
        let csv = "Date,Description,Reference,Amount\n2026-09-02,Part payment,REF,400.00\n";
        let uploaded = upload_for(&owner, account_code, csv).await;
        let body = match_document(&owner, &uploaded, json!({"invoice_id": invoice["id"]}))
            .await
            .expect(200);
        assert_ne!(body["matched_payment_id"], Value::Null);
        let allocation = &body["allocations"][0];
        assert_eq!(allocation["document_number"], invoice["invoice_number"]);
        assert_eq!(allocation["amount_zar"], "400.00");

        let detail = invoice_detail(&owner, &invoice).await;
        assert_eq!(detail["payment_status"], "partially_paid");
        assert_eq!(detail["balance"], "750.00");
        let balances = account_balances(&owner).await;
        assert_eq!(balances[account_code], "400.00");
        assert_eq!(dec(&balances[other_code]), Decimal::ZERO);
        assert_eq!(balances["1200"], "750.00");
        assert_eq!(
            payment_lines(&app, &body["matched_payment_id"]),
            [[account_code, "400.00", "0.00"], ["1200", "0.00", "400.00"]]
        );
    }
}

#[actix_web::test]
async fn test_match_bill_credits_the_statement_account() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let bill = zar_bill(&owner, "Card Supplier", "100.00", "approved").await;
    let owed = text(&bill, "amount_zar");
    let csv =
        format!("Date,Description,Reference,Amount\n2026-09-02,Supplier payment,REF,-{owed}\n");
    let uploaded = upload_for(&owner, "1110", &csv).await;
    let matched = match_document(&owner, &uploaded, json!({"bill_id": bill["id"]}))
        .await
        .expect(200);
    assert_ne!(matched["matched_payment_id"], Value::Null);
    let balances = account_balances(&owner).await;
    assert_eq!(balances["1110"], format!("-{owed}"));
    assert_eq!(dec(&balances["1100"]), Decimal::ZERO);
    assert_eq!(dec(&balances["2100"]), Decimal::ZERO);
}

/// BR8: the statement amount is what the foreign remainder cost, so a final match settles at
/// the statement's rate even when the bill's own rate rounds to another cent.
async fn final_foreign_bill_match(bill_rate: &str, statement_amount: &str, auto_match: bool) {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let rate = json!({"fx_to_zar": bill_rate});
    let bill = supplier_bill(&owner, "FX Supplier", "USD", "100.00", rate).await;
    let bill_url = format!("/api/v1/bills/{}", id_of(&bill));
    let partial = json!({
        "direction": "out",
        "bill_id": bill["id"],
        "amount": "0.10",
        "currency": "USD",
        "fx_to_zar": "19.00",
        "paid_on": "2026-09-01",
    });
    let partial = owner.post(PAYMENTS, partial).await.expect(201);
    assert!(decimal(&partial["fx_gain_loss_zar"]) < Decimal::ZERO);
    let before = owner.get(&bill_url).await.expect(200);
    assert_eq!(before["balance_zar"], statement_amount);
    let csv = format!(
        "Date,Description,Reference,Amount\n2026-09-02,Final settlement,{},-{statement_amount}\n",
        text(&bill, "bill_number")
    );
    let uploaded = upload_for(&owner, "1110", &csv).await;
    let line_id = &uploaded["lines"][0]["id"];
    if auto_match {
        let matches = preview(&owner).await;
        let targets: Vec<&Value> = list(&matches)
            .iter()
            .filter(|item| item["line_id"] == *line_id)
            .collect();
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0]["document_id"], bill["id"]);
        owner
            .post(CONFIRM, confirm_payload(targets))
            .await
            .expect(200);
    } else {
        match_document(&owner, &uploaded, json!({"bill_id": bill["id"]}))
            .await
            .expect(200);
    }

    let line = statement_of(&owner, &uploaded).await["lines"][0].clone();
    let detail = owner.get(&bill_url).await.expect(200);
    let balances = account_balances(&owner).await;
    let path = format!("{PAYMENTS}?bill_id={}", id_of(&bill));
    let bill_payments = owner.get(&path).await.expect(200);
    assert_eq!(balances["1100"], "-1.90");

    let last = row(
        &bill_payments["items"],
        "id",
        text(&line, "matched_payment_id"),
    );
    assert_eq!(line["allocations"][0]["amount_zar"], statement_amount);
    assert_eq!(last["is_reconciled"], true);
    assert_eq!(last["fx_gain_loss_zar"], "0.00");
    assert_eq!(detail["balance_foreign"], "0.00");
    assert_eq!(detail["balance_zar"], "0.00");
    assert_eq!(balances["1110"], format!("-{statement_amount}"));
    assert_eq!(
        payment_lines(&app, &last["id"]),
        [
            ["1110", "0.00", statement_amount],
            ["2100", statement_amount, "0.00"],
        ]
    );
}

#[actix_web::test]
async fn test_final_foreign_bill_match_requires_actual_statement_cents() {
    // The bill's rate rounds the remainder to another cent; the cash is exact.
    for (bill_rate, statement_amount) in [("18.35", "1833.16"), ("18.30", "1828.17")] {
        for auto_match in [false, true] {
            final_foreign_bill_match(bill_rate, statement_amount, auto_match).await;
        }
    }
}

#[actix_web::test]
async fn test_split_one_bank_line_across_two_invoices() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let first = customer_invoice(&owner, "Split One", "400.00").await;
    let second = customer_invoice(&owner, "Split Two", "600.00").await;
    let total = decimal(&first["total_inc_vat"]) + decimal(&second["total_inc_vat"]);
    let csv =
        format!("Date,Description,Reference,Amount\n2026-09-02,Combined receipt,REF,{total:.2}\n");
    let uploaded = upload_for(&owner, "1120", &csv).await;
    let request = json!({"allocations": [
        {"invoice_id": first["id"], "amount": first["total_inc_vat"]},
        {"invoice_id": second["id"], "amount": second["total_inc_vat"]},
    ]});
    let body = owner
        .post(&format!("{}/split", line_path(&uploaded, 0)), request)
        .await
        .expect(200);
    assert_ne!(body["matched_payment_id"], Value::Null);
    let allocations = list(&body["allocations"]);
    let mut amounts: Vec<&str> = allocations
        .iter()
        .map(|item| text(item, "amount_zar"))
        .collect();
    amounts.sort_unstable();
    let mut expected = [
        text(&first, "total_inc_vat"),
        text(&second, "total_inc_vat"),
    ];
    expected.sort_unstable();
    assert_eq!(amounts, expected);
    for invoice in [&first, &second] {
        let detail = invoice_detail(&owner, invoice).await;
        assert_eq!(detail["payment_status"], "paid");
        assert_eq!(detail["balance"], "0.00");
    }
    let balances = account_balances(&owner).await;
    assert_eq!(balances["1120"], format!("{total:.2}"));
    assert_eq!(dec(&balances["1100"]), Decimal::ZERO);
    assert_eq!(balances["1200"], "0.00");
    for allocation in allocations {
        let lines = payment_lines(&app, &allocation["payment_id"]);
        let line = |code: &str| lines.iter().find(|line| line[0] == code).unwrap();
        assert_eq!(line("1120")[1], text(allocation, "amount_zar"));
        assert_eq!(line("1200")[2], text(allocation, "amount_zar"));
    }
}

#[actix_web::test]
async fn test_auto_match_preview_does_not_post_until_confirm() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let invoice = customer_invoice(&owner, "Auto Match Customer", "1000.00").await;
    customer_invoice(&owner, "Not Auto Customer", "1000.00").await;
    let total = text(&invoice, "total_inc_vat");
    let csv = format!(
        "Date,Description,Reference,Amount\n\
         2026-09-02,Thanks {},REF,{total}\n\
         2026-09-04,Loose deposit,REF2,400.00",
        text(&invoice, "invoice_number")
    );
    let uploaded = upload_for(&owner, "1140", &csv).await;
    let before = payments(&owner).await;
    let matches = preview(&owner).await;
    assert_eq!(list(&matches).len(), 1);
    assert_eq!(matches[0]["document_number"], invoice["invoice_number"]);
    let line = row(&uploaded["lines"], "amount_zar", total);
    assert_eq!(matches[0]["line_id"], line["id"]);
    assert_eq!(payments(&owner).await["items"], before["items"]);

    let payload = confirm_payload(list(&matches));
    let confirmed = owner.post(CONFIRM, payload.clone()).await.expect(200);
    assert_eq!(list(&confirmed["applied"]).len(), 1);
    assert_eq!(confirmed["skipped"], json!([]));
    let detail = invoice_detail(&owner, &invoice).await;
    assert_eq!(detail["payment_status"], "paid");
    let balances = account_balances(&owner).await;
    assert_eq!(balances["1140"], total);
    assert_eq!(dec(&balances["1100"]), Decimal::ZERO);
    assert_eq!(balances["1200"], total);

    let again = owner.post(CONFIRM, payload).await.expect(200);
    assert_eq!(again["applied"], json!([]));
    assert!(!list(&again["skipped"]).is_empty());
}

#[actix_web::test]
async fn test_refused_bill_split_leaves_no_payments_and_can_retry() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let first = zar_bill(&owner, "Approved Split Supplier", "100.00", "approved").await;
    let second = zar_bill(&owner, "Draft Split Supplier", "200.00", "draft").await;
    let csv = "Date,Description,Reference,Amount\n2026-09-02,Combined payment,REF,-300.00\n";
    let uploaded = upload(&owner, csv).await;
    let split_url = format!("{}/split", line_path(&uploaded, 0));
    let request = json!({"allocations": [
        {"bill_id": first["id"], "amount": "100.00"},
        {"bill_id": second["id"], "amount": "200.00"},
    ]});
    let balances_before = account_balances(&owner).await;
    let refused = owner.post(&split_url, request.clone()).await;
    refused.expect(400);
    assert!(
        refused.detail().contains("Approve this bill"),
        "{}",
        refused.detail()
    );
    assert_eq!(payments(&owner).await["items"], json!([]));
    let bill = owner
        .get(&format!("/api/v1/bills/{}", id_of(&first)))
        .await
        .expect(200);
    assert_eq!(bill["amount_paid_zar"], "0.00");
    assert_eq!(account_balances(&owner).await, balances_before);
    assert_unmatched(&statement_of(&owner, &uploaded).await["lines"][0]);

    let approve = format!("/api/v1/bills/{}/approve", id_of(&second));
    post_empty(&owner, &approve).await.expect(200);
    let retried = owner.post(&split_url, request).await.expect(200);
    let numbers: BTreeSet<&str> = list(&retried["allocations"])
        .iter()
        .map(|item| text(item, "document_number"))
        .collect();
    assert_eq!(
        numbers,
        BTreeSet::from([text(&first, "bill_number"), text(&second, "bill_number")])
    );
    assert_all_reconciled(&payments(&owner).await, 2);
}

#[actix_web::test]
async fn test_auto_match_confirm_leaves_batch_unmatched_when_a_later_date_is_locked() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let first = customer_invoice(&owner, "Open Period Customer", "100.00").await;
    let second = customer_invoice(&owner, "Locked Period Customer", "200.00").await;
    let csv = format!(
        "Date,Description,Reference,Amount\n\
         2026-09-02,Receipt {},REF1,115.00\n\
         2026-09-03,Receipt {},REF2,230.00\n",
        text(&first, "invoice_number"),
        text(&second, "invoice_number")
    );
    let uploaded = upload(&owner, &csv).await;
    let period = create_books_period(&owner, "2026-09-03", "2026-09-03").await;
    let period_url = format!("/api/v1/books-periods/{}", id_of(&period));
    post_empty(&owner, &format!("{period_url}/lock"))
        .await
        .expect(200);
    let line_ids: Vec<&str> = list(&uploaded["lines"]).iter().map(id_of).collect();
    let mut payload = confirm_payload(list(&preview(&owner).await));
    payload["line_ids"] = json!(line_ids);
    let balances_before = account_balances(&owner).await;

    let refused = owner.post(CONFIRM, payload.clone()).await;
    refused.expect(409);
    assert!(
        refused.detail().contains("Books period is locked"),
        "{}",
        refused.detail()
    );
    assert_eq!(payments(&owner).await["items"], json!([]));
    assert_eq!(account_balances(&owner).await, balances_before);
    for invoice in [&first, &second] {
        let detail = invoice_detail(&owner, invoice).await;
        assert_eq!(detail["balance"], invoice["total_inc_vat"]);
    }
    let statement = statement_of(&owner, &uploaded).await;
    list(&statement["lines"]).iter().for_each(assert_unmatched);

    owner
        .post(
            &format!("{period_url}/reopen"),
            json!({"reason": "Test retry"}),
        )
        .await
        .expect(200);
    let retried = owner.post(CONFIRM, payload).await.expect(200);
    let applied: Vec<&str> = list(&retried["applied"])
        .iter()
        .map(|item| text(item, "line_id"))
        .collect();
    assert_eq!(applied, line_ids);
    assert_eq!(retried["skipped"], json!([]));
    assert_all_reconciled(&payments(&owner).await, 2);
}

#[actix_web::test]
async fn test_auto_match_binds_referenced_payment_without_posting_again() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let invoice = customer_invoice(&owner, "Existing Receipt", "1000.00").await;
    let competing = customer_invoice(&owner, "Competing Invoice", "1000.00").await;
    let pay = async |paid_on: &str| {
        let body = receipt(&invoice, "575.00", paid_on);
        owner.post(PAYMENTS, body).await.expect(201)
    };
    pay("2026-09-11").await;
    let payment = pay("2026-09-01").await;
    // Make the competing invoice an exact amount as well as an exact number hit.
    let exact = customer_invoice(&owner, "Exact Competing Invoice", "500.00").await;
    let exact_number = text(&exact, "invoice_number");
    let number = text(&payment, "payment_number");
    let csv = format!(
        "Date,Description,Reference,Amount\n\
         2026-09-11,Receipt {exact_number},({}),575.00\n\
         2026-09-12,Duplicate line {exact_number},{number},575.00\n\
         2026-09-13,Adjustment {exact_number},{number},576.00\n\
         2026-09-14,Unrelated deposit,{number}0,400.00\n",
        number.to_lowercase()
    );
    let uploaded = upload(&owner, &csv).await;
    let [receipt_line, duplicate, adjustment, unrelated] = list(&uploaded["lines"]).as_slice()
    else {
        panic!("four lines expected: {uploaded}");
    };
    assert_eq!(receipt_line["suggested_payment_id"], payment["id"]);
    assert_eq!(receipt_line["suggested_payment_exact"], true);
    assert_eq!(receipt_line["document_suggestions"][0]["auto_match"], false);
    assert_eq!(adjustment["suggested_payment_id"], Value::Null);
    assert_eq!(unrelated["suggested_payment_id"], Value::Null);
    assert_no_auto_match(unrelated);

    let matches = preview(&owner).await;
    let matches = list(&matches);
    let lines: BTreeSet<&str> = matches.iter().map(|item| text(item, "line_id")).collect();
    assert_eq!(
        lines,
        BTreeSet::from([id_of(receipt_line), id_of(duplicate)])
    );
    for item in matches {
        assert_eq!(item["kind"], "payment");
        assert_eq!(item["document_id"], payment["id"]);
    }
    let before = account_balances(&owner).await;
    assert_eq!(payments(&owner).await["total"], 2);

    let mut payload = confirm_payload(matches);
    payload["line_ids"] = [receipt_line, duplicate, adjustment, unrelated]
        .map(|line| line["id"].clone())
        .to_vec()
        .into();
    let confirmed = owner.post(CONFIRM, payload).await.expect(200);
    let applied = list(&confirmed["applied"]);
    assert_eq!(applied.len(), 1);
    assert_eq!(applied[0]["line_id"], receipt_line["id"]);
    assert_eq!(list(&confirmed["skipped"]).len(), 3);
    let details = statement_of(&owner, &uploaded).await;
    let details = list(&details["lines"]);
    assert_eq!(details[0]["matched_payment_id"], payment["id"]);
    for line in &details[1..] {
        assert_eq!(line["matched_payment_id"], Value::Null);
    }
    assert_eq!(payments(&owner).await["total"], 2);
    assert_eq!(account_balances(&owner).await, before);
    for target in [&competing, &exact] {
        let detail = invoice_detail(&owner, target).await;
        assert_eq!(detail["amount_paid"], "0.00");
    }
}

/// Python records which `Payment` rows the upload loads. Here the two that must stay out are
/// made unreadable instead: whatever reads one of them as a payment fails.
#[actix_web::test]
async fn test_payment_suggestions_do_not_load_voided_or_reconciled_payments() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let void_invoice = customer_invoice(&owner, "Voided receipt", "100.00").await;
    let voided = record_receipt(&owner, &void_invoice, "2026-09-10").await;
    owner
        .post(
            &format!("{PAYMENTS}/{}/void", id_of(&voided)),
            json!({"reason": "Entered twice"}),
        )
        .await
        .expect(200);

    let matched_invoice = customer_invoice(&owner, "Matched receipt", "100.00").await;
    let reconciled = record_receipt(&owner, &matched_invoice, "2026-09-10").await;
    let original = "Date,Description,Amount\n2026-09-10,Original receipt,115.00\n";
    let original = upload(&owner, original).await;
    owner
        .post(
            &format!("{}/match", line_path(&original, 0)),
            json!({"payment_id": reconciled["id"]}),
        )
        .await
        .expect(200);

    let eligible_invoice = customer_invoice(&owner, "Eligible receipt", "100.00").await;
    let eligible = record_receipt(&owner, &eligible_invoice, "2026-09-01").await;
    let open_invoice = customer_invoice(&owner, "Open invoice", "100.00").await;
    let invoice_number = text(&open_invoice, "invoice_number");

    app.sql(
        "ALTER TABLE payments DROP CONSTRAINT ck_payments_direction,
                              DROP CONSTRAINT ck_payments_direction_target",
        &[],
    );
    let unreadable = app.sql(
        "UPDATE payments SET direction = 'neither' WHERE id IN ($1::uuid, $2::uuid)",
        &[id_of(&voided), id_of(&reconciled)],
    );
    assert_eq!(unreadable, 2);
    assert_eq!(owner.get(PAYMENTS).await.status(), 500);

    let csv = format!(
        "Date,Description,Reference,Amount\n\
         2026-09-10,Receipt {invoice_number},{},115.00\n\
         2026-09-11,Receipt {invoice_number},{},115.00\n\
         2026-09-12,Receipt {invoice_number},{},115.00\n",
        text(&voided, "payment_number"),
        text(&reconciled, "payment_number"),
        text(&eligible, "payment_number"),
    );
    let statement = upload(&owner, &csv).await;
    let [void_line, reconciled_line, eligible_line] = list(&statement["lines"]).as_slice() else {
        panic!("three lines expected: {statement}");
    };
    for line in [void_line, reconciled_line] {
        assert_eq!(line["suggested_payment_id"], Value::Null);
        assert_no_auto_match(line);
    }
    assert_eq!(eligible_line["suggested_payment_id"], eligible["id"]);
    assert_eq!(eligible_line["suggested_payment_exact"], true);
}

#[actix_web::test]
async fn test_auto_match_skips_when_previewed_invoice_changes_to_payment() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let invoice = customer_invoice(&owner, "Previewed invoice", "100.00").await;
    let second = customer_invoice(&owner, "Unchanged target", "200.00").await;
    let paid_invoice = customer_invoice(&owner, "Actual receipt", "100.00").await;
    let payment_number = "PAY-0001";
    let csv = format!(
        "Date,Description,Reference,Amount\n\
         2026-09-11,Receipt {},{payment_number},115.00\n\
         2026-09-12,Receipt {},,230.00\n",
        text(&invoice, "invoice_number"),
        text(&second, "invoice_number")
    );
    let imported = upload(&owner, &csv).await;
    let [changed, unchanged] = list(&imported["lines"]).as_slice() else {
        panic!("two lines expected: {imported}");
    };
    let first_preview = preview(&owner).await;
    let targets: BTreeSet<&str> = list(&first_preview)
        .iter()
        .map(|item| text(item, "document_id"))
        .collect();
    assert_eq!(targets, BTreeSet::from([id_of(&invoice), id_of(&second)]));
    let payment = record_receipt(&owner, &paid_invoice, "2026-09-01").await;
    assert_eq!(payment["payment_number"], payment_number);
    let updated = preview(&owner).await;
    assert_eq!(row(&updated, "line_id", id_of(changed))["kind"], "payment");

    let payload = confirm_payload(list(&first_preview));
    let confirmed = owner.post(CONFIRM, payload).await.expect(200);
    let applied = list(&confirmed["applied"]);
    assert_eq!(applied.len(), 1);
    assert_eq!(applied[0]["line_id"], unchanged["id"]);
    let skipped = list(&confirmed["skipped"]);
    assert_eq!(skipped.len(), 1);
    assert!(skipped[0].as_str().unwrap().contains("target changed"));

    let legacy = json!({"line_ids": [changed["id"]]});
    let legacy = owner.post(CONFIRM, legacy).await.expect(200);
    assert_eq!(legacy["applied"], json!([]));
    let reason = legacy["skipped"][0].as_str().unwrap();
    assert!(
        reason.contains("A previewed target is required"),
        "{reason}"
    );
    let detail = statement_of(&owner, &imported).await;
    assert_eq!(detail["lines"][0]["matched_payment_id"], Value::Null);
    let recorded = payments(&owner).await;
    assert_eq!(list(&recorded["items"]).len(), 2);
    let recorded = row(&recorded["items"], "id", id_of(&payment));
    assert_eq!(recorded["is_reconciled"], false);
}

#[actix_web::test]
async fn test_exact_invoice_with_nearby_payments_requires_manual_review() {
    for payment_count in [1, 2] {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let invoice = customer_invoice(&owner, "Exact invoice", "100.00").await;
        let csv = format!(
            "Date,Description,Reference,Amount\n2026-09-11,Receipt {},,115.00\n",
            text(&invoice, "invoice_number")
        );
        let imported = upload(&owner, &csv).await;
        let first_preview = preview(&owner).await;
        assert_eq!(list(&first_preview).len(), 1);
        for index in 0..payment_count {
            let name = format!("Possible receipt {index}");
            let paid_invoice = customer_invoice(&owner, &name, "100.00").await;
            record_receipt(&owner, &paid_invoice, "2026-09-10").await;
        }

        assert_eq!(preview(&owner).await, json!([]));
        let line = statement_of(&owner, &imported).await["lines"][0].clone();
        assert_eq!(line["document_suggestions"][0]["auto_match"], false);
        assert_eq!(line["needs_payment_review"], true);
        assert_eq!(line["suggested_payment_id"].is_string(), payment_count == 1);
        let balances = account_balances(&owner).await;
        let payload = confirm_payload(list(&first_preview));
        let confirmed = owner.post(CONFIRM, payload).await.expect(200);
        assert_eq!(confirmed["applied"], json!([]));
        let reason = confirmed["skipped"][0].as_str().unwrap();
        assert!(reason.contains("review the nearby payments"), "{reason}");
        assert_eq!(payments(&owner).await["total"], payment_count);
        assert_eq!(account_balances(&owner).await, balances);
    }
}

#[actix_web::test]
async fn test_split_rolls_back_after_database_rejects_later_allocation() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let first = customer_invoice(&owner, "First Staged Customer", "100.00").await;
    let second = customer_invoice(&owner, "Second Staged Customer", "200.00").await;
    let csv = "Date,Description,Reference,Amount\n2026-09-02,Combined receipt,REF,345.00\n";
    let uploaded = upload(&owner, csv).await;
    let split_url = format!("{}/split", line_path(&uploaded, 0));
    let request = json!({"allocations": [
        {"invoice_id": first["id"], "amount": "115.00"},
        {"invoice_id": second["id"], "amount": "230.00"},
    ]});
    let balances_before = account_balances(&owner).await;

    // The second allocation is inserted only after its payment and journal were flushed.
    app.sql(
        "ALTER TABLE bank_import_line_allocations ADD CONSTRAINT test_reject_second_allocation
         CHECK (amount_zar <> 230.00)",
        &[],
    );
    // Python's test client re-raises the database error; over HTTP nobody catches it.
    assert_eq!(owner.post(&split_url, request.clone()).await.status(), 500);

    assert_eq!(payments(&owner).await["items"], json!([]));
    assert_eq!(account_balances(&owner).await, balances_before);
    for invoice in [&first, &second] {
        let detail = invoice_detail(&owner, invoice).await;
        assert_eq!(detail["balance"], invoice["total_inc_vat"]);
    }
    assert_unmatched(&statement_of(&owner, &uploaded).await["lines"][0]);

    app.sql(
        "ALTER TABLE bank_import_line_allocations DROP CONSTRAINT test_reject_second_allocation",
        &[],
    );
    let retried = owner.post(&split_url, request).await.expect(200);
    assert_eq!(list(&retried["allocations"]).len(), 2);
    assert_all_reconciled(&payments(&owner).await, 2);
}

#[actix_web::test]
async fn test_auto_confirm_preserves_unicode_payment_reference_priority() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let old = customer_invoice(&owner, "Previously paid customer", "100.00").await;
    let paid = record_receipt(&owner, &old, "2026-09-01").await;
    let open = customer_invoice(&owner, "Customer with the open invoice", "100.00").await;
    let document = text(&open, "invoice_number");
    let number = text(&paid, "payment_number");

    // The vowel sign is a combining mark. CPython sees the preceding number as a full token.
    let csv = format!("Date,Description,Amount\n2026-09-10,{number}\u{093f} {document},115.00\n");
    let first = upload(&owner, &csv).await;
    let line = &first["lines"][0];
    assert_eq!(line["suggested_payment_id"], paid["id"]);
    assert_eq!(line["suggested_payment_exact"], true);
    assert_no_auto_match(line);
    let shown = preview(&owner).await;
    let target = row(&shown, "line_id", id_of(line));
    assert_eq!(target["kind"], "payment");
    assert_eq!(target["document_id"], paid["id"]);

    let stale = json!({
        "line_ids": [line["id"]],
        "expected_targets": { (id_of(line)): { "kind": "invoice", "document_id": open["id"] } },
    });
    let refused = owner.post(CONFIRM, stale).await.expect(200);
    assert_eq!(refused["applied"], json!([]));
    assert_eq!(
        refused["skipped"],
        json!([format!(
            "{number}\u{093f} {document}: The match target changed. Refresh the preview."
        )])
    );
    assert_unmatched(&statement_of(&owner, &first).await["lines"][0]);
    assert_eq!(list(&payments(&owner).await["items"]).len(), 1);
    assert_eq!(invoice_detail(&owner, &open).await["balance"], "115.00");

    let linked = owner
        .post(CONFIRM, confirm_payload([target]))
        .await
        .expect(200);
    assert_eq!(linked["applied"][0]["document_id"], paid["id"]);
    assert_eq!(
        statement_of(&owner, &first).await["lines"][0]["matched_payment_id"],
        paid["id"]
    );
    assert_all_reconciled(&payments(&owner).await, 1);

    // Reconciled references still suppress the exact invoice hit on a different bank line.
    let csv = format!("Date,Description,Amount\n2026-09-11,{number}\u{0345} {document},115.00\n");
    let second = upload(&owner, &csv).await;
    let line = &second["lines"][0];
    assert_no_auto_match(line);
    assert_eq!(preview(&owner).await, json!([]));
    let refused = owner.post(CONFIRM, json!({
        "line_ids": [line["id"]],
        "expected_targets": { (id_of(line)): {"kind": "invoice", "document_id": open["id"]} },
    })).await.expect(200);
    assert_eq!(refused["applied"], json!([]));
    assert_eq!(
        refused["skipped"],
        json!([format!(
            "{number}\u{0345} {document}: The previewed target is no longer eligible."
        )])
    );
    assert_unmatched(&statement_of(&owner, &second).await["lines"][0]);
    assert_all_reconciled(&payments(&owner).await, 1);
    assert_eq!(invoice_detail(&owner, &open).await["balance"], "115.00");
}

#[actix_web::test]
async fn test_document_number_before_unicode_mark_can_auto_confirm() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let invoice = customer_invoice(&owner, "Unicode reference customer", "100.00").await;
    let number = text(&invoice, "invoice_number");
    let csv = format!("Date,Description,Amount\n2026-09-10,{number}\u{093f},115.00\n");
    let statement = upload(&owner, &csv).await;
    let line = &statement["lines"][0];
    let suggestions = list(&line["document_suggestions"]);
    assert_eq!(suggestions[0]["document_id"], invoice["id"]);
    assert_eq!(suggestions[0]["auto_match"], true);
    let shown = preview(&owner).await;
    let choice = row(&shown, "line_id", id_of(line));
    assert_eq!(choice["document_id"], invoice["id"]);
    let confirmed = owner
        .post(CONFIRM, confirm_payload([choice]))
        .await
        .expect(200);
    assert_eq!(confirmed["applied"][0]["document_id"], invoice["id"]);
    assert_eq!(invoice_detail(&owner, &invoice).await["balance"], "0.00");
    assert_all_reconciled(&payments(&owner).await, 1);
}

#[actix_web::test]
async fn test_auto_confirm_rolls_back_at_deferred_allocation_check() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let one = customer_invoice(&owner, "Deferred receipt one", "100.00").await;
    let two = customer_invoice(&owner, "Deferred receipt two", "100.00").await;
    let csv = format!(
        "Date,Description,Amount\n2026-09-10,{},115.00\n2026-09-11,{},115.00\n",
        text(&one, "invoice_number"),
        text(&two, "invoice_number"),
    );
    let statement = upload(&owner, &csv).await;
    let previewed = preview(&owner).await;
    assert_eq!(list(&previewed).len(), 2);
    let journals = || {
        app.value(
            "SELECT to_jsonb(count(*)) AS value FROM journal_entries",
            &[],
        )
    };
    let before = journals();
    app.sql(
        "CREATE FUNCTION public.reject_deferred_allocation() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
             IF (SELECT count(*) FROM bank_import_line_allocations) = 2 THEN
                 RAISE check_violation USING MESSAGE = 'deferred bank allocation check';
             END IF;
             RETURN NEW;
         END $$",
        &[],
    );
    app.sql(
        "CREATE CONSTRAINT TRIGGER reject_deferred_allocation AFTER INSERT ON bank_import_line_allocations
         DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION public.reject_deferred_allocation()",
        &[],
    );

    let failed = owner.post(CONFIRM, confirm_payload(list(&previewed))).await;
    assert_eq!(failed.status(), 500, "{}", failed.text());
    assert_eq!(journals(), before);
    assert_eq!(payments(&owner).await["items"], json!([]));
    for invoice in [one, two] {
        assert_eq!(invoice_detail(&owner, &invoice).await["balance"], "115.00");
    }
    for line in list(&statement_of(&owner, &statement).await["lines"]) {
        assert_unmatched(line);
    }
}

fn receipt_effects(app: &TestApp) -> Value {
    app.value(
        "SELECT jsonb_build_array(
            (SELECT count(*) FROM payments),
            (SELECT count(*) FROM journal_entries WHERE document_type = 'payment'),
            (SELECT count(*) FROM books_events WHERE document_type = 'payment'),
            (SELECT count(*) FROM bank_import_line_allocations)
         ) AS value",
        &[],
    )
}

async fn stored_document_case(number: &str, phrase: &str, should_post: bool) {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let invoice = customer_invoice(&owner, "Stored reference customer", "100.00").await;
    app.sql(
        "UPDATE tax_invoices SET invoice_number = $2 WHERE id = $1::uuid",
        &[id_of(&invoice), number],
    );
    let before = account_balances(&owner).await;
    assert_eq!(receipt_effects(&app), json!([0, 0, 0, 0]));
    let csv = format!("Date,Description,Amount\n2026-09-10,{phrase},115.00\n");
    let statement = upload_for(&owner, "1120", &csv).await;
    let line = &statement["lines"][0];
    let suggestion = &line["document_suggestions"][0];
    assert_eq!(suggestion["document_number"], number);
    assert_eq!(suggestion["auto_match"], should_post);
    let shown = preview(&owner).await;
    let selection = json!({
        "line_id": line["id"], "kind": "invoice", "document_id": invoice["id"]
    });
    let confirmed = owner
        .post(CONFIRM, confirm_payload([&selection]))
        .await
        .expect(200);
    let persisted = statement_of(&owner, &statement).await;
    let persisted_line = &persisted["lines"][0];
    if should_post {
        assert_eq!(shown[0]["document_id"], invoice["id"]);
        assert_eq!(confirmed["applied"][0]["document_id"], invoice["id"]);
        assert_eq!(confirmed["skipped"], json!([]));
        assert_eq!(receipt_effects(&app), json!([1, 1, 1, 1]));
        assert_eq!(persisted_line["allocations"][0]["document_number"], number);
        assert_eq!(invoice_detail(&owner, &invoice).await["balance"], "0.00");
        assert_all_reconciled(&payments(&owner).await, 1);
        assert_eq!(
            payment_lines(&app, &persisted_line["matched_payment_id"]),
            [["1120", "115.00", "0.00"], ["1200", "0.00", "115.00"]]
        );
        let after = account_balances(&owner).await;
        assert_eq!(after["1120"], "115.00");
        assert_eq!(after["1100"], before["1100"]);
        assert_eq!(dec(&after["1200"]), Decimal::ZERO);
    } else {
        assert_eq!(shown, json!([]));
        assert_eq!(confirmed["applied"], json!([]));
        assert_eq!(
            confirmed["skipped"],
            json!([format!(
                "{phrase}: The previewed target is no longer eligible."
            )])
        );
        assert_unmatched(persisted_line);
        assert_eq!(invoice_detail(&owner, &invoice).await["balance"], "115.00");
        assert_eq!(receipt_effects(&app), json!([0, 0, 0, 0]));
        assert_eq!(account_balances(&owner).await, before);
    }
}

#[actix_web::test]
async fn overlapping_document_number_can_be_an_exact_match() {
    stored_document_case("..42...", "X..42...42...", true).await;
}

#[actix_web::test]
async fn overlapping_document_number_prevents_ambiguous_posting() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let first = customer_invoice(&owner, "First customer", "100.00").await;
    let second = customer_invoice(&owner, "Second customer", "100.00").await;
    for (invoice, number) in [(&first, "..42..."), (&second, "INV-77")] {
        app.sql(
            "UPDATE tax_invoices SET invoice_number = $2 WHERE id = $1::uuid",
            &[id_of(invoice), number],
        );
    }
    let before = account_balances(&owner).await;
    let statement = upload_for(
        &owner,
        "1120",
        "Date,Description,Amount\n2026-09-10,X..42...42... INV-77,115.00\n",
    )
    .await;
    let shown = preview(&owner).await;
    let selection = json!({
        "line_id": statement["lines"][0]["id"], "kind": "invoice", "document_id": second["id"]
    });
    let confirmed = owner
        .post(CONFIRM, confirm_payload([&selection]))
        .await
        .expect(200);
    assert_eq!(receipt_effects(&app), json!([0, 0, 0, 0]), "{confirmed}");
    assert_eq!(shown, json!([]));
    assert_eq!(confirmed["applied"], json!([]));
    assert_eq!(list(&confirmed["skipped"]).len(), 1);
    assert_unmatched(&statement_of(&owner, &statement).await["lines"][0]);
    assert_eq!(account_balances(&owner).await, before);
    for invoice in [first, second] {
        assert_eq!(invoice_detail(&owner, &invoice).await["balance"], "115.00");
    }
}

#[actix_web::test]
async fn test_stored_document_regex_matches_legacy_ligatures() {
    stored_document_case("INV-ﬅ9", "Receipt INV-ﬆ9", true).await;
}

#[actix_web::test]
async fn test_stored_document_does_not_match_a_case_pair_added_after_unicode_14() {
    stored_document_case("INV-ɤ42", "Receipt INV-Ɤ42", false).await;
}

#[actix_web::test]
async fn test_stored_document_strips_python_whitespace() {
    stored_document_case("\u{1c}INV-8675\u{1f}", "Receipt INV-8675", true).await;
}

#[actix_web::test]
async fn test_stored_payment_reference_case_does_not_use_new_unicode_pair() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let old = customer_invoice(&owner, "Paid Unicode receipt", "100.00").await;
    let paid = record_receipt(&owner, &old, "2026-09-01").await;
    let open = customer_invoice(&owner, "Open Unicode receipt", "100.00").await;
    app.sql(
        "UPDATE payments SET payment_number = 'PAY-Ɤ42' WHERE id = $1::uuid",
        &[id_of(&paid)],
    );
    let description = format!("Receipt PAY-ɤ42 {}", text(&open, "invoice_number"));
    let csv = format!("Date,Description,Amount\n2026-09-10,{description},115.00\n");
    let statement = upload(&owner, &csv).await;
    let line = &statement["lines"][0];
    assert_eq!(line["suggested_payment_id"], Value::Null);
    assert_eq!(line["document_suggestions"][0]["auto_match"], true);
    let shown = preview(&owner).await;
    assert_eq!(shown[0]["kind"], "invoice");
    assert_eq!(shown[0]["document_id"], open["id"]);

    let before = account_balances(&owner).await;
    let stale = json!({"line_id": line["id"], "kind": "payment", "document_id": paid["id"]});
    let refused = owner
        .post(CONFIRM, confirm_payload([&stale]))
        .await
        .expect(200);
    assert_eq!(refused["applied"], json!([]));
    assert_eq!(
        refused["skipped"],
        json!([format!(
            "{description}: The match target changed. Refresh the preview."
        )])
    );
    assert_unmatched(&statement_of(&owner, &statement).await["lines"][0]);
    assert_eq!(payments(&owner).await["items"][0]["is_reconciled"], false);
    assert_eq!(invoice_detail(&owner, &open).await["balance"], "115.00");
    assert_eq!(receipt_effects(&app), json!([1, 1, 1, 0]));
    assert_eq!(account_balances(&owner).await, before);
}

#[actix_web::test]
async fn test_stored_payment_reference_expands_legacy_uppercase() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let invoice = customer_invoice(&owner, "Paid ligature receipt", "100.00").await;
    let paid = record_receipt(&owner, &invoice, "2026-09-01").await;
    app.sql(
        "UPDATE payments SET payment_number = 'PAY-FFI42' WHERE id = $1::uuid",
        &[id_of(&paid)],
    );
    let before = account_balances(&owner).await;
    let statement = upload(
        &owner,
        "Date,Description,Amount\n2026-09-10,Receipt PAY-ﬃ42,115.00\n",
    )
    .await;
    let line = &statement["lines"][0];
    assert_eq!(line["suggested_payment_id"], paid["id"]);
    assert_eq!(line["suggested_payment_exact"], true);
    let shown = preview(&owner).await;
    assert_eq!(shown[0]["kind"], "payment");
    assert_eq!(shown[0]["document_id"], paid["id"]);
    let confirmed = owner
        .post(CONFIRM, confirm_payload(list(&shown)))
        .await
        .expect(200);
    assert_eq!(confirmed["applied"][0]["document_id"], paid["id"]);
    assert_eq!(
        statement_of(&owner, &statement).await["lines"][0]["matched_payment_id"],
        paid["id"]
    );
    assert_all_reconciled(&payments(&owner).await, 1);
    assert_eq!(receipt_effects(&app), json!([1, 1, 1, 0]));
    assert_eq!(account_balances(&owner).await, before);
}
