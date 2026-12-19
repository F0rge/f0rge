//! Payment method/reference, voiding, open documents and the payments workspace.

use actix_web::rt::spawn;
use chrono::Utc;
use firstout_backend::domain::time::shop_date;
use rust_decimal::Decimal;
use serde_json::{Value, json};

use crate::support::{
    Client, Response, TestApp,
    factories::{
        bank::supplier_bill,
        concurrency::RowLock,
        customers::create_customer,
        invoices::create_invoice,
        ledger::{account_balances, dec, id_of, list, money},
    },
    row,
};

const PAYMENTS: &str = "/api/v1/payments";

fn today() -> String {
    shop_date(Utc::now()).to_string()
}

/// R1 150.00, issued today.
async fn invoice(client: &Client, name: &str) -> Value {
    let customer = create_customer(client, name).await;
    create_invoice(client, &customer, &today(), "1000.00", "Desk").await
}

/// USD 100 at 18.00, issued today.
async fn usd_bill(client: &Client, name: &str) -> Value {
    let extra = json!({"fx_to_zar": "18.00", "issue_date": today()});
    supplier_bill(client, name, "USD", "100.00", extra).await
}

fn pay_in(invoice: &Value, amount: &str, tender: &str) -> Value {
    json!({
        "direction": "in",
        "invoice_id": invoice["id"],
        "amount": amount,
        "currency": "ZAR",
        "paid_on": today(),
        "tender": tender,
    })
}

fn pay_out(bill: &Value, amount: &str, fx_to_zar: &str) -> Value {
    json!({
        "direction": "out",
        "bill_id": bill["id"],
        "amount": amount,
        "currency": "USD",
        "fx_to_zar": fx_to_zar,
        "paid_on": today(),
        "tender": "eft",
    })
}

async fn void(client: &Client, payment: &Value, reason: &str) -> Response {
    let path = format!("{PAYMENTS}/{}/void", id_of(payment));
    client.post(&path, json!({"reason": reason})).await
}

/// The rows the payments workspace finds. `query` may set `q`, `filters` and `lifecycle`.
async fn workspace(client: &Client, mut query: Value) -> Value {
    query["sort"] = json!({"field": "paid_on", "direction": "desc"});
    client
        .post("/api/v1/record-workspaces/payments/query", query)
        .await
        .expect(200)["items"]
        .clone()
}

async fn summary(client: &Client) -> Value {
    client.get(&format!("{PAYMENTS}/summary")).await.expect(200)
}

#[actix_web::test]
async fn test_payment_records_method_and_reference() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let invoice = invoice(&owner, "Method Customer").await;
    let mut payment = pay_in(&invoice, "100.00", "eft");
    payment["reference"] = json!("  FNB 123  ");
    let body = owner.post(PAYMENTS, payment).await.expect(201);
    assert_eq!(body["tender"], "eft");
    assert_eq!(body["reference"], "FNB 123");
    assert_eq!(body["party_name"], "Method Customer");
    assert_eq!(body["document_number"], invoice["invoice_number"]);
    assert_eq!(body["is_voided"], false);

    let by_eft = json!([{"field": "tender", "operator": "eq", "value": "eft"}]);
    let found = workspace(&owner, json!({"q": "FNB 123", "filters": by_eft})).await;
    let found: Vec<&str> = list(&found).iter().map(id_of).collect();
    assert_eq!(found, [id_of(&body)]);

    owner
        .post(PAYMENTS, pay_in(&invoice, "1.00", "cheque"))
        .await
        .expect(422);
}

#[actix_web::test]
async fn test_payment_over_balance_is_rejected() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let invoice = invoice(&owner, "Over Customer").await;
    let refused = owner
        .post(PAYMENTS, pay_in(&invoice, "1150.01", "cash"))
        .await;
    assert_eq!(refused.status(), 400);
    assert!(
        refused.detail().contains("still owing"),
        "{}",
        refused.detail()
    );
}

