//! S7 bank import and reconciliation tests.

use std::collections::BTreeSet;

use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, Response, TestApp,
    factories::{
        bank::{
            BANK_IMPORTS, customer_invoice, import_path, line_path, post_statement, receipt,
            upload, upload_to, usd_bill,
        },
        ledger::{account_ids, foreign_account, id_of, list},
    },
    row,
};

const PAYMENTS: &str = "/api/v1/payments";

const SAMPLE_CSV: &str = "Date,Description,Reference,Amount
2026-09-02,Customer payment INV-0001,REF001,1150.00
2026-09-03,Supplier payment BILL-0001,REF002,-1800.00
2026-09-04,Unmatched deposit,REF003,500.00
";

/// The candidates for a line. Open invoices and bills are listed too (BR6); these tests are
/// about the other two.
async fn candidates(client: &Client, line: &str) -> Value {
    let path = format!("{line}/match-candidates");
    client.get(&path).await.expect(200)
}

#[track_caller]
fn assert_no_payments_or_journals(candidates: &Value) {
    assert_eq!(candidates["payments"], json!([]));
    assert_eq!(candidates["journals"], json!([]));
}

fn ids(rows: &Value) -> Vec<&str> {
    list(rows).iter().map(id_of).collect()
}

async fn bank_customer_invoice(owner: &Client) -> Value {
    customer_invoice(owner, "Bank Customer", "1000.00").await
}

async fn receive(owner: &Client, invoice: &Value, paid_on: &str) -> Value {
    let body = receipt(invoice, "1150.00", paid_on);
    owner.post(PAYMENTS, body).await.expect(201)
}

async fn match_line(owner: &Client, line: &str, body: Value) -> Response {
    owner.post(&format!("{line}/match"), body).await
}

/// The journal a payment posted.
fn payment_journal(app: &TestApp, payment: &Value) -> String {
    let id = app.value(
        "SELECT to_jsonb(id) AS value FROM journal_entries
         WHERE document_type = 'payment' AND document_id = $1::uuid",
        &[id_of(payment)],
    );
    id.as_str().expect("the payment's journal").to_owned()
}

async fn post_transactions(owner: &Client, lines: &[&str]) -> Response {
    let csv = format!("Date,Description,Reference,Amount\n{}", lines.join("\n"));
    post_statement(owner, "bank.csv", &[], &csv).await
}

async fn unmatched_lines(owner: &Client) -> Value {
    let path = format!("{BANK_IMPORTS}/unmatched-lines");
    owner.get(&path).await.expect(200)
}

async fn books_events(owner: &Client, statement: &Value) -> Value {
    let path = format!(
        "/api/v1/books-events?document_type=bank_import&document_id={}",
        id_of(statement)
    );
    owner.get(&path).await.expect(200)
}

#[track_caller]
fn assert_signed(event: &Value) {
    for field in ["actor_user_id", "created_at"] {
        assert!(event[field].is_string(), "{field}: {event}");
    }
}

#[actix_web::test]
async fn test_match_marks_payment_reconciled() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let invoice = bank_customer_invoice(&owner).await;
    let payment = receive(&owner, &invoice, "2026-09-02").await;
    assert_eq!(payment["is_reconciled"], false);
    let this_payment = json!({"payment_id": payment["id"]});

    let petty_cash = &account_ids(&owner).await["1120"];
    let wrong = upload_to(&owner, petty_cash, SAMPLE_CSV).await;
    let rejected = match_line(&owner, &line_path(&wrong, 0), this_payment.clone()).await;
    assert_eq!(rejected.status(), 400);
    assert_eq!(
        rejected.detail(),
        "Payment is not posted to this bank account"
    );
    let detail = owner.get(&import_path(&wrong)).await.expect(200);
    assert_eq!(detail["lines"][0]["matched_payment_id"], Value::Null);
    let payments = owner.get(PAYMENTS).await.expect(200);
    assert_eq!(payments["items"][0]["is_reconciled"], false);

    let statement = upload(&owner, SAMPLE_CSV).await;
    let matched = match_line(&owner, &line_path(&statement, 0), this_payment)
        .await
        .expect(200);
    assert_eq!(matched["matched_payment_id"], payment["id"]);

    let payments = owner.get(PAYMENTS).await.expect(200);
    let matched = row(&payments["items"], "id", id_of(&payment));
    assert_eq!(matched["is_reconciled"], true);
    assert_ne!(matched["reconciled_at"], Value::Null);

    // A matched payment cannot be voided under the line: unmatch first (BR3).
    let void = owner
        .post(
            &format!("{PAYMENTS}/{}/void", id_of(&payment)),
            json!({"reason": "wrong customer"}),
        )
        .await;
    assert_eq!(void.status(), 400);
    assert_eq!(void.detail(), "A reconciled payment cannot be voided");
    let still = owner.get(&import_path(&statement)).await.expect(200);
    assert_eq!(still["lines"][0]["matched_payment_id"], payment["id"]);
}

