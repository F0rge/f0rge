//! A warning when a unit price looks like a placeholder or is below cost. It changes no price
//! and stops no document, and gives cost figures only to who may see them.

use rust_decimal::Decimal;

use super::{money::cents, pricing::two_decimals, vat::ex_to_inc};

/// Cin7's placeholder: R1.00 excluding VAT, or R1.00 including VAT stored as R0.87.
const PLACEHOLDER_UNIT_EX_VAT: Decimal = Decimal::ONE;

pub const RESTRICTED_SUSPECT_PRICE_WARNING: &str =
    "Price looks wrong (R1 or below cost) – check with the owner";

/// Compares in cents. No known cost is not below cost.
pub fn is_below_average_cost(unit_ex_vat: Decimal, average_cost: Option<Decimal>) -> bool {
    average_cost.is_some_and(|cost| cents(unit_ex_vat) < cents(cost))
}

/// For a catalogue price: a blank or zero one is missing, not below cost.
pub fn tier_price_below_cost(amount: Option<Decimal>, average_cost: Option<Decimal>) -> bool {
    super::pricing::positive(amount)
        .is_some_and(|amount| is_below_average_cost(amount, average_cost))
}

/// `reveal_cost` is `stock.cost.view`. `inclusive_vat_rate` is the document's rate for a
/// customer who sees prices including VAT; it changes the words only.
pub fn suspect_unit_price_warning(
    unit_ex_vat: Decimal,
    average_cost: Option<Decimal>,
    reveal_cost: bool,
    inclusive_vat_rate: Option<Decimal>,
) -> Option<String> {
    let unit = cents(unit_ex_vat);
    let placeholder = unit <= PLACEHOLDER_UNIT_EX_VAT;
    let cost = average_cost.map(cents).filter(|cost| unit < *cost);
    if !placeholder && cost.is_none() {
        return None;
    }
    if !reveal_cost {
        return Some(RESTRICTED_SUSPECT_PRICE_WARNING.into());
    }
    let excluding = two_decimals(unit);
    let shown = match inclusive_vat_rate {
        Some(rate) => {
            let including = two_decimals(ex_to_inc(unit, rate));
            format!("R{including} incl. VAT (R{excluding} excl.)")
        }
        None => format!("R{excluding} excl. VAT"),
    };
    Some(match cost.map(two_decimals) {
        Some(cost) if placeholder => format!(
            "Unit price {shown} is R1.00 excl. VAT or below and below average cost R{cost} excl. VAT."
        ),
        Some(cost) => format!("Unit price {shown} is below average cost R{cost} excl. VAT."),
        None => format!("Unit price {shown} is R1.00 excl. VAT or below. Check this price."),
    })
}

/// The warning for a line of a sale.
///
/// Who sees costs is warned on the unit after the discount. Everyone else on the unit before
/// it: a discount they may give must not let them find out the cost. No discount given is a
/// line from before discounts were kept, whose unit is already net.
pub fn suspect_line_warning(
    unit_ex_vat: Decimal,
    discount_percent: Option<Decimal>,
    average_cost: Option<Decimal>,
    reveal_cost: bool,
    inclusive_vat_rate: Option<Decimal>,
) -> Option<String> {
    let unit = match discount_percent {
        Some(discount) if reveal_cost && !discount.is_zero() => {
            cents(unit_ex_vat * (Decimal::ONE_HUNDRED - discount) / Decimal::ONE_HUNDRED)
        }
        _ => unit_ex_vat,
    };
    suspect_unit_price_warning(unit, average_cost, reveal_cost, inclusive_vat_rate)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(value: &str) -> Decimal {
        value.parse().unwrap()
    }

    #[test]
    fn test_placeholder_and_below_cost_thresholds() {
        let shown = |unit: &str, cost: Option<&str>, rate: Option<&str>| {
            suspect_unit_price_warning(d(unit), cost.map(d), true, rate.map(d))
        };
        let expect = |text: &str| Some(text.to_owned());
        assert_eq!(
            shown("1.00", None, None),
            expect("Unit price R1.00 excl. VAT is R1.00 excl. VAT or below. Check this price.")
        );
        assert_eq!(
            shown("0.87", None, Some("0.15")),
            expect(
                "Unit price R1.00 incl. VAT (R0.87 excl.) is R1.00 excl. VAT or below. Check this price."
            )
        );
        let at_cost = shown("1.00", Some("1.00"), None).unwrap();
        assert!(!at_cost.contains("below average cost"));
        assert_eq!(
            shown("400.00", Some("1500.00"), None),
            expect("Unit price R400.00 excl. VAT is below average cost R1500.00 excl. VAT.")
        );
        assert_eq!(
            shown("400.00", Some("1500.00"), Some("0.15")),
            expect(
                "Unit price R460.00 incl. VAT (R400.00 excl.) is below average cost R1500.00 excl. VAT."
            )
        );
        assert_eq!(shown("800.00", Some("400.00"), None), None);
        assert_eq!(shown("1.01", Some("0.50"), None), None);

        let hidden =
            suspect_unit_price_warning(d("400.00"), Some(d("1500.00")), false, Some(d("0.15")))
                .unwrap();
        assert_eq!(hidden, RESTRICTED_SUSPECT_PRICE_WARNING);
        for figure in ["1500", "400", "460"] {
            assert!(!hidden.contains(figure));
        }
    }

    /// Only who sees costs is warned about what a discount does to the unit.
    #[test]
    fn a_discount_never_reveals_the_cost() {
        let warning = |sees_cost| {
            suspect_line_warning(d("100"), Some(d("50")), Some(d("60")), sees_cost, None)
        };
        assert!(warning(true).unwrap().contains("R50.00 excl. VAT is below"));
        assert_eq!(warning(false), None);
    }
}
