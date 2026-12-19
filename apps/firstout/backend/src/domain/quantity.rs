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

/// Python's `Quantity` and `QuantityTotal`: at most four decimal places, a JSON number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Quantity(pub Decimal);

impl Serialize for Quantity {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_f64(self.0.to_f64().unwrap_or_default())
    }
}

impl PartialSchema for Quantity {
    fn schema() -> RefOr<Schema> {
        ObjectBuilder::new().schema_type(Type::Number).into()
    }
}

impl ToSchema for Quantity {}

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
    fn serialises_as_a_number() {
        let json = serde_json::to_string(&Quantity("2.5000".parse().unwrap())).unwrap();
        assert_eq!(json, "2.5");
    }
}
