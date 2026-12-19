//! Accounts, journals and books periods, and reading their amounts back.
//! Reading money back: account balances as exact decimals.

use crate::support::Client;
use crate::support::Response;
use crate::support::TestApp;
use crate::support::row;
use actix_web::http::Method;
use rust_decimal::Decimal;
use serde_json::Value;
use serde_json::json;
use std::collections::HashMap;
use uuid::Uuid;

#[track_caller]
pub fn id_of(record: &Value) -> &str {
    record["id"]
        .as_str()
        .unwrap_or_else(|| panic!("no id: {record}"))
}

/// The objects of a JSON list, or a panic that shows what came instead.
#[track_caller]
pub fn list(value: &Value) -> &Vec<Value> {
    value
        .as_array()
        .unwrap_or_else(|| panic!("not a list: {value}"))
}

/// httpx's `client.post(path)`: no body at all, not even `null`.
pub async fn post_empty(client: &Client, path: &str) -> Response {
    client.request(Method::POST, path).send().await
}

async fn accounts_by_code(client: &Client, field: &str) -> HashMap<String, String> {
    let accounts = client.get("/api/v1/accounts").await.expect(200);
    list(&accounts)
        .iter()
        .map(|account| {
            let text = |name: &str| account[name].as_str().unwrap().to_owned();
            (text("code"), text(field))
        })
        .collect()
}

/// Python's `_account_ids`: account ID by code.
pub async fn account_ids(client: &Client) -> HashMap<String, String> {
    accounts_by_code(client, "id").await
}

/// Python's `_account_balances`: `balance_zar` by code, as printed.
pub async fn account_balances(client: &Client) -> HashMap<String, String> {
    accounts_by_code(client, "balance_zar").await
}

/// Python's `_manual_body` with its defaults: R100 of rent paid from the bank on
/// 2026-09-01. Change fields on the returned body.
pub fn manual_body(accounts: &HashMap<String, String>, status: &str) -> Value {
    json!({
        "entry_date": "2026-09-01",
        "memo": "Rent",
        "source": "manual",
        "status": status,
        "lines": [
            {"account_id": accounts["5000"], "debit_zar": "100.00", "credit_zar": "0.00"},
            {"account_id": accounts["1100"], "debit_zar": "0.00", "credit_zar": "100.00"},
        ],
    })
}

/// A posted journal that moves `amount` between two accounts.
pub async fn post_pair(
    client: &Client,
    accounts: &HashMap<String, String>,
    date: &str,
    debit: &str,
    credit: &str,
    amount: &str,
) -> Value {
    let body = json!({
        "entry_date": date,
        "status": "posted",
        "lines": [
            {"account_id": accounts[debit], "debit_zar": amount, "credit_zar": "0.00"},
            {"account_id": accounts[credit], "debit_zar": "0.00", "credit_zar": amount},
        ],
    });
    client.post("/api/v1/journals", body).await.expect(201)
}

/// `test_vat201_control._journal`: one signed amount per account code, positive for a debit.
pub async fn signed_journal(
    client: &Client,
    accounts: &HashMap<String, String>,
    lines: &[(&str, &str)],
    day: &str,
    status: &str,
) -> Value {
    let lines: Vec<Value> = lines
        .iter()
        .map(|(code, amount)| match amount.strip_prefix('-') {
            Some(credit) => json!({"account_id": accounts[*code], "credit_zar": credit}),
            None => json!({"account_id": accounts[*code], "debit_zar": amount}),
        })
        .collect();
    let body = json!({"entry_date": day, "memo": "Test VAT", "status": status, "lines": lines});
    client.post("/api/v1/journals", body).await.expect(201)
}

/// A posted system journal, written as rows: what Python's `LedgerPostingService.post`
/// leaves behind, which no route does on its own. Each line is (code, debit, credit).
/// Returns the journal ID.
pub fn system_entry(
    app: &TestApp,
    document_type: &str,
    memo: &str,
    lines: &[(&str, &str, &str)],
    date: &str,
) -> String {
    let id = Uuid::new_v4().to_string();
    let document_id = Uuid::new_v4().to_string();
    app.sql(
        "INSERT INTO journal_entries (id, document_type, document_id, memo, status, entry_date, created_at)
         VALUES ($1::uuid, $2, $3::uuid, $4, 'posted', $5::date, now())",
        &[&id, document_type, &document_id, memo, date],
    );
    for (code, debit, credit) in lines {
        let added = app.sql(
            "INSERT INTO journal_lines (id, entry_id, account_id, debit_zar, credit_zar)
             SELECT gen_random_uuid(), $1::uuid, id, $3::numeric, $4::numeric
             FROM accounts WHERE code = $2 AND team_id = $5::uuid",
            &[&id, code, debit, credit, &app.team_id().to_string()],
        );
        assert_eq!(added, 1, "no account {code}");
    }
    id
}

/// An account of another business, for tests that it stays hidden. Returns its ID.
pub fn foreign_account(
    app: &TestApp,
    team_id: Uuid,
    code: &str,
    name: &str,
    is_bank: bool,
) -> String {
    let id = Uuid::new_v4().to_string();
    app.sql(
        "INSERT INTO accounts (id, team_id, code, type, name, is_system, is_archived, is_bank, tax_treatment, created_at, updated_at)
         VALUES ($1::uuid, $2::uuid, $3, 'asset', $4, false, false, $5::boolean, 'none', now(), now())",
        &[&id, &team_id.to_string(), code, name, &is_bank.to_string()],
    );
    id
}

/// An open books period as the API returns it.
pub async fn create_books_period(client: &Client, from: &str, to: &str) -> Value {
    let body = json!({"period_from": from, "period_to": to});
    client.post("/api/v1/books-periods", body).await.expect(201)
}

/// A books period of another business. Returns its ID.
pub fn foreign_books_period(app: &TestApp, team_id: Uuid, from: &str, to: &str) -> String {
    let id = Uuid::new_v4().to_string();
    app.sql(
        "INSERT INTO books_periods (id, team_id, period_from, period_to, status, created_at, updated_at)
         VALUES ($1::uuid, $2::uuid, $3::date, $4::date, 'open', now(), now())",
        &[&id, &team_id.to_string(), from, to],
    );
    id
}

/// A money field, for where the Python compares `Decimal(value)` and not the text.
#[track_caller]
pub fn decimal(value: &Value) -> Decimal {
    let text = value
        .as_str()
        .unwrap_or_else(|| panic!("money is a string, not {value}"));
    text.parse().unwrap()
}

/// A decimal literal.
#[track_caller]
pub fn d(text: &str) -> Decimal {
    text.parse().unwrap()
}

/// Python's `_account_balance`.
pub async fn account_balance(client: &Client, code: &str) -> Decimal {
    let accounts = client.get("/api/v1/accounts").await.expect(200);
    decimal(&row(&accounts, "code", code)["balance_zar"])
}
