//! Reading money back: account balances as exact decimals.

use rust_decimal::Decimal;
use serde_json::Value;

use crate::support::{Client, row};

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
