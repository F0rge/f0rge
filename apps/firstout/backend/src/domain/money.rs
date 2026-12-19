//! Rounding and printing of amounts.

use rust_decimal::{Decimal, RoundingStrategy};

pub const HALF_UP: RoundingStrategy = RoundingStrategy::MidpointAwayFromZero;
/// Python's default, `ROUND_HALF_EVEN`.
pub const HALF_EVEN: RoundingStrategy = RoundingStrategy::MidpointNearestEven;
/// Towards zero, Python's `ROUND_DOWN`.
pub const DOWN: RoundingStrategy = RoundingStrategy::ToZero;

/// Python's `value.quantize(Decimal("0.01"), rounding=...)`: exactly `places` decimals, so
/// `5` becomes `5.00`. Each call site keeps the rounding its Python has.
pub fn quantize(value: Decimal, places: u32, rounding: RoundingStrategy) -> Decimal {
    let mut rounded = value.round_dp_with_strategy(places, rounding);
    rounded.rescale(places);
    rounded
}

/// Two decimals, half up.
pub fn cents(value: Decimal) -> Decimal {
    quantize(value, 2, HALF_UP)
}

/// Python's `value / by` for a quotient that is shown unrounded: 28 digits where `Decimal` can
/// hold 29, and an exact one with the decimals of `value` less those of `by` or as many as it
/// needs. Below 0.1 it has fewer, because its 28 places include the leading zeros. `None` for a
/// division by zero.
pub fn divide(value: Decimal, by: Decimal) -> Option<Decimal> {
    let quotient = value.checked_div(by)?;
    let digits = |number: Decimal| {
        let log = number.mantissa().unsigned_abs().checked_ilog10();
        log.map_or(0, |log| log + 1)
    };
    let mut shortest = quotient.normalize();
    if digits(shortest) < 28 && shortest.checked_mul(by) == Some(value) {
        let places = value.scale().saturating_sub(by.scale());
        shortest.rescale(shortest.scale().max(places));
        return Some(shortest);
    }
    let extra = digits(quotient).saturating_sub(28);
    let places = quotient.scale().saturating_sub(extra);
    Some(quotient.round_dp_with_strategy(places, HALF_EVEN))
}

/// `R 1 234.50` for rand, `USD 1,234.50` for the rest.
pub fn format_money(amount: Decimal, currency: &str) -> String {
    let currency = currency.to_uppercase();
    let (symbol, separator) = if currency == "ZAR" {
        ("R", ' ')
    } else {
        (currency.as_str(), ',')
    };
    let text = cents(amount).to_string();
    let (whole, fraction) = text.split_once('.').unwrap_or((&text, "00"));
    let (sign, digits) = whole
        .strip_prefix('-')
        .map_or(("", whole), |digits| ("-", digits));
    let mut grouped = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(separator);
        }
        grouped.push(digit);
    }
    format!("{symbol} {sign}{grouped}.{fraction}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(value: &str, places: u32, rounding: RoundingStrategy) -> String {
        quantize(value.parse().unwrap(), places, rounding).to_string()
    }

    /// Expected values from Python's `decimal`.
    #[test]
    fn quantize_matches_python() {
        assert_eq!(text("5", 2, HALF_UP), "5.00");
        assert_eq!(text("2.005", 2, HALF_UP), "2.01");
        assert_eq!(text("-2.005", 2, HALF_UP), "-2.01");
        assert_eq!(text("2.005", 2, HALF_EVEN), "2.00");
        assert_eq!(text("2.015", 2, HALF_EVEN), "2.02");
        assert_eq!(text("2.0099", 2, DOWN), "2.00");
    }

    /// Expected values from Python's `decimal`.
    #[test]
    fn divide_matches_python() {
        for (value, by, expected) in [
            ("449.99985000", "7.5000", "59.99998"),
            ("450.00000000", "7.5000", "60.0000"),
            ("0.00000000", "3.0000", "0.0000"),
            ("100.00000000", "3.0000", "33.33333333333333333333333333"),
            ("1000.00000000", "0.0300", "33333.33333333333333333333333"),
            ("1", "8", "0.125"),
        ] {
            let quotient = divide(value.parse().unwrap(), by.parse().unwrap()).unwrap();
            assert_eq!(quotient.to_string(), expected, "{value} / {by}");
        }
        assert_eq!(divide(Decimal::ONE, Decimal::ZERO), None);
    }

    #[test]
    fn money_prints_with_groups() {
        let money = |value: &str, currency| format_money(value.parse().unwrap(), currency);
        assert_eq!(money("1234567.5", "zar"), "R 1 234 567.50");
        assert_eq!(money("1234.5", "usd"), "USD 1,234.50");
        assert_eq!(money("-100", "ZAR"), "R -100.00");
        assert_eq!(money("0.005", "ZAR"), "R 0.01");
    }
}
