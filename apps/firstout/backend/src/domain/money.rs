//! Rounding and printing of amounts.

use std::num::NonZeroU64;

use bigdecimal::{BigDecimal, RoundingMode};
use rust_decimal::{Decimal, RoundingStrategy};
use utoipa::{
    PartialSchema, ToSchema,
    openapi::{ObjectBuilder, RefOr, Schema, schema::Type},
};

/// The documented text format for a decimal in a Firstout response.
pub(crate) struct DecimalText;

impl PartialSchema for DecimalText {
    fn schema() -> RefOr<Schema> {
        ObjectBuilder::new()
            .schema_type(Type::String)
            .pattern(Some(r"^(?!^[-+.]*$)[+-]?0*\d*\.?\d*$"))
            .into()
    }
}

impl ToSchema for DecimalText {}

/// Keep the default Python Decimal context between intermediate operations, including when
/// leading fractional zeros leave too few significant digits in a rust_decimal::Decimal.
pub(super) fn in_context(value: BigDecimal) -> BigDecimal {
    const PRECISION: NonZeroU64 = NonZeroU64::MIN.saturating_add(27);
    value.with_precision_round(PRECISION, RoundingMode::HalfEven)
}

pub(crate) fn wide_decimal(value: Decimal) -> BigDecimal {
    BigDecimal::new(value.mantissa().into(), i64::from(value.scale()))
}

/// Python's Decimal text retains coefficient zeros and uses scientific notation
/// for a positive exponent or an adjusted exponent below -6.
pub(crate) fn python_decimal_text(digits: &str, exponent: i64, negative: bool) -> String {
    let digits = if digits.is_empty() { "0" } else { digits };
    let sign = if negative { "-" } else { "" };
    let adjusted = exponent + digits.len() as i64 - 1;
    if exponent > 0 || adjusted < -6 {
        let (first, rest) = digits.split_at(1);
        let point = if rest.is_empty() { "" } else { "." };
        format!("{sign}{first}{point}{rest}E{adjusted:+}")
    } else if exponent == 0 {
        format!("{sign}{digits}")
    } else if adjusted >= 0 {
        let (whole, fraction) = digits.split_at(adjusted as usize + 1);
        format!("{sign}{whole}.{fraction}")
    } else {
        let zeros = "0".repeat((-adjusted - 1) as usize);
        format!("{sign}0.{zeros}{digits}")
    }
}

pub const HALF_UP: RoundingStrategy = RoundingStrategy::MidpointAwayFromZero;
/// Python's default, `ROUND_HALF_EVEN`.
pub const HALF_EVEN: RoundingStrategy = RoundingStrategy::MidpointNearestEven;
/// Towards zero, Python's `ROUND_DOWN`.
pub const DOWN: RoundingStrategy = RoundingStrategy::ToZero;

/// Python's `value.quantize(Decimal("0.01"), rounding=...)`: exactly `places` decimals, so
/// `5` becomes `5.00`, and a small loss `-0.00`. Each call site keeps the rounding its Python
/// has.
pub fn quantize(value: Decimal, places: u32, rounding: RoundingStrategy) -> Decimal {
    let mut rounded = value.round_dp_with_strategy(places, rounding);
    rounded.rescale(places);
    // `rust_decimal` drops the sign with the last digit, Python keeps it.
    rounded.set_sign_negative(value.is_sign_negative());
    rounded
}

/// Python's `sum(values)`. It starts at a positive zero, so it never ends in a negative one;
/// `rust_decimal` makes `0 + -0` a `-0`.
pub fn total(values: impl IntoIterator<Item = Decimal>) -> Decimal {
    let sum: Decimal = values.into_iter().sum();
    if sum.is_zero() { sum.abs() } else { sum }
}

/// Python's `left * right`. Zero times a negative number is `-0`; `rust_decimal` drops the sign.
pub fn times(left: Decimal, right: Decimal) -> Decimal {
    let mut product = left * right;
    product.set_sign_negative(left.is_sign_negative() != right.is_sign_negative());
    product
}

/// Two decimals, half up.
pub fn cents(value: Decimal) -> Decimal {
    quantize(value, 2, HALF_UP)
}

