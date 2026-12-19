use rust_decimal::Decimal;
use serde_json::Value;

use crate::support::{Client, row};

/// A money or cost field: a JSON string.
#[track_caller]
pub fn decimal(value: &Value) -> Decimal {
    let text = value
        .as_str()
        .unwrap_or_else(|| panic!("not a decimal string: {value}"));
    text.parse().unwrap()
}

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
