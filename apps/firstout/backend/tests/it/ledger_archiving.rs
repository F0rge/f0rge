//! Archive guards and historical reporting for the chart of accounts.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::support::{
    Client, Response, TestApp,
    factories::{
        customers::create_customer,
        invoices::invoice_body,
        ledger::{id_of, list, post_empty},
        values::{dec, decimal},
    },
    row,
};

const JOURNALS: &str = "/api/v1/journals";
const NOT_CLEAR: &str = "Clear the account balance before archiving it";

async fn account(client: &Client, code: &str, kind: &str) -> Value {
    let body = json!({"code": code, "name": format!("B4 {kind}"), "type": kind});
    client.post("/api/v1/accounts", body).await.expect(201)
}

async fn account_by_code(client: &Client, code: &str) -> Value {
    let accounts = client.get("/api/v1/accounts").await.expect(200);
    row(&accounts, "code", code).clone()
}

fn journal(debit: &Value, credit: &Value, date: &str, status: &str) -> Value {
    json!({
        "entry_date": date,
        "status": status,
        "lines": [
            {"account_id": debit["id"], "debit_zar": "75.00", "credit_zar": "0.00"},
            {"account_id": credit["id"], "debit_zar": "0.00", "credit_zar": "75.00"},
        ],
    })
}

async fn post(client: &Client, debit: &Value, credit: &Value, date: &str) {
    client
        .post(JOURNALS, journal(debit, credit, date, "posted"))
        .await
        .expect(201);
}

async fn set_archived(client: &Client, account: &Value, archived: bool) -> Response {
    client
        .patch(
            &format!("/api/v1/accounts/{}", id_of(account)),
            json!({"is_archived": archived}),
        )
        .await
}

#[actix_web::test]
async fn test_system_account_cannot_be_archived_even_at_zero() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sales = account_by_code(&owner, "4000").await;
    assert_eq!(sales["is_system"], json!(true));
    assert_eq!(decimal(&sales["balance_zar"]), dec("0"));
    let refused = set_archived(&owner, &sales, true).await;
    assert_eq!(refused.status(), 409);
    assert_eq!(refused.detail(), "System posting accounts are protected");
    let sales = account_by_code(&owner, "4000").await;
    assert_eq!(sales["is_archived"], json!(false));
}

#[actix_web::test]
async fn test_nonzero_debit_and_credit_block_archive() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let asset = account(&owner, "9901", "asset").await;
    let income = account(&owner, "9902", "income").await;
    post(&owner, &asset, &income, "2026-09-10").await;

    for account in [&asset, &income] {
        let refused = set_archived(&owner, account, true).await;
        assert_eq!(refused.status(), 409);
        assert_eq!(refused.detail(), NOT_CLEAR);
    }

    for (code, balance) in [("9901", "75.00"), ("9902", "-75.00")] {
        let account = account_by_code(&owner, code).await;
        assert_eq!(decimal(&account["balance_zar"]), dec(balance));
        assert_eq!(account["is_archived"], json!(false));
    }
}

#[actix_web::test]
async fn test_ledger_workspace_explains_blocked_archive() {
    // Bulk actions need a signing key. Python's tests/conftest.py sets JWT_SECRET for every test.
    let app = TestApp::with_config(|config| {
        config.jwt_secret = "test-jwt-secret-for-tests-only-32b".into();
    })
    .await;
    let owner = app.owner().await;
    let asset = account(&owner, "9901", "asset").await;
    let bank = account_by_code(&owner, "1100").await;
    post(&owner, &asset, &bank, "2026-09-10").await;
    let workspace = "/api/v1/record-workspaces/accounts";
    let prepared = owner
        .post(
            &format!("{workspace}/preflight"),
            json!({"ids": [asset["id"]], "action": "archive"}),
        )
        .await
        .expect(200);
    let found = owner
        .post(
            &format!("{workspace}/query"),
            json!({"lifecycle": "active", "q": "9901"}),
        )
        .await
        .expect(200);
    let ids: Vec<&Value> = list(&found["items"]).iter().map(|row| &row["id"]).collect();
    assert_eq!(ids, [&asset["id"]]);
    assert_eq!(prepared["eligible_count"], 0);
    assert_eq!(prepared["blocked"][0]["reason"], NOT_CLEAR);
}

