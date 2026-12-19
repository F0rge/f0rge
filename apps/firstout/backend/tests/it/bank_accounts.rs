//! B2 bank accounts as CSV recon targets (#563).

use serde_json::{Value, json};

use crate::support::{
    TestApp,
    factories::{
        bank::{BANK_IMPORTS, customer_invoice, line_path, post_statement, receipt, upload_to},
        ledger::{account_ids, id_of, list},
    },
    row,
};

const SAMPLE_CSV: &str = "Date,Description,Reference,Amount
2026-09-02,Customer payment INV-0001,REF001,1150.00
2026-09-03,Supplier payment BILL-0001,REF002,-1800.00
2026-09-04,Unmatched deposit,REF003,500.00
";

const CC_CSV: &str = "Date,Description,Reference,Amount
2026-09-05,Card purchase,CC001,-250.00
";

#[actix_web::test]
async fn test_bank_accounts_seeded_is_bank() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let accounts = owner.get("/api/v1/accounts").await.expect(200);
    let account = |code: &str| row(&accounts, "code", code);
    for code in ["1100", "1110", "1120", "1130", "1140"] {
        assert_eq!(account(code)["is_bank"], true, "{code}");
    }
    assert_eq!(account("1100")["name"], "Bank");
    assert_eq!(account("1110")["name"], "Credit card");
}

#[actix_web::test]
async fn test_upload_to_credit_card_unmatched_is_account_scoped() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let accounts = account_ids(&owner).await;
    let body = upload_to(&owner, &accounts["1110"], CC_CSV).await;
    assert_eq!(body["account_code"], "1110");
    assert_eq!(body["account_name"], "Credit card");
    assert_eq!(list(&body["lines"]).len(), 1);

    let unmatched = async |code: &str| {
        let account = &accounts[code];
        let path = format!("{BANK_IMPORTS}/unmatched-lines?account_id={account}");
        owner.get(&path).await.expect(200)
    };
    let cc_lines = unmatched("1110").await;
    assert_eq!(list(&cc_lines).len(), 1);
    assert_eq!(cc_lines[0]["id"], body["lines"][0]["id"]);
    assert_eq!(unmatched("1100").await, json!([]));
}

#[actix_web::test]
async fn test_two_accounts_each_have_an_import() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let accounts = account_ids(&owner).await;
    let bank = post_statement(&owner, "bank.csv", &[], SAMPLE_CSV)
        .await
        .expect(201);
    assert_eq!(bank["account_code"], "1100");
    let card = upload_to(&owner, &accounts["1110"], CC_CSV).await;
    assert_eq!(card["account_code"], "1110");

    let listed = owner.get(BANK_IMPORTS).await.expect(200);
    row(&listed, "account_code", "1100");
    row(&listed, "account_code", "1110");
}

#[actix_web::test]
async fn test_payment_match_still_works_on_default_bank() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let invoice = customer_invoice(&owner, "Bank Recon", "1000.00").await;
    let payment = receipt(&invoice, "1150.00", "2026-09-02");
    let payment = owner.post("/api/v1/payments", payment).await.expect(201);

    let statement = post_statement(&owner, "bank.csv", &[], SAMPLE_CSV)
        .await
        .expect(201);
    assert_eq!(statement["account_code"], "1100");
    let matched = owner
        .post(
            &format!("{}/match", line_path(&statement, 0)),
            json!({"payment_id": payment["id"]}),
        )
        .await
        .expect(200);
    assert_eq!(matched["matched_payment_id"], payment["id"]);
}

#[actix_web::test]
async fn test_manual_match_consumes_only_the_eligible_transfer_side() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let accounts = account_ids(&owner).await;
    let transfer = json!({
        "entry_date": "2026-09-05",
        "memo": "Transfer between bank accounts",
        "status": "posted",
        "lines": [
            {"account_id": accounts["1100"], "credit_zar": "250.00"},
            {"account_id": accounts["1110"], "debit_zar": "180.00"},
            {"account_id": accounts["1110"], "debit_zar": "70.00"},
        ],
    });
    let journal = owner.post("/api/v1/journals", transfer).await.expect(201);
    let journal_id = id_of(&journal);

    let upload = async |code: &str, amount: &str, description: &str| {
        let csv = format!("Date,Description,Amount\n2026-09-05,{description},{amount}");
        line_path(&upload_to(&owner, &accounts[code], &csv).await, 0)
    };
    let candidates = async |path: &str| -> Value {
        let path = format!("{path}/match-candidates");
        owner.get(&path).await.expect(200)["journals"].clone()
    };
    let match_journal = async |path: &str| {
        let body = json!({"journal_id": journal_id});
        owner.post(&format!("{path}/match"), body).await
    };

    let wrong_sign = upload("1100", "250.00", "Transfer").await;
    let wrong_amount = upload("1110", "180.00", "Transfer").await;
    for path in [&wrong_sign, &wrong_amount] {
        assert_eq!(candidates(path).await, json!([]));
        match_journal(path).await.expect(400);
    }

    let debit_side = upload("1100", "-250.00", "Transfer").await;
    let other_side = upload("1110", "250.00", "Transfer").await;
    let duplicate = upload("1100", "-250.00", "Another transfer").await;
    match_journal(&debit_side).await.expect(200);
    assert_eq!(candidates(&duplicate).await, json!([]));
    match_journal(&duplicate).await.expect(400);
    assert_eq!(candidates(&other_side).await[0]["id"], journal_id);
    match_journal(&other_side).await.expect(200);
}