#[actix_web::test]
async fn test_debit_credit_csv_format() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let csv = "Transaction Date,Description,Debit,Credit
2026-09-05,Test debit,100.00,
2026-09-06,Test credit,,200.00
";
    let statement = upload(&owner, csv).await;
    assert_eq!(statement["lines"][0]["amount_zar"], "-100.00");
    assert_eq!(statement["lines"][1]["amount_zar"], "200.00");
}

#[actix_web::test]
async fn test_manual_match_candidates_find_entries_older_than_the_list_page() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let invoice = bank_customer_invoice(&owner).await;
    let old_payment = receive(&owner, &invoice, "2026-09-01").await;

    let accounts = account_ids(&owner).await;
    let create_journal = async |amount: &str, bank_code: &str, status: &str| {
        let body = json!({
            "entry_date": "2026-09-01",
            "status": status,
            "lines": [
                {"account_id": accounts[bank_code], "debit_zar": amount},
                {"account_id": accounts["4000"], "credit_zar": amount},
            ],
        });
        owner.post("/api/v1/journals", body).await.expect(201)
    };
    let old_journal = create_journal("1150.00", "1100", "posted").await;
    // Some deposits post a payment-type journal without a Payment record.
    let deposits = app.sql(
        "UPDATE journal_entries SET document_type = 'payment', document_id = gen_random_uuid() WHERE id = $1::uuid",
        &[id_of(&old_journal)],
    );
    assert_eq!(deposits, 1);
    create_journal("1149.99", "1100", "posted").await;
    create_journal("1150.00", "1110", "posted").await;
    create_journal("1150.00", "1100", "draft").await;

    app.sql(
        "INSERT INTO payments (id, payment_number, direction, invoice_id, amount, currency, amount_zar, paid_on, created_at, updated_at)
         SELECT gen_random_uuid(), 'NEWER-' || lpad(i::text, 3, '0'), 'in', $1::uuid, 1, 'ZAR', 1, '2026-09-29', now(), now()
         FROM generate_series(0, 100) i",
        &[id_of(&invoice)],
    );
    app.sql(
        "INSERT INTO journal_entries (id, document_type, document_id, status, entry_date, created_at)
         SELECT gen_random_uuid(), 'invoice', gen_random_uuid(), 'posted', '2026-09-29', now()
         FROM generate_series(0, 100)",
        &[],
    );
    for (resource, older) in [("payments", &old_payment), ("journals", &old_journal)] {
        let page = owner
            .get(&format!("/api/v1/{resource}?limit=100"))
            .await
            .expect(200);
        assert!(!ids(&page["items"]).contains(&id_of(older)), "{resource}");
    }

    let csv = "Date,Description,Amount
2026-09-30,Settlement,1150.00
2026-09-30,Other settlement,1150.00
2026-09-30,Outgoing,-1150.00";
    let statement = upload(&owner, csv).await;
    let path = |description: &str| {
        let line = row(&statement["lines"], "description", description);
        format!("{}/lines/{}", import_path(&statement), id_of(line))
    };
    let settlement = row(&statement["lines"], "description", "Settlement");
    assert_eq!(settlement["suggested_payment_id"], Value::Null);

    let found = candidates(&owner, &path("Settlement")).await;
    assert_eq!(ids(&found["payments"]), [id_of(&old_payment)]);
    assert_eq!(ids(&found["journals"]), [id_of(&old_journal)]);
    assert_no_payments_or_journals(&candidates(&owner, &path("Outgoing")).await);

    let other = path("Other settlement");
    let by_journal = json!({"journal_id": payment_journal(&app, &old_payment)});
    let payment_match = match_line(&owner, &path("Settlement"), by_journal)
        .await
        .expect(200);
    assert_eq!(payment_match["matched_payment_id"], old_payment["id"]);
    assert_eq!(payment_match["matched_journal_id"], Value::Null);
    match_line(&owner, &other, json!({"payment_id": old_payment["id"]}))
        .await
        .expect(400);
    let found = candidates(&owner, &other).await;
    assert_eq!(found["payments"], json!([]));
    assert_eq!(ids(&found["journals"]), [id_of(&old_journal)]);
    let journal_match = match_line(&owner, &other, json!({"journal_id": old_journal["id"]}))
        .await
        .expect(200);
    assert_eq!(
        journal_match["matched_journal_number"],
        old_journal["journal_number"]
    );
    owner
        .get(&format!("{other}/match-candidates"))
        .await
        .expect(400);
}

