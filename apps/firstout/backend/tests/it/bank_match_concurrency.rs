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

#[actix_web::test]
async fn test_document_match_response_survives_concurrent_unmatch() {
    match_then_unmatch(false).await;
}

#[actix_web::test]
async fn test_split_response_survives_concurrent_unmatch() {
    match_then_unmatch(true).await;
}

async fn match_then_unmatch(split: bool) {
    use serde_json::Value;

    use crate::support::factories::{
        bank::upload_to,
        ledger::{account_balances, account_ids, post_empty},
        values::dec,
    };

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let first = customer_invoice(&owner, "First concurrent receipt", "100.00").await;
    let mut expected = vec![(first.clone(), "115.00")];
    let (action, amount, request) = if split {
        let second = customer_invoice(&owner, "Second concurrent receipt", "100.00").await;
        expected.push((second.clone(), "115.00"));
        (
            "split",
            "230.00",
            json!({"allocations": [
                {"invoice_id": first["id"], "amount": "115.00"},
                {"invoice_id": second["id"], "amount": "115.00"}
            ]}),
        )
    } else {
        (
            "match-document",
            "115.00",
            json!({"invoice_id": first["id"]}),
        )
    };
    let before = account_balances(&owner).await;
    let statement = upload_to(
        &owner,
        &account_ids(&owner).await["1120"],
        &format!("Date,Description,Amount\n2026-09-02,Racing receipt,{amount}\n"),
    )
    .await;

    // Pause a post-commit reload of the matched line until unmatch has finished.
    // The writer's FOR UPDATE and the unmatch response's unmatched row proceed normally.
    app.sql(
        "CREATE FUNCTION pause_matched_line_reload() RETURNS boolean LANGUAGE plpgsql AS $$
         BEGIN
             PERFORM pg_advisory_xact_lock(52);
             RETURN true;
         END $$",
        &[],
    );
    app.sql(
        "CREATE POLICY pause_matched_line_reload ON bank_import_lines AS RESTRICTIVE FOR SELECT
         USING (CASE WHEN matched_payment_id IS NOT NULL AND
                current_query() LIKE '% INNER JOIN \"bank_imports\" ON %'
                THEN pause_matched_line_reload() ELSE true END)",
        &[],
    );
    let response_gate =
        RowLock::hold_as_written(&app, "SELECT pg_advisory_xact_lock($1::bigint)", "52");
    let mut document = RowLock::hold(
        &app,
        "SELECT id FROM tax_invoices WHERE id = $1::uuid",
        id_of(&first),
    );
    let path = line_path(&statement, 0);
    let matcher = owner.clone();
    let match_path = format!("{path}/{action}");
    let matched = spawn(async move { matcher.post(&match_path, request).await });
    document.wait_for_waiting(1).await;

    let unmatcher = owner.clone();
    let unmatch_path = format!("{path}/unmatch");
    let unmatched = spawn(async move { post_empty(&unmatcher, &unmatch_path).await });
    document.wait_for_waiting(2).await;
    document.release();
    let unmatch_reply = unmatched.await.unwrap();
    response_gate.release();
    let match_reply = matched.await.unwrap();
    let unmatched = unmatch_reply.expect(200);
    let matched = match_reply.expect(200);
    assert_eq!(unmatched["matched_payment_id"], Value::Null);
    assert_eq!(unmatched["match_created"], false);
    assert_eq!(unmatched["allocations"], json!([]));
    let persisted = owner.get(&import_path(&statement)).await.expect(200);
    assert_eq!(persisted["lines"][0], unmatched);

    let payments = owner.get("/api/v1/payments").await.expect(200);
    let payments = list(&payments["items"]);
    assert_eq!(payments.len(), expected.len());
    let allocations = list(&matched["allocations"]);
    assert_eq!(allocations.len(), expected.len(), "match reply: {matched}");
    assert_eq!(matched["match_created"], true);
    assert_eq!(matched["matched_payment_id"], allocations[0]["payment_id"]);
    for (index, (invoice, amount)) in expected.iter().enumerate() {
        let detail = owner
            .get(&format!("/api/v1/invoices/{}", id_of(invoice)))
            .await
            .expect(200);
        assert_eq!(detail["amount_paid"], "0.00");
        assert_eq!(detail["balance"], *amount);
        let receipt = payments
            .iter()
            .find(|payment| payment["invoice_id"] == invoice["id"])
            .expect("one receipt for each matched document");
        assert_eq!(receipt["is_voided"], true);
        assert_eq!(receipt["is_reconciled"], false);
        assert_eq!(allocations[index]["payment_id"], receipt["id"]);
        assert_eq!(allocations[index]["amount_zar"], *amount);
        assert_eq!(
            allocations[index]["document_number"],
            invoice["invoice_number"]
        );
        if index == 0 {
            assert_eq!(matched["matched_payment_number"], receipt["payment_number"]);
        }
        let entries = app.rows(
            "SELECT status, source FROM journal_entries
             WHERE document_type = 'payment' AND document_id = $1::uuid ORDER BY status",
            &[id_of(receipt)],
        );
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0], json!({"status": "posted", "source": "void"}));
        assert_eq!(entries[1]["status"], "voided");
        let actions = app.rows(
            "SELECT action FROM books_events WHERE document_type = 'payment'
             AND document_id = $1::uuid ORDER BY action",
            &[id_of(receipt)],
        );
        assert_eq!(
            actions,
            [json!({"action": "created"}), json!({"action": "voided"})]
        );
    }
    let events = owner
        .get(&format!(
            "/api/v1/books-events?document_type=bank_import&document_id={}",
            id_of(&statement)
        ))
        .await
        .expect(200);
    let event = list(&events).last().unwrap();
    assert_eq!(event["action"], "updated");
    let note = event["note"].as_str().unwrap();
    assert!(note.starts_with("Bank line unmatched: Racing receipt; "));
    for receipt in payments {
        assert!(note.contains(receipt["payment_number"].as_str().unwrap()));
    }
    let after = account_balances(&owner).await;
    assert_eq!(after.len(), before.len());
    for (code, balance) in before {
        assert_eq!(dec(&after[&code]), dec(&balance), "account {code}");
    }
}