#[actix_web::test]
async fn test_historical_reports_include_accounts_archived_after_they_net_to_zero() {
    for (report, period, section, code, amount_key) in [
        (
            "trial-balance",
            "as_of=2026-09-30",
            "lines",
            "9901",
            "debit_zar",
        ),
        (
            "balance-sheet",
            "as_of=2026-09-30",
            "assets",
            "9901",
            "balance_zar",
        ),
        (
            "profit-loss",
            "from=2026-09-01&to=2026-09-30",
            "income",
            "9902",
            "amount_zar",
        ),
    ] {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let asset = account(&owner, "9901", "asset").await;
        let income = account(&owner, "9902", "income").await;
        post(&owner, &asset, &income, "2026-09-10").await;
        post(&owner, &income, &asset, "2026-10-10").await;
        for account in [&asset, &income] {
            let archived = set_archived(&owner, account, true).await.expect(200);
            assert_eq!(archived["is_archived"], json!(true));
        }

        let body = owner
            .get(&format!("/api/v1/reports/{report}?{period}"))
            .await
            .expect(200);
        let seventy_five = dec("75.00");
        let line = row(&body[section], "code", code);
        assert_eq!(decimal(&line[amount_key]), seventy_five, "{report}");
        if report == "trial-balance" {
            let income = row(&body["lines"], "code", "9902");
            assert_eq!(decimal(&income["credit_zar"]), seventy_five);
            assert_eq!(decimal(&body["total_debit_zar"]), seventy_five);
            assert_eq!(decimal(&body["total_credit_zar"]), seventy_five);
            let current = owner
                .get("/api/v1/reports/trial-balance?as_of=2026-10-31")
                .await
                .expect(200);
            let codes: BTreeSet<&str> = list(&current["lines"])
                .iter()
                .map(|line| line["code"].as_str().unwrap())
                .collect();
            assert_eq!(codes, BTreeSet::from(["9901", "9902"]));
            assert_eq!(decimal(&current["total_debit_zar"]), dec("0"));
            assert_eq!(decimal(&current["total_credit_zar"]), dec("0"));
        }
        if report == "balance-sheet" {
            assert_eq!(decimal(&body["total_assets_zar"]), seventy_five);
            assert_eq!(decimal(&body["equity_zar"]), seventy_five);
            assert_eq!(decimal(&body["total_liabilities_zar"]), dec("0"));
        }
    }
}

#[actix_web::test]
async fn test_archived_account_cannot_receive_new_postings() {
    for existing_draft in [false, true] {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let asset = account(&owner, "9901", "asset").await;
        let bank = account_by_code(&owner, "1100").await;
        let draft_path = if existing_draft {
            let body = journal(&asset, &bank, "2026-09-10", "draft");
            let draft = owner.post(JOURNALS, body).await.expect(201);
            Some(format!("{JOURNALS}/{}", id_of(&draft)))
        } else {
            None
        };

        set_archived(&owner, &asset, true).await.expect(200);
        let denied = match &draft_path {
            Some(draft) => post_empty(&owner, &format!("{draft}/post")).await,
            None => {
                let body = journal(&asset, &bank, "2026-09-10", "posted");
                owner.post(JOURNALS, body).await
            }
        };
        assert_eq!(denied.status(), 409, "{}", denied.text());
        assert_eq!(denied.detail(), "Account 9901 is archived");
        let trial = owner
            .get("/api/v1/reports/trial-balance?as_of=2026-09-30")
            .await
            .expect(200);
        assert_eq!(trial["lines"], json!([]));
        if let Some(draft) = &draft_path {
            let current = owner.get(draft).await.expect(200);
            assert_eq!(current["status"], "draft");
            set_archived(&owner, &asset, false).await.expect(200);
            post_empty(&owner, &format!("{draft}/post"))
                .await
                .expect(200);
        }
    }
}

#[actix_web::test]
async fn test_cash_summary_retains_activity_on_archived_bank_account() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let asset = account(&owner, "9901", "asset").await;
    let bank = account_by_code(&owner, "1100").await;
    owner
        .patch(
            &format!("/api/v1/accounts/{}", id_of(&asset)),
            json!({"is_bank": true}),
        )
        .await
        .expect(200);
    for (debit, credit) in [(&asset, &bank), (&bank, &asset)] {
        post(&owner, debit, credit, "2026-09-10").await;
    }
    set_archived(&owner, &asset, true).await.expect(200);

    let path = "/api/v1/reports/cash-summary?from=2026-09-01&to=2026-09-30";
    for path in [
        path.to_owned(),
        format!("{path}&account_id={}", id_of(&asset)),
    ] {
        let cash = owner.get(&path).await.expect(200);
        let archived = row(&cash["accounts"], "code", "9901");
        assert_eq!(decimal(&archived["cash_in_zar"]), dec("75.00"), "{path}");
        assert_eq!(decimal(&archived["cash_out_zar"]), dec("75.00"), "{path}");
    }
}

#[actix_web::test]
async fn test_invoice_posts_only_after_legacy_archived_sales_is_restored() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sales = account_by_code(&owner, "4000").await;
    let changed = app.sql(
        "UPDATE accounts SET is_archived = true, updated_at = now() WHERE id = $1::uuid",
        &[id_of(&sales)],
    );
    assert_eq!(changed, 1);

    let customer = create_customer(&owner, "B4 Customer").await;
    let body = invoice_body(&customer, "2026-09-10", "100.00", "Desk");
    let denied = owner.post("/api/v1/invoices", body.clone()).await;
    assert_eq!(denied.status(), 409);
    assert_eq!(denied.detail(), "Account 4000 is archived");
    let invoices = owner.get("/api/v1/invoices").await.expect(200);
    assert_eq!(invoices["items"], json!([]));
    set_archived(&owner, &sales, false).await.expect(200);
    owner.post("/api/v1/invoices", body).await.expect(201);
}
