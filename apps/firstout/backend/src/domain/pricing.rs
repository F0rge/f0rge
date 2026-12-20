//! Which catalogue price a customer pays, and how a document words it.

use rust_decimal::Decimal;

use super::{
    customers::{Customer, PriceClassification},
    error::{Error, Result},
    skus::Sku,
    text::{is_space, strip},
    text_enum::TextEnum,
    vat::ex_to_inc,
};

/// Whether Cin7 made this list: `Cin7 Tier N` and the four named classification lists.
///
/// These never override the customer's classification: `Cin7 Tier 4` stored prices including
/// VAT as excluding. Only the name counts.
pub fn is_cin7_generated_price_list(name: &str) -> bool {
    let Some(kind) = strip(name).strip_prefix("Cin7 ") else {
        return false;
    };
    if let Some(tier) = kind.strip_prefix("Tier ") {
        return !tier.starts_with('0')
            && !tier.is_empty()
            && tier.chars().all(|ch| ch.is_ascii_digit());
    }
    ["Stockist", "Wholesale", "Decorator", "Retail"].contains(&kind)
}

/// A walk-in without a customer record pays Retail.
pub fn classification_of(customer: Option<&Customer>) -> PriceClassification {
    customer.map_or(PriceClassification::Retail, |customer| {
        customer.price_classification
    })
}

pub fn shows_prices_including_vat(customer: Option<&Customer>) -> bool {
    classification_of(customer) == PriceClassification::Retail
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedUnitPrice {
    /// As stored: up to four decimals. Round to cents before charging it.
    pub unit_ex_vat: Decimal,
    pub warning: Option<String>,
    /// `price_list`, `stockist`, `wholesale`, `decorator`, `retail` or `retail_fallback`.
    pub source: &'static str,
}

/// The classification's catalogue price, else Retail with a warning.
///
/// To preview prices that are not saved, pass a copy of the SKU that has them.
pub fn resolve_classification_price(
    sku: &Sku,
    classification: PriceClassification,
) -> Result<ResolvedUnitPrice> {
    let (tier, source) = match classification {
        PriceClassification::Stockist => (sku.stockist_ex_vat, "stockist"),
        PriceClassification::Wholesale => (sku.wholesale_ex_vat, "wholesale"),
        PriceClassification::Decorator => (sku.decorator_ex_vat, "decorator"),
        PriceClassification::Retail => (sku.retail_ex_vat, "retail"),
    };
    if let Some(unit_ex_vat) = positive(tier) {
        return Ok(ResolvedUnitPrice {
            unit_ex_vat,
            warning: None,
            source,
        });
    }
    let our_ref = &sku.our_ref;
    match positive(sku.retail_ex_vat) {
        Some(unit_ex_vat) => Ok(ResolvedUnitPrice {
            unit_ex_vat,
            warning: Some(retail_fallback(classification, our_ref)),
            source: "retail_fallback",
        }),
        None => Err(Error::validation(format!(
            "SKU {our_ref} has no retail price"
        ))),
    }
}

/// A blank or zero price is a missing one.
pub fn positive(amount: Option<Decimal>) -> Option<Decimal> {
    amount.filter(|amount| *amount > Decimal::ZERO)
}

const LIST_PREFIX: &str = "No price in ";
const MISSING_PRICE: &str = " price is missing for ";
const RETAIL_SUFFIX: &str = "; using Retail price";

fn retail_fallback(tier: PriceClassification, reference: &str) -> String {
    format!("{tier}{MISSING_PRICE}{reference}{RETAIL_SUFFIX}")
}

/// For staff only: it names an internal list.
pub fn price_list_missing_note(list_name: &str, our_ref: &str) -> String {
    format!("{LIST_PREFIX}{list_name} for {our_ref}.")
}

fn fallback_parts(text: &str) -> Option<(PriceClassification, &str)> {
    PriceClassification::ALL.iter().find_map(|&tier| {
        let sku = text
            .strip_prefix(tier.as_str())?
            .strip_prefix(MISSING_PRICE)?;
        (tier != PriceClassification::Retail).then_some((tier, sku))
    })
}

/// A staff note and a fallback normally repeat the original reference. A
/// renamed SKU must not turn a clause inside that reference into a new tier.
/// Only reconstruct text from the independently supplied public reference.
pub fn customer_price_warning(warning: &str, public_reference: Option<&str>) -> Option<String> {
    let reference = public_reference.filter(|s| !strip(s).is_empty())?;
    let warning = strip(warning).strip_suffix(RETAIL_SUFFIX)?;
    let Some(combined) = warning.strip_prefix(LIST_PREFIX) else {
        let (tier, original) = fallback_parts(warning)?;
        return (original == reference).then(|| retail_fallback(tier, reference));
    };

    let mut matched = None;
    let mut abbreviated = None;
    for (at, _) in combined.match_indices(". ") {
        let note = &combined[..at];
        let tail = &combined[at + 2..];
        let Some((tier, original)) = fallback_parts(tail) else {
            continue;
        };
        if note
            .strip_suffix(original)
            .is_some_and(|s| s.ends_with(" for "))
        {
            // Conflicting complete pairs are unsafe even if one looks current.
            if original != reference || matched.is_some() {
                return None;
            }
            matched = Some(tier);
        } else if original == reference
            && let Some((_, sku)) = note.rsplit_once(" for ")
            && let Some(suffix) = sku
                .strip_prefix(reference)
                .and_then(|s| s.strip_prefix('.'))
            && !suffix.is_empty()
            && !sku.contains(is_space)
        {
            // Legacy dotted references can be abbreviated in the public clause.
            abbreviated = Some(tier);
        }
    }
    matched
        .or(abbreviated)
        .map(|tier| retail_fallback(tier, reference))
}

/// `vat_rate` is the rate the document stores. The column's header names the basis.
pub fn format_pdf_unit(unit_ex_vat: Decimal, including_vat: bool, vat_rate: Decimal) -> String {
    let unit = if including_vat {
        ex_to_inc(unit_ex_vat, vat_rate)
    } else {
        unit_ex_vat
    };
    two_decimals(unit)
}

/// Nothing for no discount, and for a line from before discounts were kept.
pub fn format_pdf_discount(discount_percent: Option<Decimal>) -> Option<String> {
    let discount = discount_percent.filter(|discount| !discount.is_zero())?;
    Some(format!("{}%", two_decimals(discount)))
}

pub fn pdf_unit_header(including_vat: bool) -> &'static str {
    if including_vat {
        "Unit incl. VAT"
    } else {
        "Unit excl. VAT"
    }
}