#[actix_web::test]
async fn test_void_reverses_invoice_balance_and_ledger() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let before = account_balances(&owner).await;
    let invoice = invoice(&owner, "Void Customer").await;
    let payment = owner
        .post(PAYMENTS, pay_in(&invoice, "400.00", "card"))
        .await
        .expect(201);
    let summary_before = summary(&owner).await;

    let voided = void(&owner, &payment, "  Captured twice ")
        .await
        .expect(200);
    assert_eq!(voided["is_voided"], true);
    assert_eq!(voided["void_reason"], "Captured twice");
    assert_ne!(voided["voided_at"], Value::Null);

    let detail = owner
        .get(&format!("/api/v1/invoices/{}", id_of(&invoice)))
        .await
        .expect(200);
    assert_eq!(detail["amount_paid"], "0.00");
    assert_eq!(detail["balance"], "1150.00");
    assert_eq!(detail["payment_status"], "unpaid");

    let after = account_balances(&owner).await;
    let delta = |code: &str| dec(&after[code]) - dec(&before[code]);
    assert_eq!(delta("1100"), Decimal::ZERO);
    assert_eq!(delta("1200"), dec("1150"));

    let entries = app.rows(
        "SELECT id, status, voided_by_id, source FROM journal_entries
         WHERE document_type = 'payment' AND document_id = $1::uuid",
        &[id_of(&payment)],
    );
    assert_eq!(entries.len(), 2);
    let entries = Value::Array(entries);
    let original = row(&entries, "status", "voided");
    let reversal = row(&entries, "status", "posted");
    assert_eq!(original["voided_by_id"], reversal["id"]);
    assert_eq!(reversal["source"], "void");

    let events = owner
        .get(&format!(
            "/api/v1/books-events?document_type=payment&document_id={}",
            id_of(&payment)
        ))
        .await
        .expect(200);
    row(&events, "action", "voided");

    void(&owner, &payment, "EFT bounced").await.expect(400);

    let number = &invoice["invoice_number"];
    let active = workspace(&owner, json!({"q": number})).await;
    let archived = workspace(&owner, json!({"q": number, "lifecycle": "archived"})).await;
    assert_eq!(active, json!([]));
    let archived: Vec<&str> = list(&archived).iter().map(id_of).collect();
    assert_eq!(archived, [id_of(&payment)]);

    let summary_after = summary(&owner).await;
    let count = |summary: &Value| summary["received_this_month_count"].as_i64().unwrap();
    assert_eq!(count(&summary_after), count(&summary_before) - 1);
    assert_eq!(
        money(&summary_after["received_this_month_zar"]),
        money(&summary_before["received_this_month_zar"]) - dec("400")
    );

    // The balance is owing again, so the invoice can be paid afresh.
    owner
        .post(PAYMENTS, pay_in(&invoice, "1150.00", "eft"))
        .await
        .expect(201);
}

#[actix_web::test]
async fn test_void_bill_payment_restores_foreign_and_zar_balance() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let before = account_balances(&owner).await;
    let bill = usd_bill(&owner, "Void FX Supplier").await;
    let mut payment = pay_out(&bill, "40.00", "19.00");
    payment["reference"] = json!("SWIFT-1");
    let paid = owner.post(PAYMENTS, payment).await.expect(201);
    assert_ne!(paid["fx_gain_loss_zar"], "0.00");

    void(&owner, &paid, "EFT bounced").await.expect(200);

    let detail = owner
        .get(&format!("/api/v1/bills/{}", id_of(&bill)))
        .await
        .expect(200);
    assert_eq!(detail["amount_paid_foreign"], "0.00");
    assert_eq!(detail["amount_paid_zar"], "0.00");
    assert_eq!(detail["balance_foreign"], "100.00");
    assert_eq!(detail["payment_status"], "unpaid");

    let after = account_balances(&owner).await;
    for code in ["1100", "6100"] {
        assert_eq!(dec(&after[code]), dec(&before[code]), "{code}");
    }
}

