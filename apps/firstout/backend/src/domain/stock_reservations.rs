//! Company-wide claims on units of a SKU, held by a till basket, a held sale or an invoice.
//!
//! What the company can still sell is the stock at active showrooms and warehouses less the
//! live reservations of everyone else. The server is the only authority on that number.

use std::collections::HashMap;

use blake2::{Blake2b, Digest, digest::consts::U8};
use rust_decimal::{Decimal, prelude::ToPrimitive};
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{locations::LocationType, time::UtcTimestamp};
use crate::text_enum;

text_enum! {
    pub enum HolderKind { Basket = "basket", HeldSale = "held_sale", Invoice = "invoice" }
}

/// The document that holds a reservation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Holder {
    pub kind: HolderKind,
    pub id: Uuid,
}

impl Holder {
    pub fn basket(id: Uuid) -> Self {
        Self {
            kind: HolderKind::Basket,
            id,
        }
    }

    pub fn held_sale(id: Uuid) -> Self {
        Self {
            kind: HolderKind::HeldSale,
            id,
        }
    }

    pub fn invoice(id: Uuid) -> Self {
        Self {
            kind: HolderKind::Invoice,
            id,
        }
    }
}

/// Locations the company sells from.
pub const SELLABLE_TYPES: [LocationType; 2] = [LocationType::Showroom, LocationType::Warehouse];

/// Live while `expires_at` is `None` or in the future.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StockReservation {
    pub id: Uuid,
    pub sku_id: Uuid,
    pub qty: i32,
    pub location_id: Uuid,
    pub expires_at: Option<UtcTimestamp>,
}

/// The soonest-freeing live reservation. Names the showroom, never the person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct BlockingReservation {
    pub location_id: Uuid,
    pub location_name: String,
    #[schema(value_type = String)]
    pub holder_kind: HolderKind,
    pub expires_at: Option<UtcTimestamp>,
}

/// What the till shows about units of a SKU others hold.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct TillReservation {
    pub sku_id: Uuid,
    pub reserved_by_others: i64,
    pub blocking: Option<BlockingReservation>,
}

/// Why units could not be reserved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StockUnavailable {
    pub sku_id: Uuid,
    /// Whole units, never below zero.
    pub available: i64,
    pub blocking: Option<BlockingReservation>,
}

/// Units nobody else claims, as a whole number to show: never below zero.
pub fn whole_available(available: Decimal) -> i64 {
    available.floor().to_i64().unwrap_or(i64::MAX).max(0)
}

/// The SKUs of which `wanted` holds more than `existing`, in the order their locks are taken.
pub fn raised(
    wanted: &HashMap<Uuid, i32>,
    existing: &HashMap<Uuid, StockReservation>,
) -> Vec<Uuid> {
    let held = |sku_id: &Uuid| existing.get(sku_id).map_or(0, |row| row.qty);
    let mut raised: Vec<Uuid> = wanted
        .iter()
        .filter(|(sku_id, qty)| **qty > held(sku_id))
        .map(|(sku_id, _)| *sku_id)
        .collect();
    raised.sort_unstable();
    raised
}

/// The advisory lock of one business's SKU. The Python computes the same number, and both
/// run during a release, so it must never change.
pub fn sku_lock_key(team_id: Uuid, sku_id: Uuid) -> i64 {
    let key = format!("stock-reservation:{team_id}:{sku_id}");
    i64::from_be_bytes(Blake2b::<U8>::digest(key).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Expected values from `app.crud.stock_reservation.sku_lock_key`.
    #[test]
    fn lock_keys_equal_the_pythons() {
        let key = |team: u128, sku: u128| sku_lock_key(Uuid::from_u128(team), Uuid::from_u128(sku));
        assert_eq!(key(1, 2), -6_216_183_933_846_634_229);
        assert_eq!(key(1, 3), 4_698_644_035_283_693_687);
        assert_eq!(key(u128::MAX, 0), 3_244_491_712_579_905_331);
    }

    #[test]
    fn only_raised_quantities_need_a_lock_and_in_order() {
        let [a, b, c, d] = [4, 3, 2, 1].map(Uuid::from_u128);
        let held = |sku_id, qty| {
            let row = StockReservation {
                id: sku_id,
                sku_id,
                qty,
                location_id: sku_id,
                expires_at: None,
            };
            (sku_id, row)
        };
        let existing = HashMap::from([held(a, 1), held(b, 2), held(c, 3)]);
        let wanted = HashMap::from([(a, 2), (b, 2), (c, 1), (d, 1)]);
        assert_eq!(raised(&wanted, &existing), [d, a]);
    }

    #[test]
    fn whole_units_never_count_a_fraction_or_a_debt() {
        let whole = |value: &str| whole_available(value.parse().unwrap());
        assert_eq!((whole("2.75"), whole("-0.5"), whole("-3")), (2, 0, 0));
    }
}