#[actix_web::test]
async fn test_manual_match_candidates_use_posted_bank_account_and_zar_value() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let bill = usd_bill(&owner, "Bank Supplier").await;
    let payment = json!({
        "direction": "out",
        "bill_id": bill["id"],
        "amount": "40.00",
        "currency": "USD",
        "fx_to_zar": "19.00",
        "paid_on": "2026-09-10",
    });
    let payment = owner.post(PAYMENTS, payment).await.expect(201);
    let accounts = account_ids(&owner).await;
    let upload_line = async |bank_code: &str, amount: &str| {
        let csv = format!("Date,Description,Amount\n2026-09-30,FX settlement,{amount}");
        line_path(&upload_to(&owner, &accounts[bank_code], &csv).await, 0)
    };
    let bank = upload_line("1100", "-760.00").await;
    let card = upload_line("1110", "-760.00").await;
    let foreign_amount = upload_line("1100", "-40.00").await;
    let reversal_amount = upload_line("1100", "760.00").await;

    let found = candidates(&owner, &bank).await;
    assert_eq!(ids(&found["payments"]), [id_of(&payment)]);
    assert_eq!(found["payments"][0]["amount_zar"], "-760.00");
    assert_eq!(found["journals"], json!([]));
    for line in [&card, &foreign_amount, &reversal_amount] {
        assert_no_payments_or_journals(&candidates(&owner, line).await);
    }

    let (card_import, _) = card.split_once("/lines/").unwrap();
    let (_, bank_line) = bank.split_once("/lines/").unwrap();
    owner
        .get(&format!("{card_import}/lines/{bank_line}/match-candidates"))
        .await
        .expect(404);

    owner
        .post(
            &format!("{PAYMENTS}/{}/void", id_of(&payment)),
            json!({"reason": "Synthetic duplicate"}),
        )
        .await
        .expect(200);
    for line in [&bank, &reversal_amount] {
        assert_no_payments_or_journals(&candidates(&owner, line).await);
    }

    let path = format!("{bank}/match-candidates");
    app.anonymous().get(&path).await.expect(401);
    let till = app.staff("till-bank-candidates@example.com", "till").await;
    till.get(&path).await.expect(403);
}

#[actix_web::test]
async fn test_manual_match_candidates_cannot_read_another_tenants_import() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let other_team = app.add_team("other-banks");
    let other_bank = foreign_account(&app, other_team, "1100", "Other Bank", true);
    let other_team = other_team.to_string();
    let (statement, line) = (Uuid::new_v4().to_string(), Uuid::new_v4().to_string());
    app.sql(
        "INSERT INTO bank_imports (id, team_id, account_id, filename, line_count, created_at, updated_at)
         VALUES ($1::uuid, $2::uuid, $3::uuid, 'other-bank.csv', 1, now(), now())",
        &[&statement, &other_team, &other_bank],
    );
    app.sql(
        "INSERT INTO bank_import_lines (id, team_id, import_id, transaction_date, description, amount_zar, created_at, updated_at)
         VALUES ($1::uuid, $2::uuid, $3::uuid, '2026-09-30', 'Other company''s settlement', 1150.00, now(), now())",
        &[&line, &other_team, &statement],
    );

    let path = format!("{BANK_IMPORTS}/{statement}/lines/{line}/match-candidates");
    let hidden = owner.get(&path).await;
    assert_eq!(hidden.status(), 404);
    // Not the answer of a route that does not exist.
    assert_ne!(hidden.detail(), "Not Found");
}

#[actix_web::test]
async fn test_payment_candidate_cannot_reuse_a_legacy_journal_match() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let invoice = bank_customer_invoice(&owner).await;
    let payment = receive(&owner, &invoice, "2026-09-02").await;
    let journal_id = payment_journal(&app, &payment);
    let csv = "Date,Description,Amount
2026-09-02,Legacy match,1150.00
2026-09-03,Duplicate line,1150.00";
    let statement = upload(&owner, csv).await;
    assert_eq!(list(&statement["lines"]).len(), 2);
    let legacy = app.sql(
        "UPDATE bank_import_lines SET matched_journal_id = $1::uuid WHERE id = $2::uuid",
        &[&journal_id, id_of(&statement["lines"][0])],
    );
    assert_eq!(legacy, 1);

    let new_line = line_path(&statement, 1);
    assert_no_payments_or_journals(&candidates(&owner, &new_line).await);
    match_line(&owner, &new_line, json!({"payment_id": payment["id"]}))
        .await
        .expect(400);
}

