//! What tests do with values all the time: the shop's calendar and exact amounts.

use chrono::{Days, NaiveDate, Utc};
use firstout_backend::domain::time::shop_date;
use rust_decimal::Decimal;
use serde_json::Value;

/// Python's `date.today()`, on the shop's calendar so a run around midnight agrees with the app.
pub fn today() -> NaiveDate {
    shop_date(Utc::now())
}

/// Today plus this many days, as the API writes dates.
pub fn day(offset: i64) -> String {
    let days = Days::new(offset.unsigned_abs());
    let date = if offset < 0 {
        today() - days
    } else {
        today() + days
    };
    date.to_string()
}

/// Python's `Decimal(body["field"])`: equal whatever the scale. Money is always a string.
#[track_caller]
pub fn decimal(value: &Value) -> Decimal {
    dec(value
        .as_str()
        .unwrap_or_else(|| panic!("not a decimal string: {value}")))
}

/// The text of a JSON string.
#[track_caller]
pub fn text(value: &Value) -> &str {
    value
        .as_str()
        .unwrap_or_else(|| panic!("not text: {value}"))
}

/// An exact amount, Python's `Decimal("12.50")`.
#[track_caller]
pub fn dec(text: &str) -> Decimal {
    text.parse()
        .unwrap_or_else(|cause| panic!("{cause}: {text}"))
}
