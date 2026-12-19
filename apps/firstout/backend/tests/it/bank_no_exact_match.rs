//! BR6: a bank line with no exact-amount match still has a way to be reconciled.

use std::collections::{BTreeMap, BTreeSet};

use rust_decimal::Decimal;
use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{
        bank::{BANK_IMPORTS, customer_invoice, line_path, payment_lines, supplier_bill, upload},
        ledger::{account_balances, account_ids, id_of, list, post_empty},
        values::{dec, decimal},
    },
    row,
};

async fn fee_account(owner: &Client) -> Value {
    let body = json!({"code": "6201", "name": "Bank fees", "type": "expense"});
    owner.post("/api/v1/accounts", body).await.expect(201)
}

async fn invoice_balance(owner: &Client, invoice: &Value) -> Decimal {
    let path = format!("/api/v1/invoices/{}", id_of(invoice));
    decimal(&owner.get(&path).await.expect(200)["balance"])
}

fn document_numbers(documents: &[Value]) -> BTreeSet<&str> {
    documents
        .iter()
        .map(|item| item["document_number"].as_str().unwrap())
        .collect()
}

fn number_of(invoice: &Value) -> &str {
    invoice["invoice_number"].as_str().unwrap()
}

#[actix_web::test]
async fn test_create_journal_codes_a_line_with_no_document() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let fees = fee_account(&owner).await;
    let accounts = account_ids(&owner).await;
    let csv = "Date,Description,Reference,Amount\n2026-09-30,MONTHLY FEE,F1,-85.00\n";
    let url = line_path(&upload(&owner, csv).await, 0);

    let payable = json!({"account_id": accounts["2100"], "memo": "Fee"});
    let refused = owner.post(&format!("{url}/journal"), payable).await;
    assert_eq!(refused.status(), 400);
    let detail = refused.detail();
    assert!(
        detail.ends_with("Use Match to settle an invoice or bill."),
        "{detail}"
    );

    let fee = json!({"account_id": fees["id"], "memo": "September bank fee"});
    let line = owner.post(&format!("{url}/journal"), fee).await.expect(200);
    assert_ne!(line["matched_journal_id"], Value::Null);
    assert_eq!(line["match_created"], true);
    let journal_id = line["matched_journal_id"].as_str().unwrap();
    let journal = owner
        .get(&format!("/api/v1/journals/{journal_id}"))
        .await
        .expect(200);
    assert_eq!(journal["memo"], "September bank fee");
    assert_eq!(journal["source"], "bank-line");
    let lines: BTreeMap<&str, [&str; 2]> = list(&journal["lines"])
        .iter()
        .map(|line| {
            let text = |field: &str| line[field].as_str().unwrap();
            (
                text("account_code"),
                [text("debit_zar"), text("credit_zar")],
            )
        })
        .collect();
    assert_eq!(
        lines,
        BTreeMap::from([("6201", ["85.00", "0.00"]), ("1100", ["0.00", "85.00"])])
    );
    let queue = owner.get(&format!("{BANK_IMPORTS}/unmatched-lines")).await;
    assert_eq!(queue.expect(200), json!([]));

    // Unmatch voids it again, as for a bank rule.
    post_empty(&owner, &format!("{url}/unmatch"))
        .await
        .expect(200);
    let balances = account_balances(&owner).await;
    assert_eq!(dec(&balances["6201"]), Decimal::ZERO);
    assert_eq!(dec(&balances["1100"]), Decimal::ZERO);
}

#[actix_web::test]
async fn test_any_open_document_is_offered_and_split_covers_a_larger_line() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let first = customer_invoice(&owner, "Larger Line Customer", "1000.00").await; // 1150.00
    let second = customer_invoice(&owner, "Larger Line Customer Two", "500.00").await; // 575.00
    let csv = "Date,Description,Reference,Amount\n2026-09-05,EFT two invoices,R,1725.00\n";
    let statement = upload(&owner, csv).await;
    let wanted = BTreeSet::from([number_of(&first), number_of(&second)]);
    // Both documents are smaller than the line; before, neither was suggested.
    let suggestions = &statement["lines"][0]["document_suggestions"];
    assert!(document_numbers(list(suggestions)).is_superset(&wanted));
    let reason = row(suggestions, "document_number", number_of(&first))["reason"].clone();
    let reason = reason.as_str().unwrap();
    assert!(reason.starts_with("less than the bank line"), "{reason}");
    assert!(
        list(suggestions)
            .iter()
            .all(|item| item["auto_match"] == false)
    );

    let url = line_path(&statement, 0);
    let candidates = owner
        .get(&format!("{url}/match-candidates"))
        .await
        .expect(200);
    assert!(document_numbers(list(&candidates["documents"])).is_superset(&wanted));

    let split = json!({"allocations": [
        {"invoice_id": first["id"], "amount": "1150.00"},
        {"invoice_id": second["id"], "amount": "575.00"},
    ]});
    owner.post(&format!("{url}/split"), split).await.expect(200);
    for invoice in [&first, &second] {
        assert_eq!(invoice_balance(&owner, invoice).await, Decimal::ZERO);
    }
}

