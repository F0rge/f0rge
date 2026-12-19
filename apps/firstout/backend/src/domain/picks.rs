use std::collections::BTreeMap;

use rust_decimal::Decimal;
use uuid::Uuid;

use super::locations::Location;

type StockKey = (Uuid, Uuid);
pub type OnHand = BTreeMap<StockKey, Decimal>;

pub struct Allocation {
    pub sku_id: Uuid,
    pub qty_needed: i32,
    pub allocations: Vec<(Uuid, i32)>,
}

impl Allocation {
    pub fn allocated(&self) -> i32 {
        self.allocations.iter().map(|(_, qty)| qty).sum()
    }
}

pub fn allocate(
    _: &[(Uuid, i32)],
    _: &[Location],
    _: &OnHand,
    _: bool,
    _: &[Uuid],
) -> Vec<Allocation> {
    todo!("port the pick allocator")
}

pub fn allocations_need_confirm(_: &[Allocation], _: &[Location], _: &OnHand) -> bool {
    todo!("port the allocation confirmation rule")
}

#[cfg(test)]
#[path = "picks_allocator_tests.rs"]
mod tests;
