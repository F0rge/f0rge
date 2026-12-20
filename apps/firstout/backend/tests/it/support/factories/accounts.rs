use rust_decimal::Decimal;
use serde_json::Value;

use super::values::decimal;
use crate::support::{Client, row};

/// The balance of an account as `GET /accounts` gives it. Python's `_account_balance`.
pub async fn balance(client: &Client, code: &str) -> Decimal {
    let accounts = client.get("/api/v1/accounts").await.expect(200);
    decimal(&row(&accounts, "code", code)["balance_zar"])
}

/// Every account's balance, as sent. Python's `_account_balances`.
pub async fn balances(client: &Client) -> Vec<(String, String)> {
    let accounts = client.get("/api/v1/accounts").await.expect(200);
    let text = |account: &Value, name: &str| account[name].as_str().unwrap().to_owned();
    accounts
        .as_array()
        .unwrap()
        .iter()
        .map(|account| (text(account, "code"), text(account, "balance_zar")))
        .collect()
}
