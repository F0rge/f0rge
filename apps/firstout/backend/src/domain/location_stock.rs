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
    let (mut quantity, mut value) = (Decimal::ZERO, Decimal::ZERO);
    for (on_hand, unit_cost) in location_stocks {
        if let Some(unit_cost) = unit_cost.filter(|_| on_hand > Decimal::ZERO) {
            quantity += on_hand;
            value += on_hand * unit_cost;
        }
    }
    divide(value, quantity)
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
            sku_level_unit_cost(rows).unwrap().to_string()
        };
        let rows = [("4.2500", "85.2941"), ("4.0000", "33.3333")];
        assert_eq!(text(&rows), "60.10098484848484848484848485");
        assert_eq!(
            text(&[("2.0000", "10.0000"), ("2.0000", "30.0000")]),
            "20.0000"
        );
    }
}
