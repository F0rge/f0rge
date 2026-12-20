//! Foreign amounts in rand, and what a purchase costs per unit once it has landed.

use bigdecimal::{BigDecimal, RoundingMode};
use rust_decimal::Decimal;

use super::{
    error::{Error, Result},
    money::{in_context, python_decimal_text, wide_decimal},
};

/// The rate to book at: 1 for rand, else the given one, which must be positive.
pub fn resolve_fx(currency: &str, fx_to_zar: Option<Decimal>) -> Result<Decimal> {
    if currency == "ZAR" {
        return Ok(Decimal::ONE);
    }
    fx_to_zar
        .filter(|rate| *rate > Decimal::ZERO)
        .ok_or_else(|| {
            Error::validation("fx_to_zar is required and must be positive for foreign currency")
        })
}

/// Not rounded: each caller rounds as its Python does.
pub fn convert_bill_to_zar(amount: Decimal, currency: &str, fx_to_zar: Decimal) -> Decimal {
    if currency.to_uppercase() == "ZAR" {
        amount
    } else {
        amount * fx_to_zar
    }
}

/// Spreads factory, freight and clearance cost over the lines by factory value. `lines` holds
/// quantity and factory unit amount; the answer is the rand cost per unit, not rounded.
pub fn compute_landed_unit_costs(
    lines: &[(Decimal, Decimal)],
    factory_zar: Decimal,
    freight_zar: Decimal,
    clearance_zar: Decimal,
) -> Result<Vec<BigDecimal>> {
    let bills = [factory_zar, freight_zar, clearance_zar].map(wide_decimal);
    let total_zar = landing_context(landing_context(&bills[0] + &bills[1]) + &bills[2]);
    let weights: Vec<_> = lines
        .iter()
        .map(|&(qty, amount)| landing_context(wide_decimal(qty) * wide_decimal(amount)))
        .collect();
    let total_weight = weights.iter().fold(BigDecimal::from(0), |sum, weight| {
        landing_context(sum + weight)
    });
    if total_weight <= 0 {
        // Python raises a ValueError here, which is a 500.
        return Err(Error::internal("Total line weight must be positive"));
    }
    lines
        .iter()
        .zip(weights)
        .map(|(&(qty, _), weight)| {
            if qty.is_zero() {
                return Err(Error::internal(
                    "Cannot allocate landed cost over zero units",
                ));
            }
            let share = divide(weight, &total_weight);
            let line_zar = landing_context(share * &total_zar);
            Ok(divide(line_zar, &wide_decimal(qty)))
        })
        .collect()
}

/// Match PostgreSQL numeric(18, 4) without first rounding to rust_decimal's fractional limit.
pub fn stored_unit_cost(amount: &BigDecimal) -> Result<Decimal> {
    let rounded = amount
        .with_scale_round(4, RoundingMode::HalfUp)
        .to_plain_string();
    Decimal::from_str_exact(&rounded).map_err(Error::internal)
}

pub fn landed_cost_spelling(amount: &BigDecimal) -> String {
    let (coefficient, scale) = amount.as_bigint_and_exponent();
    let text = coefficient.to_string();
    let digits = text.strip_prefix('-').unwrap_or(&text);
    python_decimal_text(digits, -scale, text.starts_with('-'))
}

fn landing_context(value: BigDecimal) -> BigDecimal {
    if value.digits() > 28 {
        in_context(value)
    } else {
        value
    }
}

fn divide(left: BigDecimal, right: &BigDecimal) -> BigDecimal {
    let preferred_scale = left.fractional_digit_count() - right.fractional_digit_count();
    let quotient = left / right;
    if quotient.digits() > 28 {
        return in_context(quotient);
    }
    // An exact division keeps the operands' preferred scale when it can represent the result.
    let exact = quotient.normalized();
    landing_context(exact.with_scale(exact.fractional_digit_count().max(preferred_scale)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(value: &str) -> Decimal {
        value.parse().unwrap()
    }

    #[test]
    fn foreign_currency_needs_a_positive_rate() {
        assert_eq!(resolve_fx("ZAR", None).unwrap(), Decimal::ONE);
        assert!(resolve_fx("USD", None).is_err());
        assert!(resolve_fx("USD", Some(d("0"))).is_err());
        assert_eq!(convert_bill_to_zar(d("10"), "USD", d("18.5")), d("185"));
        assert_eq!(convert_bill_to_zar(d("10"), "zar", d("18.5")), d("10"));
    }

    /// Expected values from `app/services/packing_sheet.py`.
    #[test]
    fn landed_cost_follows_factory_value() {
        let lines = [(d("2.0000"), d("100")), (d("3"), d("50.50"))];
        let costs = compute_landed_unit_costs(&lines, d("6330.25"), d("900"), d("99.99")).unwrap();
        let shown: Vec<String> = costs
            .into_iter()
            .map(|cost| {
                cost.with_scale_round(12, RoundingMode::HalfUp)
                    .to_plain_string()
            })
            .collect();
        assert_eq!(shown, EXPECTED_COSTS);
        assert!(compute_landed_unit_costs(&[(d("1"), d("0"))], d("1"), d("0"), d("0")).is_err());
    }

    const EXPECTED_COSTS: [&str; 2] = ["2085.416785206259", "1053.135476529161"];

    #[test]
    fn landed_cost_preserves_python_ties_at_storage_precision() {
        let cases: [(&str, &[_], &[_]); 2] = [
            (
                "5293916.47",
                &[("350", "0.0001"), ("199", "0.0017"), ("223", "0.0045")],
                &["384.5088", "6536.6488", "17302.8938"],
            ),
            (
                "77211.63",
                &[("72", "0.0007"), ("176", "0.0005")],
                &["390.5213", "278.9438"],
            ),
        ];
        for (total, lines, expected) in cases {
            let lines: Vec<_> = lines
                .iter()
                .map(|&(qty, amount)| (d(qty), d(amount)))
                .collect();
            let costs =
                compute_landed_unit_costs(&lines, d(total), Decimal::ZERO, Decimal::ZERO).unwrap();
            let shown: Vec<_> = costs
                .into_iter()
                .map(|cost| stored_unit_cost(&cost).unwrap().to_string())
                .collect();
            assert_eq!(shown, expected);
        }
    }
}