#[actix_web::test]
async fn test_csv_import_reads_decimal_comma_and_reports_invalid_row() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let valid = "Date,Description,Amount\n2026-09-04,Deposit,\"1 000,50\"\n";
    for invalid in [
        "2026-09-05,Deposit,\"1,00,50\"\n",
        "2026-09-05,Deposit,1000,50\n",
    ] {
        let csv = format!("{valid}{invalid}");
        let refused = post_statement(&owner, "bank.csv", &[], &csv).await;
        assert_eq!(refused.status(), 400);
        let detail = refused.detail();
        assert!(detail.starts_with("Row 3:"), "{detail}");
        assert!(detail.contains("50"), "{detail}");
    }
    assert_eq!(owner.get(BANK_IMPORTS).await.expect(200), json!([]));

    let statement = upload(&owner, valid).await;
    assert_eq!(statement["lines"][0]["amount_zar"], "1000.50");
}

#[actix_web::test]
async fn test_cannot_import_same_statement_twice() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let line = "2026-09-04,Deposit,REF3,500.00";
    post_transactions(&owner, &[line]).await.expect(201);
    let repeat = post_transactions(&owner, &[line]).await;
    assert_eq!(repeat.status(), 400);
    assert_eq!(repeat.detail(), "This statement is already imported.");
    assert_eq!(list(&unmatched_lines(&owner).await).len(), 1);
}

#[actix_web::test]
async fn test_overlapping_statement_skips_only_equal_lines() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let first = [
        "2026-09-04,Deposit,,500.00",
        "2026-09-04,Deposit,REF3,500.00",
    ];
    post_transactions(&owner, &first).await.expect(201);
    let overlap = [
        "2026-09-04,Deposit,,500",
        "2026-09-04,Deposit,REF3,500",
        "2026-09-04,Deposit,REF4,500.00",
        "2026-09-04,Deposit,REF3,500.01",
        "2026-09-04,Transfer,REF3,500.00",
        "2026-09-05,Deposit,REF3,500.00",
    ];
    let overlap = post_transactions(&owner, &overlap).await.expect(201);
    assert_eq!(overlap["skipped_duplicate_count"], 2);
    assert_eq!(overlap["line_count"], 4);
}

#[actix_web::test]
async fn test_duplicate_rows_in_one_file_preserve_multiplicity() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let line = "2026-09-04,Card purchase,REF3,-500.00";
    let first = post_transactions(&owner, &[line; 2]).await.expect(201);
    assert_eq!(list(&first["lines"]).len(), 2);
    post_transactions(&owner, &[line; 2]).await.expect(400);
    let third = post_transactions(&owner, &[line; 3]).await.expect(201);
    assert_eq!(third["skipped_duplicate_count"], 2);
    assert_eq!(list(&third["lines"]).len(), 1);
}

#[actix_web::test]
async fn test_exclude_and_restore_bank_line() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let statement = post_transactions(&owner, &["2026-09-04,Wrong account,REF3,500.00"])
        .await
        .expect(201);
    let line_id = id_of(&statement["lines"][0]);
    let line_url = line_path(&statement, 0);
    let exclude = async |excluded: bool| {
        let path = format!("{line_url}/exclusion");
        owner
            .patch(&path, json!({"excluded": excluded}))
            .await
            .expect(204);
    };

    exclude(true).await;
    assert_eq!(unmatched_lines(&owner).await, json!([]));
    let counts = owner
        .get(&format!("{BANK_IMPORTS}/unmatched-counts"))
        .await
        .expect(200);
    assert_eq!(row(&counts, "account_code", "1100")["unmatched_count"], 0);
    let detail = owner.get(&import_path(&statement)).await.expect(200);
    assert!(detail["lines"][0]["excluded_at"].is_string());
    let summary = owner.get(BANK_IMPORTS).await.expect(200)[0].clone();
    assert_eq!(
        ["matched_count", "unmatched_count", "excluded_count"].map(|name| &summary[name]),
        [&json!(0), &json!(0), &json!(1)]
    );
    let denied = match_line(
        &owner,
        &line_url,
        json!({"journal_id": Uuid::new_v4().to_string()}),
    )
    .await;
    assert_eq!(
        denied.detail(),
        "Restore the excluded line before matching it."
    );

    // The month-end summary must not report an excluded line as still unmatched.
    let pre_lock = async || {
        let path = "/api/v1/reports/pre-lock?from=2026-09-01&to=2026-09-30";
        let report = owner.get(path).await.expect(200);
        let bank = row(&report["banks"], "code", "1100");
        json!([bank["first_unmatched"], bank["matched_through"]])
    };
    assert_eq!(pre_lock().await, json!([null, "2026-09-04"]));

    exclude(false).await;
    assert_eq!(ids(&unmatched_lines(&owner).await), [line_id]);
    assert_eq!(pre_lock().await, json!(["2026-09-04", null]));
    let events = books_events(&owner, &statement).await;
    let notes: BTreeSet<&str> = list(&events)
        .iter()
        .map(|event| event["note"].as_str().unwrap())
        .collect();
    let excluded = format!("Excluded bank line {line_id}. Not a transaction of this account.");
    let restored = format!("Restored bank line {line_id}.");
    assert_eq!(notes, BTreeSet::from([excluded.as_str(), &restored]));
    list(&events).iter().for_each(assert_signed);
}