pub fn pdf_unit_basis_note(including_vat: bool) -> &'static str {
    if including_vat {
        "Unit prices incl. VAT"
    } else {
        "Unit prices excl. VAT. VAT is added to the total."
    }
}

/// Python's `f"{value:.2f}"`, which rounds half to even.
pub fn two_decimals(value: Decimal) -> String {
    super::money::quantize(value, 2, super::money::HALF_EVEN).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_verified_retail_fallback_can_follow_a_staff_note() {
        let shown = |text: &str| customer_price_warning(text, Some("A-1"));
        let malformed = price_list_missing_note(
            "Rates for tier. Wholesale price is missing for Internal",
            "A-1; using Retail price",
        );
        assert_eq!(shown(malformed.strip_suffix('.').unwrap()), None);
        assert_eq!(
            shown(
                "No price in Private for A-1. Wholesale price is missing for Private for A-1; using Retail price"
            ),
            None
        );
    }

    #[test]
    fn ambiguous_staff_text_cannot_supply_a_public_reference() {
        let ambiguous = "No price in Rates for Internal for A-1. Wholesale price is missing for Internal for A-1; using Retail price";
        // The same bytes can be either a damaged staff note or a valid fallback.
        for reference in [None, Some("A-1; using Retail price"), Some("RENAMED")] {
            assert_eq!(customer_price_warning(ambiguous, reference), None);
        }
        let public = "Wholesale price is missing for Internal for A-1; using Retail price";
        assert_eq!(
            customer_price_warning(ambiguous, Some("Internal for A-1")),
            Some(public.to_owned())
        );
        assert_eq!(customer_price_warning(public, None), None);
        assert_eq!(customer_price_warning(public, Some("OTHER")), None);
    }

    #[test]
    fn references_with_warning_text_keep_their_whole_classification() {
        for reference in [
            "A price is missing for B",
            "A. Decorator price is missing for B",
            "A for B",
            "B.5. Decorator price is missing for B",
            "A. Stockist price is missing for B; using Retail price",
        ] {
            let note = price_list_missing_note("Rates for tier. Internal", reference);
            let public = format!("Wholesale price is missing for {reference}; using Retail price");
            assert_eq!(
                customer_price_warning(&format!("{note} {public}"), Some(reference)),
                Some(public)
            );
        }
    }

    #[test]
    fn renaming_a_sku_cannot_change_the_historical_tier() {
        for (original, renamed) in [
            ("OLD. Decorator price is missing for NEW", "NEW"),
            ("B.5. Decorator price is missing for B", "B"),
            ("OLD. Stockist price is missing for NEW", "NEW"),
        ] {
            let note = price_list_missing_note("Rates. Internal", original);
            let public = retail_fallback(PriceClassification::Wholesale, original);
            let saved = format!("{note} {public}");
            assert_eq!(customer_price_warning(&saved, Some(original)), Some(public));
            assert_eq!(customer_price_warning(&saved, Some(renamed)), None);
        }
    }

    #[test]
    fn staff_list_names_cannot_supply_customer_text() {
        let shown = |text: &str| customer_price_warning(text, Some("A-1"));
        let list = "Rates for tier. Internal";
        assert_eq!(shown(&price_list_missing_note(list, "A-1")), None);
        assert_eq!(shown("No price in Private list"), None);
        assert_eq!(shown("No price in Private list for A-1. Staff only"), None);
        assert_eq!(
            shown(
                "No price in Private list for A-1. Secret price is missing for A-1; using Retail price"
            ),
            None
        );
        for separator in [' ', '\n', '\u{1c}', '\u{1d}', '\u{1e}', '\u{1f}'] {
            let reference = format!("A{separator}1");
            let shown = |text: &str| customer_price_warning(text, Some(&reference));
            let note = price_list_missing_note(list, &reference);
            assert_eq!(shown(&note), None);
            assert_eq!(shown(&format!("  {note}  ")), None);
            for tier in ["Stockist", "Wholesale", "Decorator"] {
                let fallback =
                    format!("{tier} price is missing for {reference}; using Retail price");
                assert_eq!(shown(&format!("{note} {fallback}")), Some(fallback));
            }
        }
    }

    #[test]
    fn test_cin7_generated_list_names_do_not_count_as_overrides() {
        for name in [
            "Cin7 Stockist",
            "Cin7 Wholesale",
            "Cin7 Decorator",
            "Cin7 Retail",
        ] {
            assert!(is_cin7_generated_price_list(name), "{name}");
        }
        for tier in 1..11 {
            assert!(is_cin7_generated_price_list(&format!("Cin7 Tier {tier}")));
        }
        assert!(is_cin7_generated_price_list("  Cin7 Tier 4  "));
        // Python also asks about None; here a list always has a name.
        for name in ["Decorator", "Cin7", "Cin7 Tier", "", "Cin7 Tier 0"] {
            assert!(!is_cin7_generated_price_list(name), "{name}");
        }
    }

    /// Expected values from Python's `customer_price_warning`.
    #[test]
    fn customers_never_see_the_name_of_a_price_list() {
        let shown = |text: &str| customer_price_warning(text, Some("A-1"));
        let fallback = "Wholesale price is missing for A-1; using Retail price";
        let note = price_list_missing_note("Gold for friends", "A-1.5");
        assert_eq!(shown(&format!("{note} {fallback}")), Some(fallback.into()));
        assert_eq!(shown(&note), None);
        assert_eq!(shown("No price in Sale for for A-1."), None);
        assert_eq!(shown(fallback), Some(fallback.into()));
        assert_eq!(shown("  "), None);
    }
}
