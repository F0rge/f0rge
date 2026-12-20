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
    sku_average_cost(value, quantity).map(|average| average.amount)
}

/// Quantity and subtotal for division. When the subtotal needs a positive
/// exponent, scale both sides by the same power of ten to fit in Decimal.
pub(crate) fn priced_stock_total(
    location_stocks: impl IntoIterator<Item = (Decimal, Option<Decimal>)>,
) -> (Decimal, Decimal) {
    let mut quantity = Decimal::ZERO;
    let mut value = StockValue::default();
    for (on_hand, unit_cost) in location_stocks {
        if let Some(unit_cost) = unit_cost.filter(|_| on_hand > Decimal::ZERO) {
            quantity += on_hand;
            // Python rounds both the product and each running sum. Multiplying
            // Decimals first would drop a zero's scale and can round twice.
            let term = StockValue::rounded(
                on_hand.mantissa() * unit_cost.mantissa(),
                (on_hand.scale() + unit_cost.scale()) as i32,
            );
            value = value.plus(term);
        }
    }
    let shift = (-value.scale).max(0);
    (
        Decimal::from_i128_with_scale(quantity.mantissa(), quantity.scale() + shift as u32),
        Decimal::from_i128_with_scale(value.coefficient, (value.scale + shift) as u32),
    )
}

/// Stored quantities are numeric(14,4) and costs numeric(18,4). Their exact
/// product fits in i128. A running sum can exceed Decimal's integral range
/// even though the final average fits.
#[derive(Default)]
struct StockValue {
    coefficient: i128,
    scale: i32,
}

impl StockValue {
    fn plus(self, term: Self) -> Self {
        // A product has at most eight fractional places. Only a subtotal
        // above 10^30 can put the two scales more than ten places apart.
        // Leave ten guard digits and keep a nonzero tail to break ties.
        let scale = term.scale.max(self.scale).min(self.scale + 10);
        let left = self.coefficient * 10_i128.pow((scale - self.scale) as u32);
        let right = if term.scale <= scale {
            term.coefficient * 10_i128.pow((scale - term.scale) as u32)
        } else {
            let divisor = 10_i128.pow((term.scale - scale) as u32);
            let kept = term.coefficient / divisor;
            if kept % 10 == 0 && term.coefficient % divisor != 0 {
                kept + term.coefficient.signum()
            } else {
                kept
            }
        };
        Self::rounded(left + right, scale)
    }

    /// The legacy context rounds half-even to 28 significant digits.
    fn rounded(coefficient: i128, scale: i32) -> Self {
        let magnitude = coefficient.unsigned_abs();
        let digits = magnitude.checked_ilog10().map_or(1, |log| log + 1);
        let drop = digits.saturating_sub(28);
        if drop == 0 {
            return Self { coefficient, scale };
        }
        let factor = 10_i128.pow(drop);
        let mut rounded = coefficient / factor;
        let twice_remainder = (coefficient % factor).abs() * 2;
        if twice_remainder > factor || (twice_remainder == factor && rounded % 2 != 0) {
            rounded += coefficient.signum();
        }
        let mut places = scale - drop as i32;
        if rounded.unsigned_abs() == 10_u128.pow(28) {
            rounded /= 10;
            places -= 1;
        }
        Self {
            coefficient: rounded,
            scale: places,
        }
    }
}

/// The SKU responses use Python Decimal's 28 significant digits, even when the fractional
/// part has more than 28 places. Keep that representation at the wire boundary.
pub(crate) struct AverageCost {
    pub amount: Decimal,
    coefficient: u128,
    exponent: i32,
    negative: bool,
}

impl AverageCost {
    pub fn text(&self) -> String {
        decimal_text(&self.coefficient.to_string(), self.exponent, self.negative)
    }
}

pub(crate) fn sku_average_cost_text(value: Decimal, quantity: Decimal) -> Option<String> {
    sku_average_cost(value, quantity).map(|average| average.text())
}