#[actix_web::test]
async fn test_delete_unmatched_import_records_actor_and_allows_reupload() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let line = "2026-09-04,Wrong account,REF3,500.00";
    let statement = post_transactions(&owner, &[line]).await.expect(201);
    let url = import_path(&statement);
    owner.delete(&url).await.expect(204);
    owner.get(&url).await.expect(404);
    assert_eq!(unmatched_lines(&owner).await, json!([]));
    let event = books_events(&owner, &statement).await[0].clone();
    assert_eq!(event["note"], "Deleted bank import bank.csv (1 line).");
    assert_signed(&event);
    post_transactions(&owner, &[line]).await.expect(201);
}

#[actix_web::test]
async fn test_delete_and_exclude_are_refused_after_matching() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let invoice = bank_customer_invoice(&owner).await;
    let statement = post_transactions(&owner, &["2026-09-04,Customer payment,REF3,1150.00"])
        .await
        .expect(201);
    let url = import_path(&statement);
    let line_url = line_path(&statement, 0);
    owner
        .post(
            &format!("{line_url}/match-document"),
            json!({"invoice_id": invoice["id"]}),
        )
        .await
        .expect(200);
    owner
        .patch(&format!("{line_url}/exclusion"), json!({"excluded": true}))
        .await
        .expect(400);
    let deleted = owner.delete(&url).await;
    assert_eq!(deleted.status(), 400);
    assert_eq!(
        deleted.detail(),
        "Cannot delete this import. 1 line is matched."
    );
    let detail = owner.get(&url).await.expect(200);
    assert!(detail["lines"][0]["matched_payment_id"].is_string());
}

#[actix_web::test]
async fn test_statement_balance_uses_ledger_through_closing_date() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let accounts = account_ids(&owner).await;
    let balance = async |code: &str| {
        let account = &accounts[code];
        let path = format!("{BANK_IMPORTS}/statement-balance?account_id={account}");
        let answer = owner.get(&path).await;
        // An empty body would read as `null` too.
        assert_eq!(answer.status(), 200, "{}", answer.text());
        answer.json()
    };
    assert_eq!(balance("1100").await, Value::Null);

    for (date, amount, status) in [
        ("2026-09-01", "1000.00", "posted"),
        ("2026-09-05", "500.00", "posted"),
        ("2026-09-06", "200.00", "posted"),
        ("2026-09-05", "700.00", "draft"),
    ] {
        let body = json!({
            "entry_date": date,
            "status": status,
            "lines": [
                {"account_id": accounts["1100"], "debit_zar": amount},
                {"account_id": accounts["3000"], "credit_zar": amount},
            ],
        });
        owner.post("/api/v1/journals", body).await.expect(201);
    }

    let closing = [
        ("closing_date", "2026-09-05"),
        ("closing_balance_zar", "250.00"),
    ];
    let statement = post_statement(&owner, "bank.csv", &closing, SAMPLE_CSV)
        .await
        .expect(201);
    assert_eq!(statement["closing_date"], "2026-09-05");
    assert_eq!(
        balance("1100").await,
        json!({
            "closing_date": "2026-09-05",
            "closing_balance_zar": "250.00",
            "books_balance_zar": "1500.00",
            "difference_zar": "1250.00",
        })
    );
    assert_eq!(balance("1110").await, Value::Null);

    let close = async |date: Option<&str>, amount: Option<&str>| {
        let path = format!("{}/statement-closing", import_path(&statement));
        let body = json!({"closing_date": date, "closing_balance_zar": amount});
        owner.patch(&path, body).await
    };
    close(None, Some("10.00")).await.expect(400);
    close(Some("2026-09-06"), Some("1700.00")).await.expect(204);
    assert_eq!(balance("1100").await["difference_zar"], "0.00");
    close(None, None).await.expect(204);
    assert_eq!(balance("1100").await, Value::Null);
}