#[actix_web::test]
async fn test_exact_match_still_ranks_first() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let larger = customer_invoice(&owner, "Ranking Larger", "2000.00").await;
    let exact = customer_invoice(&owner, "Ranking Exact", "1000.00").await;
    let smaller = customer_invoice(&owner, "Ranking Smaller", "100.00").await;
    let csv = format!(
        "Date,Description,Reference,Amount\n2026-09-02,Receipt {},R,1150.00\n",
        number_of(&exact)
    );
    let statement = upload(&owner, &csv).await;
    let suggestions = list(&statement["lines"][0]["document_suggestions"]);
    assert_eq!(suggestions[0]["document_number"], exact["invoice_number"]);
    assert_eq!(suggestions[0]["auto_match"], true);
    let wanted = BTreeSet::from([number_of(&larger), number_of(&smaller)]);
    assert!(document_numbers(&suggestions[1..]).is_superset(&wanted));
}

#[actix_web::test]
async fn test_settle_an_invoice_and_send_a_kept_fee_to_an_account() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let fees = fee_account(&owner).await;
    let invoice = customer_invoice(&owner, "Fee Kept Customer", "1000.00").await; // 1150.00
    let csv = "Date,Description,Reference,Amount\n2026-09-02,EFT less fee,R,1145.00\n";
    let url = line_path(&upload(&owner, csv).await, 0);
    let matched = owner
        .post(
            &format!("{url}/match-document"),
            json!({"invoice_id": invoice["id"], "difference_account_id": fees["id"]}),
        )
        .await
        .expect(200);
    assert_eq!(
        payment_lines(&app, &matched["matched_payment_id"]),
        [
            ["1100", "1145.00", "0.00"],
            ["1200", "0.00", "1150.00"],
            ["6201", "5.00", "0.00"],
        ]
    );
    assert_eq!(invoice_balance(&owner, &invoice).await, Decimal::ZERO);
    let balances = account_balances(&owner).await;
    assert_eq!(balances["1100"], "1145.00");
    assert_eq!(dec(&balances["1200"]), Decimal::ZERO);

    // Unmatch reverses the whole entry, fee included.
    post_empty(&owner, &format!("{url}/unmatch"))
        .await
        .expect(200);
    let balances = account_balances(&owner).await;
    assert_eq!(dec(&balances["1100"]), Decimal::ZERO);
    assert_eq!(dec(&balances["6201"]), Decimal::ZERO);
    assert_eq!(balances["1200"], "1150.00");
}

#[actix_web::test]
async fn test_settle_a_bill_when_the_bank_charged_a_fee_on_top() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let fees = fee_account(&owner).await;
    let approved = json!({"approval_status": "approved"});
    let bill = supplier_bill(&owner, "Fee On Top Supplier", "ZAR", "1000.00", approved).await;
    let owing = decimal(&bill["amount_zar"]);
    let paid = format!("{:.2}", owing + dec("5"));
    let csv = format!("Date,Description,Reference,Amount\n2026-09-03,Supplier EFT,R,-{paid}\n");
    let url = format!(
        "{}/match-document",
        line_path(&upload(&owner, &csv).await, 0)
    );
    // Without a difference account the line is more than the bill owes.
    owner
        .post(&url, json!({"bill_id": bill["id"]}))
        .await
        .expect(400);
    let matched = owner
        .post(
            &url,
            json!({"bill_id": bill["id"], "difference_account_id": fees["id"]}),
        )
        .await
        .expect(200);
    assert_eq!(
        payment_lines(&app, &matched["matched_payment_id"]),
        [
            ["1100", "0.00", paid.as_str()],
            ["2100", &format!("{owing:.2}"), "0.00"],
            ["6201", "5.00", "0.00"],
        ]
    );
    let detail = owner
        .get(&format!("/api/v1/bills/{}", id_of(&bill)))
        .await
        .expect(200);
    assert_eq!(decimal(&detail["balance_zar"]), Decimal::ZERO);
}
