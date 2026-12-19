//! Stock going on and off the shelf: quantities, what they cost, and from which bins.

use rust_decimal::Decimal;
use uuid::Uuid;

use super::{
    cost_audit::{OrderLine, UnitCostAuditSource},
    error::{Error, Result},
    money::cents,
};

/// Stock at one unit cost: what a movement took off the shelf, or a held line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StockCost {
    pub qty: Decimal,
    /// `None` when the location's cost was unknown.
    pub unit_cost_zar: Option<Decimal>,
}

impl StockCost {
    /// Cost of goods, rounded once, half up to the cent. A hold, its release, its completion
    /// and a later return so book the same number for the same stock.
    pub fn total_zar(&self) -> Result<Decimal> {
        self.unit_cost_zar
            .map(|unit_cost| cents(unit_cost * self.qty))
            .ok_or_else(|| Error::validation("unit cost required"))
    }
}

/// Whose stock moves, and where.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub sku_id: Uuid,
    pub location_id: Uuid,
    /// `None` puts stock in the default bin, and takes it from the default bin first and
    /// then from the others in the order of their codes.
    pub bin_id: Option<Uuid>,
}

impl Place {
    pub fn new(sku_id: Uuid, location_id: Uuid) -> Self {
        Self {
            sku_id,
            location_id,
            bin_id: None,
        }
    }

    pub fn in_bin(mut self, bin_id: Option<Uuid>) -> Self {
        self.bin_id = bin_id;
        self
    }
}

/// Who moved stock and why: what the SKU's cost history will say.
#[derive(Debug, Clone, Copy)]
pub struct Reason<'a> {
    /// `None` (system seeding) writes no cost history.
    pub user_id: Option<Uuid>,
    pub source: UnitCostAuditSource,
    pub note: &'a str,
    pub order_line: Option<OrderLine>,
    pub audited: bool,
}

impl<'a> Reason<'a> {
    pub fn new(
        user_id: impl Into<Option<Uuid>>,
        source: UnitCostAuditSource,
        note: &'a str,
    ) -> Self {
        Self {
            user_id: user_id.into(),
            source,
            note,
            order_line: None,
            audited: true,
        }
    }

    /// Python's `po_id` and `po_line_id`.
    pub fn for_order_line(mut self, line: OrderLine) -> Self {
        self.order_line = Some(line);
        self
    }

    /// Python's `record_audit=False`.
    pub fn unaudited(mut self) -> Self {
        self.audited = false;
        self
    }
}

/// The location's average unit cost after `qty` at `unit_cost` joined what was there.
///
/// A known receipt cannot establish the cost of existing unknown stock: only an explicit
/// cost correction can. Not rounded; the column keeps four decimals.
pub fn blended_cost(
    (on_hand, cost): (Decimal, Option<Decimal>),
    (qty, unit_cost): (Decimal, Option<Decimal>),
    new_on_hand: Decimal,
) -> Option<Decimal> {
    if on_hand.is_zero() {
        return unit_cost;
    }
    cost.zip(unit_cost)
        .map(|(cost, unit_cost)| (on_hand * cost + qty * unit_cost) / new_on_hand)
}

/// How much of a SKU one bin holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BinStock {
    pub id: Uuid,
    pub bin_id: Uuid,
    pub on_hand: Decimal,
}

pub fn insufficient() -> Error {
    Error::conflict("Insufficient on-hand quantity")
}

/// Takes `qty` from the bins in their order. Returns the bins it took from, as they are after.
pub fn take_from_bins(bins: &[BinStock], qty: Decimal) -> Result<Vec<BinStock>> {
    if bins.iter().map(|bin| bin.on_hand).sum::<Decimal>() < qty {
        return Err(insufficient());
    }
    let mut remaining = qty;
    let mut changed = Vec::new();
    for bin in bins {
        if remaining.is_zero() {
            break;
        }
        let taken = bin.on_hand.min(remaining);
        remaining -= taken;
        changed.push(BinStock {
            on_hand: bin.on_hand - taken,
            ..*bin
        });
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(value: &str) -> Decimal {
        value.parse().unwrap()
    }

    #[test]
    fn test_unknown_incoming_cost_marks_known_existing_balance_unknown() {
        let on_shelf = (d("3"), Some(d("40")));
        assert_eq!(blended_cost(on_shelf, (d("1"), None), d("4")), None);
    }

    #[test]
    fn the_average_is_weighted_by_quantity() {
        let known = (d("2.0000"), Some(d("100.0000")));
        let received = (d("8"), Some(d("200")));
        assert_eq!(blended_cost(known, received, d("10")), Some(d("180")));
        let unknown = (d("3"), None);
        assert_eq!(blended_cost(unknown, received, d("11")), None);
        let empty = (d("0.0000"), Some(d("999")));
        assert_eq!(blended_cost(empty, received, d("8")), Some(d("200")));
        assert_eq!(blended_cost(empty, (d("8"), None), d("8")), None);
    }

    #[test]
    fn cost_of_goods_rounds_once_half_up() {
        let cost = |qty: &str, unit_cost: Option<&str>| StockCost {
            qty: d(qty),
            unit_cost_zar: unit_cost.map(d),
        };
        let total = cost("1", Some("10.0050")).total_zar().unwrap();
        assert_eq!(total.to_string(), "10.01");
        assert_eq!(cost("0.5", Some("0.01")).total_zar().unwrap(), d("0.01"));
        let unknown = cost("1", None).total_zar().unwrap_err();
        assert_eq!(unknown.to_string(), "unit cost required");
    }

    #[test]
    fn bins_empty_one_after_the_other() {
        let bin = |number: u128, on_hand: &str| BinStock {
            id: Uuid::from_u128(number),
            bin_id: Uuid::from_u128(number),
            on_hand: d(on_hand),
        };
        let bins = [bin(1, "2"), bin(2, "3"), bin(3, "5")];
        let left = take_from_bins(&bins, d("4.5")).unwrap();
        assert_eq!(left, [bin(1, "0"), bin(2, "0.5")]);
        assert_eq!(take_from_bins(&bins, d("2")).unwrap(), [bin(1, "0")]);
        let refused = take_from_bins(&bins, d("10.0001")).unwrap_err();
        assert_eq!(refused.to_string(), "Insufficient on-hand quantity");
    }
}