pub(crate) fn sku_average_cost(value: Decimal, quantity: Decimal) -> Option<AverageCost> {
    let mut numerator = value.mantissa().unsigned_abs();
    let mut denominator = quantity.mantissa().unsigned_abs();
    if denominator == 0 {
        return None;
    }
    let preferred = quantity.scale() as i32 - value.scale() as i32;
    if numerator == 0 {
        return Some(AverageCost {
            amount: Decimal::from_i128_with_scale(0, (-preferred).max(0) as u32),
            coefficient: 0,
            exponent: preferred,
            negative: false,
        });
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
    let negative = value.is_sign_negative() != quantity.is_sign_negative();
    // Construct the numeric cost directly from the same rounded digits.
    // Dividing to 29 digits and then rounding again can change a cent.
    let amount = if (-28..=0).contains(&exponent) {
        let signed = if negative {
            -(coefficient as i128)
        } else {
            coefficient as i128
        };
        Decimal::from_i128_with_scale(signed, (-exponent) as u32)
    } else {
        // Positive exponents here denote exact integers. For sub-cent values
        // requiring more than 28 places, retain Decimal's precision limit.
        divide(value, quantity)?
    };
    Some(AverageCost {
        amount,
        coefficient,
        exponent,
        negative,
    })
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
    fn stock_warnings_use_the_same_unrounded_ratio_as_the_sku() {
        let common = (d("9000000000.0000"), Some(d("20000000000000.0050")));
        let last = (d("600.0000"), Some(d("19999999999999.9983")));
        let rows = std::iter::repeat_n(common, 62_000).chain([last]);
        let (quantity, value) = priced_stock_total(rows.clone());
        let expected = "20000000000000.00499999999999";
        assert_eq!(
            sku_average_cost_text(value, quantity).as_deref(),
            Some(expected)
        );
        let average = sku_level_unit_cost(rows).unwrap();
        assert_eq!(average, d(expected));
        assert_eq!(
            average.round_dp_with_strategy(2, rust_decimal::RoundingStrategy::MidpointAwayFromZero),
            d("20000000000000.00")
        );
    }

    #[test]
    fn large_subtotals_keep_their_exponent_until_division() {
        let largest = (d("9999999999.9999"), Some(d("99999999999999.9999")));
        let last = (d("2.0000"), Some(d("99999999999999.0000")));
        let rows = std::iter::repeat_n(largest, 10_000).chain([last]);
        for (quantity, value) in [
            priced_stock_total(rows),
            priced_stock_total(std::iter::repeat_n(largest, 79_229)),
        ] {
            assert_eq!(
                sku_average_cost_text(value, quantity).as_deref(),
                Some("99999999999999.99990000000000")
            );
            assert_eq!(
                sku_average_cost(value, quantity).map(|cost| cost.amount),
                largest.1
            );
        }
    }

    #[test]
    fn small_terms_break_ties_even_when_their_last_place_would_overflow() {
        // At 10^30 a unit in the last place is 1,000. Keep the 0.00000001
        // above and below the halfway point without aligning to 39 digits.
        for (term, expected) in [
            (50_000_000_000, 0),
            (50_000_000_001, 1),
            (-50_000_000_001, -1),
        ] {
            let large = StockValue::rounded(2 * 10_i128.pow(27), -3);
            let result = large.plus(StockValue::rounded(term, 8));
            assert_eq!(result.scale, -3);
            assert_eq!(result.coefficient, 2 * 10_i128.pow(27) + expected);
        }
    }

    #[test]
    fn cancellation_keeps_the_legacy_order_of_rounding() {
        let quantity = d("9999999999.9999");
        let cost = d("99999999999999.9999");
        let positive = (quantity, Some(cost));
        let negative = (quantity, Some(-cost));
        let tiny = (d("0.0001"), Some(d("0.0001")));
        for (rows, expected) in [
            (
                [positive, negative, tiny],
                "5.000000000000025000000000000E-19",
            ),
            ([positive, tiny, negative], "0"),
        ] {
            let (quantity, value) = priced_stock_total(rows);
            assert_eq!(
                sku_average_cost_text(value, quantity).as_deref(),
                Some(expected)
            );
        }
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