/// Python's `value / by`: 28 digits, half to even, rounded once. An exact quotient has the
/// decimals of `value` less those of `by`, or as many as it needs. `None` for a division by zero
/// or a quotient too large for `Decimal`.
///
/// `rust_decimal` divides to 28 or 29 digits, so rounding that again can move the last one.
///
/// ponytail: `Decimal` holds 28 places, so below 0.1 the quotient stops there, still rounded
/// once, and Python's goes on. Where such quotients are added up, ranked or compared, use
/// integers or a wider decimal: the last places can put a line in another class.
pub fn divide(value: Decimal, by: Decimal) -> Option<Decimal> {
    const TEN_27: u128 = 10_u128.pow(27);
    const TEN_28: u128 = 10_u128.pow(28);
    let dividend = value.mantissa().unsigned_abs();
    let divisor = by.mantissa().unsigned_abs();
    if divisor == 0 {
        return None;
    }
    let mut places = value.scale() as i32 - by.scale() as i32;
    // A `Decimal` has 96 bits, so ten times a remainder fits.
    let (mut digits, mut rest) = (dividend / divisor, dividend % divisor);
    while rest != 0 && digits < TEN_27 && places < 28 {
        digits = digits * 10 + rest * 10 / divisor;
        rest = rest * 10 % divisor;
        places += 1;
    }
    let (mut twice_rest, mut whole) = (rest * 2, divisor);
    if digits >= TEN_28 {
        // 29 digits before the point: the last one is part of what is rounded away.
        twice_rest = (digits % 10 * divisor + rest) * 2;
        whole = divisor * 10;
        digits /= 10;
        places -= 1;
    }
    if twice_rest > whole || (twice_rest == whole && digits % 2 == 1) {
        digits += 1;
        if digits == TEN_28 {
            digits = TEN_27;
            places -= 1;
        }
    }
    let zeros = 10_u128.checked_pow(places.min(0).unsigned_abs())?;
    let digits = i128::try_from(digits.checked_mul(zeros)?).ok()?;
    let mut quotient = Decimal::try_from_i128_with_scale(digits, places.max(0) as u32).ok()?;
    quotient.set_sign_negative(value.is_sign_negative() != by.is_sign_negative());
    Some(quotient)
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
    fn a_zero_has_the_sign_that_python_gives_it() {
        let d = |value: &str| value.parse::<Decimal>().unwrap();
        for rounding in [HALF_UP, HALF_EVEN, DOWN] {
            assert_eq!(text("-0.004", 2, rounding), "-0.00");
            assert_eq!(text("0.004", 2, rounding), "0.00");
            assert_eq!(text("0", 2, rounding), "0.00");
        }
        assert_eq!(cents(d("-0.005")).to_string(), "-0.01");
        // The margin of R100,000.00 sales that cost R100,001.00.
        let lost = Decimal::ONE_HUNDRED * (d("100000.00") - d("100001.00")) / d("100000.00");
        assert_eq!(cents(lost).to_string(), "-0.00");
        assert_eq!(cents(d("2.50") - d("2.50")).to_string(), "0.00");

        let small_loss = cents(d("-0.004"));
        assert_eq!(total([small_loss, small_loss]).to_string(), "0.00");
        assert_eq!(total([d("-1.00"), small_loss]).to_string(), "-1.00");
        assert_eq!(total([d("1.00"), d("-1.00")]).to_string(), "0.00");

        assert!(times(d("-2.50"), Decimal::ZERO).is_sign_negative());
        assert!(times(small_loss, d("1.15")).is_sign_negative());
        assert!(!times(small_loss, d("-1")).is_sign_negative());
        assert!(!times(d("2.50"), Decimal::ZERO).is_sign_negative());
        assert_eq!(times(d("-2.50"), d("2")).to_string(), "-5.00");
        assert_eq!(format_money(d("-0.001"), "ZAR"), "R -0.00");
    }

    /// Expected values from Python's `decimal`.
    #[test]
    fn divide_matches_python() {
        for (value, by, expected) in [
            // `rust_decimal` has 29 digits here: 40.666666666666666666666666667.
            ("122", "3", "40.66666666666666666666666667"),
            ("-100.00", "7", "-14.28571428571428571428571429"),
            ("0.05", "3", "0.0166666666666666666666666667"),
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
