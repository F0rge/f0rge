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

/// Apply the Python Decimal context to each foreign multiplication. Rand amounts
/// retain their supplied precision until the next calculation.
pub(crate) fn convert_landing_amount_to_zar(
    amount: BigDecimal,
    currency: &str,
    fx_to_zar: &BigDecimal,
) -> BigDecimal {
    if currency.eq_ignore_ascii_case("ZAR") {
        amount
    } else {
        landing_context(amount * fx_to_zar)
    }
}

fn exact_line_weight((qty, amount): (Decimal, Decimal)) -> BigDecimal {
    wide_decimal(qty) * wide_decimal(amount)
}

/// Sum the factory weights before either approval or allocation applies FX or a context.
pub(crate) fn exact_factory_subtotal(
    lines: impl Iterator<Item = (Decimal, Decimal)>,
) -> BigDecimal {
    lines
        .map(exact_line_weight)
        .fold(BigDecimal::from(0), |sum, weight| sum + weight)
}

/// Both approval operands use the factory currency and the validated positive rate.
pub(crate) fn landing_approval_total_zar(
    line_subtotal: &BigDecimal,
    factory_bill: &BigDecimal,
    currency: &str,
    fx_to_zar: &BigDecimal,
) -> BigDecimal {
    let greater = std::cmp::max(line_subtotal, factory_bill);
    if currency.eq_ignore_ascii_case("ZAR") {
        greater.clone()
    } else {
        greater * fx_to_zar
    }
}

/// Spread the converted bills by factory value, retaining precision for positivity and storage.
/// Apply the allocation context once to the exact subtotal, independent of line order.
pub(crate) fn compute_landed_unit_costs(
    lines: &[(Decimal, Decimal)],
    [factory, freight, clearance]: [BigDecimal; 3],
    exact_subtotal: BigDecimal,
) -> Result<Vec<BigDecimal>> {
    let total_weight = landing_context(exact_subtotal);
    let total_zar = landing_context(landing_context(factory + freight) + clearance);
    if total_weight <= 0 {
        // Python raises a ValueError here, which is a 500.
        return Err(Error::internal("Total line weight must be positive"));
    }
    lines
        .iter()
        .copied()
        .map(|line| {
            let (qty, _) = line;
            if qty.is_zero() {
                return Err(Error::internal(
                    "Cannot allocate landed cost over zero units",
                ));
            }
            let weight = landing_context(exact_line_weight(line));
            let share = divide(weight, &total_weight);
            let line_zar = landing_context(share * &total_zar);
            Ok(divide(line_zar, &wide_decimal(qty)))
        })
        .collect()
}

fn landing_storage_projection(amount: &BigDecimal) -> BigDecimal {
    amount.with_scale_round(4, RoundingMode::HalfUp)
}

/// Match PostgreSQL numeric(18, 4) without first rounding to rust_decimal's fractional limit.
pub fn stored_unit_cost(amount: &BigDecimal) -> Result<Decimal> {
    let rounded = landing_storage_projection(amount).to_plain_string();
    Decimal::from_str_exact(&rounded).map_err(Error::internal)
}

/// Check the landing bill's NUMERIC(18, 4) and positive-amount constraint
/// before allocating any attachment keys. The write still binds the original amount.
pub(crate) fn validate_landing_bill_storage(amount: &BigDecimal) -> Result<()> {
    const WHOLE_LIMIT: i64 = 100_000_000_000_000;
    let stored = landing_storage_projection(amount);
    if stored <= 0 || stored >= WHOLE_LIMIT {
        return Err(Error::internal(
            "Landing bill amount cannot be stored as a positive NUMERIC(18, 4)",
        ));
    }
    Ok(())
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

    fn allocate(lines: &[(Decimal, Decimal)], bills: [Decimal; 3]) -> Result<Vec<BigDecimal>> {
        compute_landed_unit_costs(
            lines,
            bills.map(wide_decimal),
            exact_factory_subtotal(lines.iter().copied()),
        )
    }

    /// Expected values from `app/services/packing_sheet.py`.
    #[test]
    fn landed_cost_follows_factory_value() {
        let lines = [(d("2.0000"), d("100")), (d("3"), d("50.50"))];
        let costs = allocate(&lines, [d("6330.25"), d("900"), d("99.99")]).unwrap();
        let shown: Vec<String> = costs
            .into_iter()
            .map(|cost| {
                cost.with_scale_round(12, RoundingMode::HalfUp)
                    .to_plain_string()
            })
            .collect();
        assert_eq!(shown, EXPECTED_COSTS);
        assert!(allocate(&[(d("1"), d("0"))], [d("1"), d("0"), d("0")]).is_err());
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
            let costs = allocate(&lines, [d(total), Decimal::ZERO, Decimal::ZERO]).unwrap();
            let shown: Vec<_> = costs
                .into_iter()
                .map(|cost| stored_unit_cost(&cost).unwrap().to_string())
                .collect();
            assert_eq!(shown, expected);
        }
    }
}