#[actix_web::test]
async fn test_bank_upload_persists_if_suggestion_read_fails() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let invoice = bank_customer_invoice(&owner).await;
    let payment = receive(&owner, &invoice, "2026-09-02").await;
    app.sql(
        "ALTER TABLE payments DROP CONSTRAINT ck_payments_direction,
                              DROP CONSTRAINT ck_payments_direction_target",
        &[],
    );
    app.sql(
        "UPDATE payments SET direction = 'invalid' WHERE id = $1::uuid",
        &[id_of(&payment)],
    );

    let csv = "Date,Description,Amount\n2026-09-02,Already recorded receipt,1150.00\n";
    let failed = post_statement(&owner, "committed.csv", &[], csv).await;
    assert_eq!(failed.status(), 500, "{}", failed.text());

    let statements = owner.get(BANK_IMPORTS).await.expect(200);
    let statement = row(&statements, "filename", "committed.csv");
    assert_eq!(statement["line_count"], 1);
    let duplicate = post_statement(&owner, "retry.csv", &[], csv).await;
    assert_eq!(duplicate.status(), 400, "{}", duplicate.text());
    assert_eq!(duplicate.detail(), "This statement is already imported.");

    app.sql(
        "UPDATE payments SET direction = 'in' WHERE id = $1::uuid",
        &[id_of(&payment)],
    );
    let saved = owner.get(&import_path(statement)).await.expect(200);
    assert_eq!(saved["lines"][0]["suggested_payment_id"], payment["id"]);
}

#[actix_web::test]
async fn test_bank_upload_accepts_space_padded_day_in_year_first_dates() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let csv = "Date,Description,Amount\n2026-12- 7,December receipt,10.00\n2026/12/ 8,December receipt,11.00\n";
    let saved = upload(&owner, csv).await;
    assert_eq!(saved["lines"][0]["transaction_date"], "2026-12-07");
    assert_eq!(saved["lines"][1]["transaction_date"], "2026-12-08");
}

async fn bank_multipart(owner: &Client, parts: &[(&str, Option<&str>, &str)]) -> Response {
    use actix_web::http::Method;

    let mut body = String::new();
    for (name, filename, content) in parts {
        body.push_str(&format!(
            "--bank-order\r\nContent-Disposition: form-data; name=\"{name}\""
        ));
        if let Some(filename) = filename {
            body.push_str(&format!(
                "; filename=\"{filename}\"\r\nContent-Type: text/csv"
            ));
        }
        body.push_str(&format!("\r\n\r\n{content}\r\n"));
    }
    body.push_str("--bank-order--\r\n");
    owner
        .request(Method::POST, BANK_IMPORTS)
        .bytes("multipart/form-data; boundary=bank-order", body)
        .send()
        .await
}