#[actix_web::test]
async fn test_reconciled_payment_cannot_be_voided() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let invoice = invoice(&owner, "Reconciled Customer").await;
    let payment = owner
        .post(PAYMENTS, pay_in(&invoice, "100.00", "eft"))
        .await
        .expect(201);
    let reconciled = app.sql(
        "UPDATE payments SET is_reconciled = true WHERE id = $1::uuid",
        &[id_of(&payment)],
    );
    assert_eq!(reconciled, 1);

    let refused = void(&owner, &payment, "EFT bounced").await;
    assert_eq!(refused.status(), 400);
    assert!(
        refused.detail().contains("reconciled"),
        "{}",
        refused.detail()
    );
    let detail = owner
        .get(&format!("/api/v1/invoices/{}", id_of(&invoice)))
        .await
        .expect(200);
    assert_eq!(detail["amount_paid"], "100.00");
}

#[actix_web::test]
async fn test_void_and_open_documents_need_books_permission_and_a_reason() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let invoice = invoice(&owner, "Permission Customer").await;
    let payment = owner
        .post(PAYMENTS, pay_in(&invoice, "100.00", "cash"))
        .await
        .expect(201);
    void(&owner, &payment, "   ").await.expect(422);

    let till = app.staff("till-void@example.com", "till").await;
    void(&till, &payment, "EFT bounced").await.expect(403);
    till.get(&format!("{PAYMENTS}/open-documents?direction=in"))
        .await
        .expect(403);
    // Reading payments stays open to staff, as before.
    summary(&till).await;
}

#[actix_web::test]
async fn test_open_documents_list_only_balances_owing() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let partly = invoice(&owner, "Open Partly").await;
    let settled = invoice(&owner, "Open Settled").await;
    for (invoice, amount) in [(&partly, "150.00"), (&settled, "1150.00")] {
        let mut payment = pay_in(invoice, amount, "");
        payment.as_object_mut().unwrap().remove("tender");
        owner.post(PAYMENTS, payment).await.expect(201);
    }
    let bill = usd_bill(&owner, "Open Supplier").await;

    let open = async |direction: &str| {
        let path = format!("{PAYMENTS}/open-documents?direction={direction}");
        owner.get(&path).await.expect(200)
    };
    let invoices = open("in").await;
    let owing = row(&invoices, "document_id", id_of(&partly));
    assert_eq!(owing["outstanding_foreign"], "1000.00");
    assert_eq!(owing["contact_name"], "Open Partly");
    for item in list(&invoices) {
        assert_ne!(item["document_id"], settled["id"]);
        assert_eq!(item["kind"], "invoice");
    }

    let bills = open("out").await;
    let owing = row(&bills, "document_id", id_of(&bill));
    assert_eq!(owing["currency"], "USD");
    assert_eq!(owing["outstanding_foreign"], "100.00");
}

/// Python looks for `FOR UPDATE` on the document in the statements. `hold_key` shows the
/// lock itself: only a request that takes it has to wait.
#[actix_web::test]
async fn test_payment_create_and_void_lock_the_document_row() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let invoice = invoice(&owner, "Lock Customer").await;
    let bill = usd_bill(&owner, "Lock Supplier").await;
    for (document, payment) in [
        ("tax_invoices", pay_in(&invoice, "100.00", "eft")),
        ("bills", pay_out(&bill, "10.00", "18.00")),
    ] {
        let document_id = if document == "bills" { &bill } else { &invoice };
        let held = format!("SELECT id FROM {document} WHERE id = $1::uuid");

        let mut lock = RowLock::hold_key(&app, &held, id_of(document_id));
        let client = owner.clone();
        let request = spawn(async move { client.post(PAYMENTS, payment).await });
        lock.wait_for_waiting(1).await;
        lock.release();
        let paid = request.await.unwrap().expect(201);

        let mut lock = RowLock::hold_key(&app, &held, id_of(document_id));
        let client = owner.clone();
        let request = spawn(async move { void(&client, &paid, "EFT bounced").await });
        lock.wait_for_waiting(1).await;
        lock.release();
        request.await.unwrap().expect(200);
    }
}
