//! Stock quantities: exact `Decimal` inside, JSON numbers on the wire.

use rust_decimal::{Decimal, prelude::ToPrimitive};
use serde::{Serialize, Serializer};
use utoipa::{
    PartialSchema, ToSchema,
    openapi::{
        ObjectBuilder, RefOr,
        schema::{Schema, Type},
    },
};

use super::{
    error::{Error, Result},
    text::strip,
};

/// Python's `Quantity` and `QuantityTotal`: at most four decimal places, a JSON number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Quantity(pub Decimal);

impl Serialize for Quantity {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_f64(self.0.to_f64().unwrap_or_default())
    }
}

impl PartialSchema for Quantity {
    fn schema() -> RefOr<Schema> {
        ObjectBuilder::new().schema_type(Type::Number).into()
    }
}

impl ToSchema for Quantity {}

/// The most a `numeric(14, 4)` column holds before the decimal point: ten digits.
const WHOLE_LIMIT: Decimal = Decimal::from_parts(1_410_065_408, 2, 0, false, 0);

/// Refuses what a stock column cannot hold exactly, instead of rounding it. Trailing zeros
/// do not count.
pub fn exact_quantity(value: Decimal) -> Result<Decimal> {
    if value.normalize().scale() > 4 || value.abs() >= WHOLE_LIMIT {
        return Err(not_exact());
    }
    Ok(value)
}

/// `exact_quantity` of typed text, as imports need it.
pub fn parse_exact_quantity(text: &str) -> Result<Decimal> {
    let text = strip(text);
    Decimal::from_str_exact(text)
        .or_else(|_| Decimal::from_scientific(text))
        .map_err(|_| not_exact())
        .and_then(exact_quantity)
}

pub(super) fn not_exact() -> Error {
    Error::validation("Quantity must be finite with at most 4 decimal places and 10 integer digits")
}

/// Whole items available. A projection for sale lines: never write it back to stock.
pub fn whole_available_quantity(value: Decimal) -> i64 {
    // A total that does not fit is far beyond ten digits per row.
    value
        .max(Decimal::ZERO)
        .floor()
        .to_i64()
        .unwrap_or(i64::MAX)
}

/// Plain digits without trailing zeros, Python's `quantity_text`.
pub fn quantity_text(value: Decimal) -> String {
    value.normalize().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prints_without_trailing_zeros() {
        let text = |value: &str| quantity_text(value.parse().unwrap());
        assert_eq!(text("100.0000"), "100");
        assert_eq!(text("2.5000"), "2.5");
        assert_eq!(text("0.0000"), "0");
    }

    #[test]
    fn test_service_quantity_validation_never_rounds() {
        for value in ["0.12345", "NaN", "Infinity", "10000000000"] {
            let refused = parse_exact_quantity(value).unwrap_err().to_string();
            assert!(refused.starts_with("Quantity must be finite"), "{value}");
        }
        for value in ["9999999999.9999", "-9999999999.9999", "0.10000000", " 1e3 "] {
            assert!(parse_exact_quantity(value).is_ok(), "{value}");
        }
    }

    #[test]
    fn test_quantity_totals_accept_multiple_maximum_cells_and_keep_json_numbers() {
        let cell = parse_exact_quantity("9999999999.9999").unwrap();
        let total = cell + cell;
        assert_eq!(total, "19999999999.9998".parse().unwrap());
        let json = serde_json::to_string(&Quantity(total)).unwrap();
        assert_eq!(json.parse::<Decimal>().unwrap(), total);
    }

    #[test]
    fn whole_items_never_count_a_fraction_or_a_debt() {
        let whole = |value: &str| whole_available_quantity(value.parse().unwrap());
        assert_eq!(whole("2.9999"), 2);
        assert_eq!(whole("-1.5"), 0);
    }

    #[test]
    fn serialises_as_a_number() {
        let json = serde_json::to_string(&Quantity("2.5000".parse().unwrap())).unwrap();
        assert_eq!(json, "2.5");
    }
}
