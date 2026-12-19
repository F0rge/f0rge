//! B7 SimplePay journal CSV import (#568).

use actix_web::http::Method;
use serde_json::{Value, json};

use crate::support::{
    Client, Response, TestApp,
    factories::{
        ledger::{account_balances, create_books_period, id_of, list, post_empty},
        values::dec,
    },
    row,
};

const BALANCED: &str = "Date,Narration,Account,Debit,Credit\n\
    2026-09-01,SimplePay salaries,5000,100.00,\n\
    2026-09-01,SimplePay salaries,1100,,100.00\n";

const UNBALANCED: &str = "Date,Narration,Account,Debit,Credit\n\
    2026-09-01,SimplePay salaries,5000,100.00,\n\
    2026-09-01,SimplePay salaries,1100,,50.00\n";

const MULTI_DATE: &str = "Date,Narration,Account,Debit,Credit\n\
    2026-09-01,Sept salaries,5000,100.00,\n\
    2026-09-01,Sept salaries,1100,,100.00\n\
    2026-10-31,Oct salaries,5000,200.00,\n\
    2026-10-31,Oct salaries,1100,,200.00\n";

async fn upload(client: &Client, action: &str, csv: &str) -> Response {
    client
        .request(Method::POST, &format!("/api/v1/journal-imports/{action}"))
        .multipart(
            &[],
            &[("file", "simplepay.csv", "text/csv", csv.as_bytes())],
        )
        .send()
        .await
}

async fn expenses(client: &Client, from: &str, to: &str) -> Value {
    client
        .get(&format!("/api/v1/reports/profit-loss?from={from}&to={to}"))
        .await
        .expect(200)["expenses"]
        .take()
}

#[actix_web::test]
async fn test_commit_balanced_csv_posts_journal_and_moves_pnl() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let imported = upload(&owner, "commit", BALANCED).await.expect(201);
    assert_eq!(list(&imported).len(), 1);
    let body = &imported[0];
    assert!(body["journal_number"].as_str().unwrap().starts_with("JE-"));
    assert_eq!(body["source"], "import:simplepay");
    assert_eq!(body["status"], "posted");
    assert_eq!(body["memo"], "SimplePay salaries");
    assert_eq!(body["entry_date"], "2026-09-01");
    assert_eq!(body["debit_total_zar"], "100.00");
    assert_eq!(body["credit_total_zar"], "100.00");

    let listed = owner.get("/api/v1/journals").await.expect(200);
    row(&listed["items"], "id", id_of(body));

    let balances = account_balances(&owner).await;
    assert_eq!(balances["5000"], "100.00");
    assert_eq!(balances["1100"], "-100.00");

    let expenses = expenses(&owner, "2026-09-01", "2026-09-30").await;
    assert_eq!(row(&expenses, "code", "5000")["amount_zar"], "100.00");
}

#[actix_web::test]
async fn test_commit_unbalanced_csv_returns_400() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let resp = upload(&owner, "commit", UNBALANCED).await;
    assert_eq!(resp.status(), 400);
    let detail = resp.detail().to_lowercase();
    assert!(
        detail.contains("balance") || detail.contains("line"),
        "{detail}"
    );
}

#[actix_web::test]
async fn test_second_commit_same_month_returns_409() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    upload(&owner, "commit", BALANCED).await.expect(201);
    let second = upload(&owner, "commit", BALANCED).await;
    assert_eq!(second.status(), 409);
    assert_eq!(
        second.detail(),
        "SimplePay import already exists for this month"
    );
}

#[actix_web::test]
async fn test_preview_unbalanced_returns_200_with_errors() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let body = upload(&owner, "preview", UNBALANCED).await.expect(200);
    assert_eq!(body["balanced"], json!(false));
    let errors = list(&body["errors"]);
    assert!(!errors.is_empty());
    assert!(errors.iter().any(|error| {
        let message = error["message"].as_str().unwrap().to_lowercase();
        message.contains("balance")
    }));
    assert_eq!(body["debit_total"], "100.00");
    assert_eq!(body["credit_total"], "50.00");
}

#[actix_web::test]
async fn test_several_dates_post_one_journal_per_date() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let preview = upload(&owner, "preview", MULTI_DATE).await.expect(200);
    let journals: Vec<Value> = list(&preview["journals"])
        .iter()
        .map(|j| {
            json!([
                j["entry_date"],
                j["narration"],
                j["line_count"],
                j["debit_total"]
            ])
        })
        .collect();
    assert_eq!(
        journals,
        [
            json!(["2026-09-01", "Sept salaries", 2, "100.00"]),
            json!(["2026-10-31", "Oct salaries", 2, "200.00"]),
        ]
    );

    let imported = upload(&owner, "commit", MULTI_DATE).await.expect(201);
    let posted: Vec<Value> = list(&imported)
        .iter()
        .map(|j| json!([j["entry_date"], j["memo"], j["debit_total_zar"]]))
        .collect();
    assert_eq!(
        posted,
        [
            json!(["2026-09-01", "Sept salaries", "100.00"]),
            json!(["2026-10-31", "Oct salaries", "200.00"]),
        ]
    );
    let october = expenses(&owner, "2026-10-01", "2026-10-31").await;
    assert_eq!(row(&october, "code", "5000")["amount_zar"], "200.00");

    // The October import is now a duplicate too, not only the first row's month.
    let bonus = "Date,Narration,Account,Debit,Credit\n\
        2026-10-25,Oct bonus,5000,5.00,\n\
        2026-10-25,Oct bonus,1100,,5.00\n";
    assert_eq!(upload(&owner, "commit", bonus).await.status(), 409);
}

#[actix_web::test]
async fn test_several_dates_with_one_unbalanced_date_import_nothing() {
    const PROBLEM: &str = "Rows dated 31 Oct 2026 do not balance";
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let csv = MULTI_DATE.replace("1100,,200.00", "1100,,150.00");
    let preview = upload(&owner, "preview", &csv).await.expect(200);
    assert_eq!(preview["balanced"], json!(false));
    let messages: Vec<&Value> = list(&preview["errors"])
        .iter()
        .map(|error| &error["message"])
        .collect();
    assert_eq!(messages, [PROBLEM]);
    let refused = upload(&owner, "commit", &csv).await;
    assert_eq!(refused.status(), 400);
    assert_eq!(refused.detail(), PROBLEM);
    let balances = account_balances(&owner).await;
    let cost = balances.get("5000").map_or("0", String::as_str);
    assert_eq!(dec(cost), dec("0"));
}

#[actix_web::test]
async fn test_several_dates_with_one_locked_date_import_nothing() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let period = create_books_period(&owner, "2026-10-01", "2026-10-31").await;
    let lock = format!("/api/v1/books-periods/{}/lock", id_of(&period));
    post_empty(&owner, &lock).await.expect(200);
    let refused = upload(&owner, "commit", MULTI_DATE).await;
    assert_eq!(refused.status(), 409);
    assert_eq!(
        refused.detail(),
        "Books period is locked for 31 Oct 2026. Nothing was imported."
    );
    let listed = owner.get("/api/v1/journals").await.expect(200);
    assert!(
        list(&listed["items"])
            .iter()
            .all(|item| item["source"] != "import:simplepay")
    );
}
