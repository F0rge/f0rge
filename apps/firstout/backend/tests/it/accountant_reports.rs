//! B3 accountant pack reports (#564): trial balance, journal report, cash summary.

use std::collections::HashSet;

use serde_json::{Value, json};

use crate::support::{
    Client, Response, TestApp,
    factories::{
        ledger::{account_ids, list, manual_body},
        values::{dec, decimal},
    },
    row,
};

const TRIAL: &str = "/api/v1/reports/trial-balance";
const SEPTEMBER: &str = "?from=2026-09-01&to=2026-09-30";

async fn post_manual(client: &Client, status: &str) -> Value {
    let accounts = account_ids(client).await;
    client
        .post("/api/v1/journals", manual_body(&accounts, status))
        .await
        .expect(201)
}

#[actix_web::test]
async fn test_trial_balance_equals_after_posted_manual() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    post_manual(&owner, "posted").await;
    let body = owner
        .get(&format!("{TRIAL}?as_of=2026-09-01"))
        .await
        .expect(200);
    assert_eq!(
        decimal(&body["total_debit_zar"]),
        decimal(&body["total_credit_zar"])
    );
    assert_eq!(row(&body["lines"], "code", "5000")["debit_zar"], "100.00");
    assert_eq!(row(&body["lines"], "code", "1100")["credit_zar"], "100.00");
}

#[actix_web::test]
async fn test_journal_report_lists_manual_and_filters_source() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let created = post_manual(&owner, "posted").await;
    let path = format!("/api/v1/reports/journals{SEPTEMBER}");
    let listed = owner.get(&path).await.expect(200);
    let manuals: Vec<&Value> = list(&listed["entries"])
        .iter()
        .filter(|row| row["journal_number"] == created["journal_number"])
        .collect();
    assert_eq!(manuals.len(), 1);
    assert_eq!(manuals[0]["source"], "manual");
    assert_eq!(manuals[0]["status"], "posted");
    assert_eq!(list(&manuals[0]["lines"]).len(), 2);

    let voided = owner.get(&format!("{path}&source=void")).await.expect(200);
    assert_eq!(voided["entries"], json!([]));
}

#[actix_web::test]
async fn test_cash_summary_credits_bank_as_out() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    post_manual(&owner, "posted").await;
    let body = owner
        .get(&format!("/api/v1/reports/cash-summary{SEPTEMBER}"))
        .await
        .expect(200);
    let bank = row(&body["accounts"], "code", "1100");
    assert!(bank["cash_in_zar"] == "0" || bank["cash_in_zar"] == "0.00");
    assert_eq!(bank["cash_out_zar"], "100.00");
}

#[actix_web::test]
async fn test_accountant_csv_endpoints() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let created = post_manual(&owner, "posted").await;
    let journal_number = created["journal_number"].as_str().unwrap();
    let csv = |resp: Response| {
        assert_eq!(resp.status(), 200, "{}", resp.text());
        assert!(resp.header("content-type").unwrap().contains("text/csv"));
        resp.text()
    };

    let trial = csv(owner.get(&format!("{TRIAL}/csv?as_of=2026-09-01")).await);
    assert!(trial.contains("5000") || trial.contains("1100"));
    let journals = csv(owner
        .get(&format!("/api/v1/reports/journals/csv{SEPTEMBER}"))
        .await);
    assert!(journals.contains(journal_number));
    let cash = csv(owner
        .get(&format!("/api/v1/reports/cash-summary/csv{SEPTEMBER}"))
        .await);
    assert!(cash.contains("1100"));
}

#[actix_web::test]
async fn test_draft_excluded_from_trial_balance_and_cash() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    post_manual(&owner, "draft").await;
    let trial = owner
        .get(&format!("{TRIAL}?as_of=2026-09-01"))
        .await
        .expect(200);
    let codes: HashSet<&str> = list(&trial["lines"])
        .iter()
        .map(|line| line["code"].as_str().unwrap())
        .collect();
    assert!(!codes.contains("5000"));
    assert!(!codes.contains("1100"));
    assert_eq!(
        decimal(&trial["total_debit_zar"]),
        decimal(&trial["total_credit_zar"])
    );

    let cash = owner
        .get(&format!("/api/v1/reports/cash-summary{SEPTEMBER}"))
        .await
        .expect(200);
    let bank = row(&cash["accounts"], "code", "1100");
    assert_eq!(decimal(&bank["cash_in_zar"]), dec("0"));
    assert_eq!(decimal(&bank["cash_out_zar"]), dec("0"));
}
