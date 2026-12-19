//! Competing bank document matches on separate PostgreSQL connections.

use actix_web::rt::spawn;
use serde_json::json;

use crate::support::{
    TestApp,
    factories::{
        bank::{customer_invoice, import_path, line_path, upload},
        concurrency::RowLock,
        ledger::{id_of, list},
    },
};

#[actix_web::test]
async fn test_concurrent_document_match_records_one_payment() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let invoice = customer_invoice(&owner, "Concurrent Match Fixture", "1000").await;
    let csv = "Date,Description,Amount\n2026-09-02,Partial payment,400.00\n";
    let statement = upload(&owner, csv).await;

    // The document can accept two partial payments. Hold it until both requests are waiting
    // inside PostgreSQL, then let them proceed.
    let document = "SELECT id FROM tax_invoices WHERE id = $1::uuid";
    let mut lock = RowLock::hold(&app, document, id_of(&invoice));
    let requests = [(); 2].map(|()| {
        let owner = owner.clone();
        let path = format!("{}/match-document", line_path(&statement, 0));
        let body = json!({"invoice_id": invoice["id"]});
        spawn(async move { owner.post(&path, body).await })
    });
    lock.wait_for_waiting(2).await;
    lock.release();
    let mut answers = Vec::new();
    for request in requests {
        answers.push(request.await.unwrap());
    }

    let payments = app.rows(
        "SELECT id, is_reconciled, amount_zar::text FROM payments WHERE invoice_id = $1::uuid",
        &[id_of(&invoice)],
    );
    assert_eq!(payments.len(), 1);
    assert_eq!(payments[0]["is_reconciled"], true);
    assert_eq!(payments[0]["amount_zar"], "400.00");
    let journals = app.rows(
        "SELECT id FROM journal_entries WHERE document_type = 'payment' AND document_id = $1::uuid",
        &[id_of(&payments[0])],
    );
    assert_eq!(journals.len(), 1);
    let persisted = app.rows(
        "SELECT amount_paid::text FROM tax_invoices WHERE id = $1::uuid",
        &[id_of(&invoice)],
    );
    assert_eq!(persisted, [json!({"amount_paid": "400.00"})]);
    let saved = owner.get(&import_path(&statement)).await.expect(200)["lines"][0].clone();
    assert_eq!(saved["matched_payment_id"], payments[0]["id"]);
    let allocations = list(&saved["allocations"]);
    assert_eq!(allocations.len(), 1);
    assert_eq!(allocations[0]["payment_id"], payments[0]["id"]);

    let refused: Vec<_> = answers
        .iter()
        .filter(|answer| answer.status() != 200)
        .collect();
    assert_eq!(refused.len(), 1);
    assert_eq!(refused[0].status(), 400);
    assert_eq!(refused[0].detail(), "Line is already matched");
}