#[actix_web::test]
async fn test_bank_multipart_file_and_metadata_use_parameter_order_and_last_parts() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let check = |response: Response, expected: &[(&str, &str)]| {
        assert_eq!(response.status(), 422, "{}", response.text());
        let body = response.json();
        let actual: Vec<_> = list(&body["detail"])
            .iter()
            .map(|issue| {
                (
                    issue["loc"][1].as_str().unwrap(),
                    issue["type"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(actual, expected, "{body}");
    };
    check(
        bank_multipart(&owner, &[("closing_date", None, "invalid-date")]).await,
        &[
            ("file", "missing"),
            ("closing_date", "date_from_datetime_parsing"),
        ],
    );

    let older = "Date,Description,Amount\n2026-09-10,Earlier receipt,10.00\n";
    let latest = "Date,Description,Amount\n2026-09-11,Selected receipt,11.00\n";
    for (field, kind) in [
        ("account_id", "uuid_type"),
        ("closing_balance_zar", "decimal_type"),
        ("closing_date", "date_type"),
    ] {
        check(
            bank_multipart(
                &owner,
                &[
                    ("file", Some("correct.csv"), latest),
                    (field, Some("wrong.csv"), "not metadata"),
                ],
            )
            .await,
            &[(field, kind)],
        );
    }

    let wrong = bank_multipart(
        &owner,
        &[
            ("file", Some("selected.csv"), latest),
            ("file", None, "not a file"),
        ],
    )
    .await;
    assert_eq!(
        wrong.json()["detail"][0]["msg"],
        "Value error, Expected UploadFile, received: <class 'str'>",
    );
    check(wrong, &[("file", "value_error")]);

    let chosen = bank_multipart(
        &owner,
        &[
            ("file", Some("earlier.csv"), older),
            ("closing_balance_zar", None, "20.00"),
            ("closing_date", None, "2026-09-10"),
            ("file", Some("selected.csv"), latest),
            ("closing_balance_zar", None, ""),
            ("closing_date", None, ""),
        ],
    )
    .await
    .expect(201);
    assert_eq!(chosen["filename"], "selected.csv");
    assert_eq!(chosen["lines"][0]["description"], "Selected receipt");
    assert_eq!(chosen["closing_balance_zar"], Value::Null);
    assert_eq!(chosen["closing_date"], Value::Null);
    assert_eq!(list(&owner.get(BANK_IMPORTS).await.expect(200)).len(), 1);
}

#[actix_web::test]
async fn statement_subtraction_replays_without_rounding_the_operands_first() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    // Both differences are just below half a cent. Rounding the second
    // operand to 28 decimal places first would turn both into ties.
    let fresh = upload(
        &owner,
        "Date,Description,Debit,Credit\n\
         2026-09-02,Deposit,-1.005,-0.00000000000000000000000000051\n\
         2026-09-02,Withdrawal,-0.00000000000000000000000000051,-1.005\n",
    )
    .await;
    assert_eq!(fresh["lines"][0]["amount_zar"], "1.00");
    assert_eq!(fresh["lines"][1]["amount_zar"], "-1.00");
    let repeat = post_statement(
        &owner,
        "rounded.csv",
        &[],
        "Date,Description,Amount\n\
         2026-09-02,Deposit,1.00499999999999999999999999999\n\
         2026-09-02,Withdrawal,-1.00499999999999999999999999999\n",
    )
    .await;
    assert_eq!(repeat.status(), 400, "{}", repeat.text());
    assert_eq!(repeat.detail(), "This statement is already imported.");
}

#[actix_web::test]
async fn statement_subtraction_replays_against_stored_cents_in_both_directions() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let rounded = "Date,Description,Amount\n2026-09-02,Deposit,1.01\n2026-09-02,Withdrawal,-1.01\n";
    let sides = "Date,Description,Debit,Credit\n\
        2026-09-02,Deposit,-1.005,-0.0000000000000000000000000001\n\
        2026-09-02,Withdrawal,-0.0000000000000000000000000001,-1.005\n";
    let first = upload(&owner, rounded).await;
    let replay = post_statement(&owner, "same.csv", &[], sides).await;
    assert_eq!(replay.status(), 400, "{}", replay.text());
    assert_eq!(replay.detail(), "This statement is already imported.");
    let overlap = upload(&owner, &format!("{sides}2026-09-03,Fresh,,4.50\n")).await;
    assert_eq!(overlap["skipped_duplicate_count"], 2);
    assert_eq!(overlap["line_count"], 1);
    assert_eq!(overlap["lines"][0]["description"], "Fresh");
    let original = owner.get(&import_path(&first)).await.expect(200);
    assert_eq!(original["lines"], first["lines"]);

    let fresh = upload(&owner, &sides.replace("09-02", "09-04")).await;
    assert_eq!(fresh["lines"][0]["amount_zar"], "1.01");
    assert_eq!(fresh["lines"][1]["amount_zar"], "-1.01");
    let reverse = post_statement(
        &owner,
        "reverse.csv",
        &[],
        &rounded.replace("09-02", "09-04"),
    )
    .await;
    assert_eq!(reverse.status(), 400, "{}", reverse.text());
    assert_eq!(reverse.detail(), "This statement is already imported.");
    // A single signed amount goes straight to cents, without subtraction rounding.
    let direct = upload(
        &owner,
        "Date,Description,Amount\n2026-09-02,Deposit,1.0049999999999999999999999999\n",
    )
    .await;
    assert_eq!(direct["lines"][0]["amount_zar"], "1.00");
    assert_eq!(list(&owner.get(BANK_IMPORTS).await.expect(200)).len(), 4);
    assert_eq!(owner.get(PAYMENTS).await.expect(200)["items"], json!([]));
}

#[actix_web::test]
async fn statement_reads_every_row_before_refusing_an_oversized_amount() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let oversized = format!(
        "Date,Description,Debit,Credit\n2026-09-02,Too much,,8{}\n",
        "0".repeat(28)
    );
    // The fault a person can correct wins over the amount no column can hold.
    for (row, detail) in [
        ("someday,Deposit,,1.00", "Unrecognised date format: someday"),
        (
            "2026-09-02,Deposit,1.00,1.00",
            "Row 3: both debit and credit are set",
        ),
    ] {
        let refused = post_statement(&owner, "big.csv", &[], &format!("{oversized}{row}\n")).await;
        assert_eq!(refused.status(), 400, "{}", refused.text());
        assert_eq!(refused.detail(), detail);
    }
    let refused = post_statement(&owner, "big.csv", &[], &oversized).await;
    assert_eq!(refused.status(), 500, "{}", refused.text());
    assert_eq!(owner.get(BANK_IMPORTS).await.expect(200), json!([]));
}

