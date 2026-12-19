//! Stock per SKU and location. Bins hold the same quantity split up; the unit cost is the
//! weighted average of the location.

use rust_decimal::Decimal;
use uuid::Uuid;

use super::{money::divide, time::Timestamp};

#[derive(Debug, Clone, PartialEq)]
pub struct LocationStock {
    pub id: Uuid,
    pub sku_id: Uuid,
    pub location_id: Uuid,
    pub on_hand: Decimal,
    pub unit_cost_zar: Option<Decimal>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// A stock row with the parts of its location that readers need.
#[derive(Debug, Clone, PartialEq)]
pub struct StockAtLocation {
    pub stock: LocationStock,
    pub location_name: String,
    pub location_is_archived: bool,
}

/// One row of the stock list per location.
#[derive(Debug, Clone, PartialEq)]
pub struct StockLevel {
    pub sku_id: Uuid,
    pub location_id: Uuid,
    pub location_name: String,
    pub on_hand: Decimal,
    pub unit_cost_zar: Option<Decimal>,
}

/// Units ordered from suppliers and not yet received.
#[derive(Debug, Clone, PartialEq)]
pub struct SkuStock {
    pub id: Uuid,
    pub sku_id: Uuid,
    pub on_order: Decimal,
}

/// The average unit cost over locations that hold stock at a known cost. Takes quantity and
/// unit cost per location.
pub fn sku_level_unit_cost(
    location_stocks: impl IntoIterator<Item = (Decimal, Option<Decimal>)>,
) -> Option<Decimal> {
    let (quantity, value) = priced_stock_total(location_stocks);
    divide(value, quantity)
}

pub(crate) fn priced_stock_total(
    location_stocks: impl IntoIterator<Item = (Decimal, Option<Decimal>)>,
) -> (Decimal, Decimal) {
    let (mut quantity, mut value) = (Decimal::ZERO, Decimal::ZERO);
    for (on_hand, unit_cost) in location_stocks {
        if let Some(unit_cost) = unit_cost.filter(|_| on_hand > Decimal::ZERO) {
            quantity += on_hand;
            // Python rounds both the product and each running sum. Multiplying
            // Decimals first would drop a zero's scale and can round twice.
            let term = stock_value(
                on_hand.mantissa() * unit_cost.mantissa(),
                on_hand.scale() + unit_cost.scale(),
            );
            let scale = value.scale().max(term.scale());
            let aligned = |n: Decimal| n.mantissa() * 10_i128.pow(scale - n.scale());
            value = stock_value(aligned(value) + aligned(term), scale);
        }
    }
    (quantity, value)
}

/// Stored quantities are numeric(14,4) and costs numeric(18,4). Their exact
/// product fits in i128, even when it exceeds Decimal's 96-bit coefficient.
/// Round once to the 28 significant digits of the legacy half-even context.
fn stock_value(coefficient: i128, scale: u32) -> Decimal {
    let magnitude = coefficient.unsigned_abs();
    let digits = magnitude.checked_ilog10().map_or(1, |log| log + 1);
    let drop = digits.saturating_sub(28).min(scale);
    if drop == 0 {
        return Decimal::from_i128_with_scale(coefficient, scale);
    }
    let factor = 10_i128.pow(drop);
    let mut rounded = coefficient / factor;
    let twice_remainder = (coefficient % factor).abs() * 2;
    if twice_remainder > factor || (twice_remainder == factor && rounded % 2 != 0) {
        rounded += coefficient.signum();
    }
    let mut places = scale - drop;
    if places > 0 && rounded.unsigned_abs() == 10_u128.pow(28) {
        rounded /= 10;
        places -= 1;
    }
    Decimal::from_i128_with_scale(rounded, places)
}

/// The SKU responses use Python Decimal's 28 significant digits, even when the fractional
/// part has more than 28 places. Keep that representation at the wire boundary.
pub(crate) fn sku_average_cost_text(value: Decimal, quantity: Decimal) -> Option<String> {
    let mut numerator = value.mantissa().unsigned_abs();
    let mut denominator = quantity.mantissa().unsigned_abs();
    if denominator == 0 {
        return None;
    }
    let preferred = quantity.scale() as i32 - value.scale() as i32;
    if numerator == 0 {
        return Some(decimal_text("0", preferred, false));
    }

    // Normalize the quotient to [1, 10). Decimal mantissas have at most 96 bits, so
    // multiplying either mantissa or a division remainder by ten fits in u128.
    let mut exponent = preferred;
    while numerator < denominator {
        numerator *= 10;
        exponent -= 1;
    }
    while numerator / denominator >= 10 {
        denominator *= 10;
        exponent += 1;
    }

    let mut coefficient = 0;
    for digits in 1..=28 {
        coefficient = coefficient * 10 + numerator / denominator;
        let remainder = numerator % denominator;
        if digits == 28 {
            let comparison = (2 * remainder).cmp(&denominator);
            if comparison.is_gt() || (comparison.is_eq() && coefficient % 2 == 1) {
                coefficient += 1;
                if coefficient == 10_u128.pow(28) {
                    coefficient /= 10;
                    exponent += 1;
                }
            }
            break;
        }
        if remainder == 0 && exponent <= preferred {
            break;
        }
        numerator = remainder * 10;
        exponent -= 1;
    }
    Some(decimal_text(
        &coefficient.to_string(),
        exponent,
        value.is_sign_negative() != quantity.is_sign_negative(),
    ))
}

fn decimal_text(digits: &str, exponent: i32, negative: bool) -> String {
    let sign = if negative { "-" } else { "" };
    let point = digits.len() as i32 + exponent;
    if exponent > 0 || point <= -6 {
        let (first, rest) = digits.split_at(1);
        let adjusted = point - 1;
        return if rest.is_empty() {
            format!("{sign}{first}E{adjusted:+}")
        } else {
            format!("{sign}{first}.{rest}E{adjusted:+}")
        };
    }
    if exponent == 0 {
        return format!("{sign}{digits}");
    }
    if point <= 0 {
        return format!("{sign}0.{}{digits}", "0".repeat((-point) as usize));
    }
    let (whole, fraction) = digits.split_at(point as usize);
    format!("{sign}{whole}.{fraction}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(value: &str) -> Decimal {
        value.parse().unwrap()
    }

    #[test]
    fn the_average_skips_empty_and_unpriced_locations() {
        let rows = [
            (d("2.0000"), Some(d("10.0000"))),
            (d("6.0000"), Some(d("20.0000"))),
            (d("5.0000"), None),
            (d("0"), Some(d("99"))),
        ];
        assert_eq!(sku_level_unit_cost(rows), Some(d("17.5")));
        assert_eq!(sku_level_unit_cost([(d("5"), None)]), None);
    }

    /// Expected texts from Python's `sku_level_unit_cost`.
    #[test]
    fn the_average_prints_like_the_pythons() {
        let text = |rows: &[(&str, &str)]| {
            let rows = rows
                .iter()
                .map(|(on_hand, cost)| (d(on_hand), Some(d(cost))));
            let (quantity, value) = priced_stock_total(rows);
            sku_average_cost_text(value, quantity).unwrap()
        };
        let rows = [("4.2500", "85.2941"), ("4.0000", "33.3333")];
        assert_eq!(text(&rows), "60.10098484848484848484848485");
        assert_eq!(
            text(&[("2.0000", "10.0000"), ("2.0000", "30.0000")]),
            "20.0000"
        );
        assert_eq!(text(&[("1.0000", "0.0000")]), "0.0000");
        assert_eq!(
            text(&[("2000000000.0011", "99999999999.9999")]),
            "99999999999.99990000000000000"
        );
        assert_eq!(
            text(&[
                ("9999999999.9999", "99999999999999.9999"),
                ("2000000000.0011", "99999999999.9999"),
            ]),
            "83349999999992.22990000000065"
        );
    }

    #[test]
    fn wire_average_rounds_half_even_and_keeps_decimal_exponents() {
        for (value, quantity, expected) in [
            ("0.05", "3", "0.01666666666666666666666666667"),
            ("1", "20000000", "5E-8"),
            ("0.0000000", "1", "0E-7"),
            ("1", "0.01", "1E+2"),
            ("1.00", "0.01", "100"),
            ("-1.0", "8", "-0.125"),
            (
                "12345678901234567890123456785",
                "1",
                "1.234567890123456789012345678E+28",
            ),
            (
                "12345678901234567890123456795",
                "1",
                "1.234567890123456789012345680E+28",
            ),
            (
                "19999999999999999999999999999",
                "2",
                "1.000000000000000000000000000E+28",
            ),
        ] {
            assert_eq!(
                sku_average_cost_text(d(value), d(quantity)).as_deref(),
                Some(expected)
            );
        }
    }
}
