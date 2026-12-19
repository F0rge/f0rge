//! BR8: a foreign bill paid at a different rate is matched from the bank, the rate
//! difference going to 6100 Foreign exchange the way a hand-recorded payment books it.

use rust_decimal::Decimal;
use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{
        bank::{line_path, payment_lines, supplier_bill, upload, usd_bill},
        ledger::{account_balances, id_of, post_empty},
        values::{dec, decimal},
    },
    row,
};

async fn bill_detail(owner: &Client, bill: &Value) -> Value {
    owner
        .get(&format!("/api/v1/bills/{}", id_of(bill)))
        .await
        .expect(200)
}

/// The newest payment of a bill.
async fn bill_payment(owner: &Client, bill: &Value) -> Value {
    let path = format!("/api/v1/payments?bill_id={}", id_of(bill));
    owner.get(&path).await.expect(200)["items"][0].clone()
}

/// A statement with one line that names the bill.
async fn swift(owner: &Client, bill: &Value, reference: &str, amount: &str) -> Value {
    let number = bill["bill_number"].as_str().unwrap();
    let csv = format!(
        "Date,Description,Reference,Amount\n2026-09-20,SWIFT {number},{reference},{amount}\n"
    );
    upload(owner, &csv).await
}

async fn settles_at_the_statement_rate(statement: &str, fx_line: [&str; 3], gain_loss: &str) {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let bill = usd_bill(&owner, "Factory USD").await;
    let uploaded = swift(&owner, &bill, "S1", &format!("-{statement}")).await;
    let suggestions = &uploaded["lines"][0]["document_suggestions"];
    let suggestion = row(suggestions, "document_id", id_of(&bill));
    assert_eq!(suggestion["currency"], "USD");
    assert_eq!(suggestion["outstanding_foreign"], "100.00");
    assert_eq!(decimal(&suggestion["fx_to_zar"]), dec("18"));

    let url = line_path(&uploaded, 0);
    let matched = owner
        .post(
            &format!("{url}/match-document"),
            json!({"bill_id": bill["id"]}),
        )
        .await
        .expect(200);
    let mut expected = [
        ["1100", "0.00", statement],
        ["2100", "1800.00", "0.00"],
        fx_line,
    ];
    expected.sort();
    assert_eq!(
        payment_lines(&app, &matched["matched_payment_id"]),
        expected
    );
    let payment = bill_payment(&owner, &bill).await;
    assert_eq!(payment["amount"], "100.00");
    assert_eq!(payment["amount_zar"], statement);
    assert_eq!(payment["fx_gain_loss_zar"], gain_loss);
    let detail = bill_detail(&owner, &bill).await;
    assert_eq!(detail["balance_foreign"], "0.00");
    assert_eq!(detail["balance_zar"], "0.00");
    let balances = account_balances(&owner).await;
    assert_eq!(balances["1100"], format!("-{statement}"));
    assert_eq!(dec(&balances["2100"]), Decimal::ZERO);

    // Unmatch voids the payment: the bill is owing again at its own rate.
    post_empty(&owner, &format!("{url}/unmatch"))
        .await
        .expect(200);
    let detail = bill_detail(&owner, &bill).await;
    assert_eq!(detail["balance_foreign"], "100.00");
    assert_eq!(detail["balance_zar"], "1800.00");
    let balances = account_balances(&owner).await;
    assert_eq!(dec(&balances["6100"]), Decimal::ZERO);
}

#[actix_web::test]
async fn test_foreign_bill_settles_at_the_statement_rate() {
    // Paid at 18.50: a loss.
    settles_at_the_statement_rate("1850.00", ["6100", "50.00", "0.00"], "-50.00").await;
    // Paid at 17.50: a gain.
    settles_at_the_statement_rate("1750.00", ["6100", "0.00", "50.00"], "50.00").await;
}

#[actix_web::test]
async fn test_part_payment_of_a_foreign_bill() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let bill = usd_bill(&owner, "Factory USD").await;
    let uploaded = swift(&owner, &bill, "S2", "-740.00").await;
    let url = format!("{}/match-document", line_path(&uploaded, 0));
    let part = |amount: &str| json!({"bill_id": bill["id"], "foreign_amount": amount});
    owner.post(&url, part("100.01")).await.expect(400);

    let matched = owner.post(&url, part("40.00")).await.expect(200);
    // USD 40 cleared R 720 of the bill at 18.00; R 740 left the bank (18.50).
    assert_eq!(
        payment_lines(&app, &matched["matched_payment_id"]),
        [
            ["1100", "0.00", "740.00"],
            ["2100", "720.00", "0.00"],
            ["6100", "20.00", "0.00"],
        ]
    );
    let detail = bill_detail(&owner, &bill).await;
    assert_eq!(detail["balance_foreign"], "60.00");
    assert_eq!(detail["balance_zar"], "1080.00");
}

#[actix_web::test]
async fn test_foreign_amount_is_only_for_foreign_bills() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let approved = json!({"approval_status": "approved"});
    let bill = supplier_bill(&owner, "Local Supplier FX", "ZAR", "100.00", approved).await;
    let csv = "Date,Description,Reference,Amount\n2026-09-20,EFT,S3,-50.00\n";
    let uploaded = upload(&owner, csv).await;
    owner
        .post(
            &format!("{}/match-document", line_path(&uploaded, 0)),
            json!({"bill_id": bill["id"], "foreign_amount": "50.00"}),
        )
        .await
        .expect(400);
}

/// USD 99 999.99 at the statement's R 1 234 567.89: a 6-place rate books R 1 234 567.88,
/// so the last cent also goes to 6100 and the bank agrees with the statement.
#[actix_web::test]
async fn test_the_rounding_cent_of_the_statement_rate_goes_to_fx() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let rate = json!({"fx_to_zar": "12.00"});
    let bill = supplier_bill(&owner, "Factory Big USD", "USD", "99999.99", rate).await;
    let uploaded = swift(&owner, &bill, "S4", "-1234567.89").await;
    let matched = owner
        .post(
            &format!("{}/match-document", line_path(&uploaded, 0)),
            json!({"bill_id": bill["id"]}),
        )
        .await
        .expect(200);
    let rows = payment_lines(&app, &matched["matched_payment_id"]);
    for wanted in [
        ["1100", "0.00", "1234567.89"],
        ["2100", "1199999.88", "0.00"],
    ] {
        assert!(
            rows.iter().any(|row| *row == wanted),
            "{wanted:?}: {rows:?}"
        );
    }
    let fx: Decimal = rows
        .iter()
        .filter(|[code, ..]| code == "6100")
        .map(|[_, debit, credit]| dec(debit) - dec(credit))
        .sum();
    assert_eq!(fx, dec("34568.01"));
    let payment = bill_payment(&owner, &bill).await;
    assert_eq!(payment["amount_zar"], "1234567.89");
    assert_eq!(payment["fx_gain_loss_zar"], "-34568.01");
    let detail = bill_detail(&owner, &bill).await;
    assert_eq!(detail["balance_foreign"], "0.00");
    assert_eq!(detail["balance_zar"], "0.00");
}