#[actix_web::test]
async fn statement_amounts_with_more_decimals_than_postgres_keeps_are_refused() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let one = |places: usize| format!("1.{}", "0".repeat(places));
    let tiny = |places: usize| format!("0.{}1", "0".repeat(places - 1));
    let signed = |cell: &str| format!("Date,Description,Amount\n2026-09-02,Fee,{cell}\n");
    let sides = |cell: &str| format!("Date,Description,Debit,Credit\n2026-09-02,Fee,,{cell}\n");
    // Python fails to save these and answers 500. Rust says what is wrong.
    for csv in [
        signed(&one(16_384)),
        signed(&one(100_000)),
        sides(&tiny(16_384)),
    ] {
        let refused = post_statement(&owner, "long.csv", &[], &csv).await;
        assert!(refused.status() >= 400, "{}", refused.text());
    }
    assert_eq!(owner.get(BANK_IMPORTS).await.expect(200), json!([]));
    let kept = upload(&owner, &signed(&one(16_383))).await;
    assert_eq!(kept["lines"][0]["amount_zar"], "1.00");
    // The difference of a debit and a credit is rounded to 28 digits before it is saved.
    let kept = upload(&owner, &sides(&one(100_000)).replace("09-02", "09-03")).await;
    assert_eq!(kept["lines"][0]["amount_zar"], "1.00");
}

#[actix_web::test]
async fn test_replay_strips_python_whitespace_before_deduplication() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let first = upload(
        &owner,
        "Date,Description,Reference,Amount\n2026-09-02,Synthetic receipt,,12.34\n",
    )
    .await;

    let csv =
        "Date,Description,Reference,Amount\n2026-09-02,\u{1c}Synthetic receipt,\u{1f},12.34\n";
    let repeat = post_statement(&owner, "replay.csv", &[], csv).await;
    assert_eq!(repeat.status(), 400, "{}", repeat.text());
    assert_eq!(repeat.detail(), "This statement is already imported.");

    // A genuine new movement in an overlapping statement must still be retained.
    let csv = format!(
        "\u{1e}Date,Description,Reference,Amount\n\u{1c},\u{1d},\u{1f},\n{}2026-09-03,New movement,,3.45\n",
        csv.split_once('\n').unwrap().1,
    );
    let overlap = upload(&owner, &csv).await;
    assert_eq!(overlap["skipped_duplicate_count"], 1);
    assert_eq!(overlap["line_count"], 1);
    assert_eq!(overlap["lines"][0]["description"], "New movement");
    let stored = owner.get(&import_path(&first)).await.expect(200);
    assert_eq!(stored["lines"][0]["id"], first["lines"][0]["id"]);
    assert_eq!(stored["lines"][0]["description"], "Synthetic receipt");
    assert_eq!(stored["lines"][0]["reference"], Value::Null);
    assert_eq!(list(&owner.get(BANK_IMPORTS).await.expect(200)).len(), 2);
    assert_eq!(owner.get(PAYMENTS).await.expect(200)["items"], json!([]));
}

#[actix_web::test]
async fn test_bank_unmatch_commits_before_response_suggestion_failure() {
    use crate::support::factories::ledger::account_balances;

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let unrelated = bank_customer_invoice(&owner).await;
    let corrupt = receive(&owner, &unrelated, "2026-09-02").await;
    let invoice = customer_invoice(&owner, "Reversed receipt customer", "1000.00").await;
    let before = account_balances(&owner).await;
    let statement = upload(
        &owner,
        "Date,Description,Amount\n2026-09-02,Reversed receipt,1150.00\n",
    )
    .await;
    let url = line_path(&statement, 0);
    let matched = owner
        .post(
            &format!("{url}/match-document"),
            json!({"invoice_id": invoice["id"]}),
        )
        .await
        .expect(200);

    // Reversal uses the linked receipt. Only the response's suggestion read
    // touches the unrelated payment with an unreadable direction.
    app.sql(
        "ALTER TABLE payments DROP CONSTRAINT ck_payments_direction,
                              DROP CONSTRAINT ck_payments_direction_target",
        &[],
    );
    let set_direction = |direction: &str| {
        app.sql(
            "UPDATE payments SET direction = $2 WHERE id = $1::uuid",
            &[id_of(&corrupt), direction],
        );
    };
    set_direction("invalid");
    let failed = owner.post(&format!("{url}/unmatch"), json!({})).await;
    set_direction("in");
    assert_eq!(failed.status(), 500, "{}", failed.text());

    let saved = owner.get(&import_path(&statement)).await.expect(200);
    assert_eq!(saved["lines"][0]["matched_payment_id"], Value::Null);
    assert_eq!(saved["lines"][0]["allocations"], json!([]));
    let found = owner.get(PAYMENTS).await.expect(200);
    let reversed = row(
        &found["items"],
        "id",
        matched["matched_payment_id"].as_str().unwrap(),
    );
    assert_eq!(reversed["is_voided"], true);
    assert_eq!(reversed["is_reconciled"], false);
    assert_eq!(account_balances(&owner).await, before);
    let events = books_events(&owner, &statement).await;
    assert_eq!(
        list(&events).last().unwrap()["note"],
        format!(
            "Bank line unmatched: Reversed receipt; voided {}.",
            reversed["payment_number"].as_str().unwrap()
        )
    );
}
