//! Foreign amounts in rand, and what a purchase costs per unit once it has landed.

use rust_decimal::Decimal;

use super::error::{Error, Result};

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
) -> Result<Vec<Decimal>> {
    let total_zar = factory_zar + freight_zar + clearance_zar;
    let total_weight: Decimal = lines.iter().map(|(qty, amount)| qty * amount).sum();
    if total_weight <= Decimal::ZERO {
        // Python raises a ValueError here, which is a 500.
        return Err(Error::internal("Total line weight must be positive"));
    }
    Ok(lines
        .iter()
        .map(|(qty, amount)| qty * amount / total_weight * total_zar / qty)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::money::{HALF_UP, quantize};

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
            .map(|cost| quantize(cost, 12, HALF_UP).to_string())
            .collect();
        assert_eq!(shown, EXPECTED_COSTS);
        assert!(compute_landed_unit_costs(&[(d("1"), d("0"))], d("1"), d("0"), d("0")).is_err());
    }

    const EXPECTED_COSTS: [&str; 2] = ["2085.416785206259", "1053.135476529161"];
}
