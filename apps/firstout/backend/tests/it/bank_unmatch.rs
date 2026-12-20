//! BR2: unmatch a bank line and put the books back to where they were before the match.

use serde_json::{Value, json};

use super::bank_rules::{TELEPHONE_CSV, create_telephone_rule};
use crate::support::{
    Client, TestApp,
    factories::{
        bank::{BANK_IMPORTS, customer_invoice, import_path, line_path, receipt, upload},
        ledger::{account_balances, account_ids, create_books_period, id_of, list, post_empty},
    },
};

const PAYMENTS: &str = "/api/v1/payments";

#[track_caller]
fn assert_one_of(value: &str, wanted: [&str; 2]) {
    assert!(wanted.contains(&value), "{value} is not {wanted:?}");
}

const ZERO: [&str; 2] = ["0", "0.00"];
const INVOICED: [&str; 2] = ["1150.00", "1150"];

async fn first_payment(owner: &Client) -> Value {
    owner.get(PAYMENTS).await.expect(200)["items"][0].clone()
}

#[actix_web::test]
async fn test_unmatch_voids_the_payment_the_match_recorded() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let invoice = customer_invoice(&owner, "Bank Customer", "1000.00").await;
    let number = invoice["invoice_number"].as_str().unwrap();
    let csv =
        format!("Date,Description,Reference,Amount\n2026-09-02,Receipt {number},R1,1150.00\n");
    let statement = upload(&owner, &csv).await;
    let url = line_path(&statement, 0);
    let match_invoice = async || {
        let body = json!({"invoice_id": invoice["id"]});
        owner
            .post(&format!("{url}/match-document"), body)
            .await
            .expect(200)
    };
    let matched = match_invoice().await;
    assert_eq!(matched["match_created"], true);

    let line = post_empty(&owner, &format!("{url}/unmatch"))
        .await
        .expect(200);
    assert_eq!(line["matched_payment_id"], Value::Null);
    assert_eq!(line["allocations"], json!([]));
    let queue = owner
        .get(&format!("{BANK_IMPORTS}/unmatched-lines"))
        .await
        .expect(200);
    assert!(
        list(&queue)
            .iter()
            .any(|waiting| waiting["id"] == line["id"])
    );

    let payment = first_payment(&owner).await;
    assert_eq!(payment["id"], matched["matched_payment_id"]);
    assert_eq!(payment["is_voided"], true);
    assert_eq!(payment["is_reconciled"], false);
    let reopened = owner
        .get(&format!("/api/v1/invoices/{}", id_of(&invoice)))
        .await
        .expect(200);
    assert_one_of(reopened["balance"].as_str().unwrap(), INVOICED);
    let balances = account_balances(&owner).await;
    assert_one_of(&balances["1100"], ZERO);
    assert_one_of(&balances["1200"], INVOICED);

    let events = owner
        .get(&format!(
            "/api/v1/books-events?document_type=bank_import&document_id={}",
            id_of(&statement)
        ))
        .await
        .expect(200);
    let payment_number = payment["payment_number"].as_str().unwrap();
    assert_eq!(
        list(&events).last().unwrap()["note"],
        format!("Bank line unmatched: Receipt {number}; voided {payment_number}.")
    );
    // The line can be matched again.
    match_invoice().await;
}

#[actix_web::test]
async fn test_unmatch_keeps_a_payment_that_existed_before() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let invoice = customer_invoice(&owner, "Bank Customer", "1000.00").await;
    let payment = receipt(&invoice, "1150.00", "2026-09-02");
    let payment = owner.post(PAYMENTS, payment).await.expect(201);
    let csv = "Date,Description,Amount\n2026-09-02,Deposit,1150.00\n";
    let url = line_path(&upload(&owner, csv).await, 0);
    let matched = owner
        .post(
            &format!("{url}/match"),
            json!({"payment_id": payment["id"]}),
        )
        .await
        .expect(200);
    assert_eq!(matched["match_created"], false);

    post_empty(&owner, &format!("{url}/unmatch"))
        .await
        .expect(200);
    let kept = first_payment(&owner).await;
    assert_eq!(kept["is_voided"], false);
    assert_eq!(kept["is_reconciled"], false);
    assert_one_of(&account_balances(&owner).await["1100"], INVOICED);
    // Now it can be voided by hand.
    owner
        .post(
            &format!("{PAYMENTS}/{}/void", id_of(&payment)),
            json!({"reason": "wrong customer"}),
        )
        .await
        .expect(200);
}

#[actix_web::test]
async fn test_unmatch_voids_a_rule_journal_and_refuses_a_locked_period() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let accounts = account_ids(&owner).await;
    let rule = create_telephone_rule(&owner, &accounts).await;
    let statement = upload(&owner, TELEPHONE_CSV).await;
    let url = line_path(&statement, 0);
    let applied = owner
        .post(&format!("{url}/apply-rule"), json!({"rule_id": rule["id"]}))
        .await
        .expect(200);
    let journal_id = applied["matched_journal_id"].as_str().unwrap();

    let period = create_books_period(&owner, "2026-09-01", "2026-09-30").await;
    let period_url = format!("/api/v1/books-periods/{}", id_of(&period));
    post_empty(&owner, &format!("{period_url}/lock"))
        .await
        .expect(200);
    let unmatch = format!("{url}/unmatch");
    let refused = post_empty(&owner, &unmatch).await;
    assert_eq!(refused.status(), 409);
    let detail = refused.detail();
    assert!(detail.to_lowercase().contains("locked"), "{detail}");
    let still = owner.get(&import_path(&statement)).await.expect(200);
    assert_eq!(still["lines"][0]["matched_journal_id"], journal_id);
    let reopened = owner
        .post(
            &format!("{period_url}/reopen"),
            json!({"reason": "Test reopen"}),
        )
        .await
        .expect(200);
    assert_eq!(reopened["status"], "open");

    let undone = post_empty(&owner, &unmatch).await.expect(200);
    assert_eq!(undone["matched_journal_id"], Value::Null);
    let journal = owner
        .get(&format!("/api/v1/journals/{journal_id}"))
        .await
        .expect(200);
    assert_eq!(journal["status"], "voided");
    let balances = account_balances(&owner).await;
    assert_one_of(&balances["1100"], ZERO);
    assert_one_of(&balances["5000"], ZERO);
    post_empty(&owner, &unmatch).await.expect(400);
}
