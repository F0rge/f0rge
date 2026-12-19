use std::collections::{BTreeMap, BTreeSet};

use rust_decimal::Decimal;
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::text_enum;

use super::{
    locations::{Location, LocationType},
    quantity::{Quantity, whole_available_quantity},
    sale_kit_stock::KitPick,
    time::Timestamp,
};

text_enum! {
    pub enum PickSourceType {
        Invoice = "invoice",
        Layby = "layby",
        Till = "till",
        SalesOrder = "sales_order",
    }
}

text_enum! {
    pub enum PickStatus {
        Draft = "draft",
        Confirmed = "confirmed",
        Picking = "picking",
        Staged = "staged",
        Cancelled = "cancelled",
    }
}

pub const COMMITMENT_STATUSES: &[PickStatus] = &[
    PickStatus::Confirmed,
    PickStatus::Picking,
    PickStatus::Staged,
];

pub struct PickOrigin {
    pub source_type: PickSourceType,
    pub source_id: Option<Uuid>,
    pub kit_sku_id: Option<Uuid>,
    pub kit_qty: Option<i32>,
    pub customer_id: Option<Uuid>,
    pub invoice_id: Option<Uuid>,
    pub sales_order_line_id: Option<Uuid>,
    pub needs: Vec<(Uuid, i32)>,
}

pub struct PickRecord {
    pub pick: KitPick,
    pub source_type: PickSourceType,
    pub source_id: Option<Uuid>,
    pub status: PickStatus,
    pub customer_id: Option<Uuid>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl PickRecord {
    pub fn is_invoice_reserved(&self) -> bool {
        self.source_type == PickSourceType::Till
            && self.pick.invoice_id.is_some()
            && self.pick.kit_sku_id.is_none()
    }
}

#[derive(Serialize, ToSchema)]
pub struct PickAllocationResponse {
    pub location_id: Uuid,
    pub location_name: String,
    pub qty: i32,
    pub on_hand: Quantity,
}

#[derive(Serialize, ToSchema)]
pub struct PickLineResponse {
    pub sku_id: Uuid,
    pub sku_our_ref: String,
    pub sku_name: String,
    pub qty_needed: i32,
    pub qty_allocated: i32,
    pub qty_short: i32,
    pub allocations: Vec<PickAllocationResponse>,
}

#[derive(Serialize, ToSchema)]
pub struct DefaultAllocation {
    pub location_id: Uuid,
    pub location_name: String,
    pub qty: i32,
}

#[derive(Serialize, ToSchema)]
pub struct DefaultLineAllocations {
    pub sku_id: Uuid,
    pub allocations: Vec<DefaultAllocation>,
}

#[derive(Serialize, ToSchema)]
pub struct PickDefaultAllocationsResponse {
    pub lines: Vec<DefaultLineAllocations>,
}

#[derive(Serialize, ToSchema)]
pub struct PickPreviewResponse {
    pub kit_sku_id: Uuid,
    pub kit_qty: i32,
    pub needs_confirm: bool,
    pub lines: Vec<PickLineResponse>,
    pub has_short_line: bool,
}

#[derive(Serialize, ToSchema)]
pub struct PickResponse {
    pub id: Uuid,
    pub number: String,
    pub source_type: PickSourceType,
    pub source_id: Option<Uuid>,
    pub kit_sku_id: Option<Uuid>,
    pub kit_sku_our_ref: Option<String>,
    pub kit_sku_name: Option<String>,
    pub kit_qty: Option<i32>,
    pub sales_order_line_id: Option<Uuid>,
    pub status: PickStatus,
    pub staging_location_id: Option<Uuid>,
    pub customer_id: Option<Uuid>,
    pub customer_name: Option<String>,
    pub invoice_id: Option<Uuid>,
    pub needs_confirm: bool,
    pub lines: Vec<PickLineResponse>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub pick_number: String,
    pub sku_id: String,
    pub sku_our_ref: String,
    pub sku_name: String,
    pub qty: i32,
    pub listed_allocations_short: bool,
    pub is_till_commitment: bool,
}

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

pub fn walk_order<'a>(
    locations: &'a [Location],
    prefer: bool,
    priority: &[Uuid],
) -> Vec<&'a Location> {
    let active = locations.iter().filter(|location| !location.is_archived);
    let mut ordered = if priority.is_empty() {
        let mut ordered = active.collect::<Vec<_>>();
        ordered.sort_by_key(|location| {
            (
                location.kind != LocationType::Warehouse,
                location.name.to_lowercase(),
            )
        });
        ordered
    } else {
        let by_id = active
            .map(|location| (location.id, location))
            .collect::<BTreeMap<_, _>>();
        priority
            .iter()
            .filter_map(|id| by_id.get(id).copied())
            .collect()
    };
    if prefer {
        ordered.sort_by_key(|location| location.kind != LocationType::Warehouse);
    }
    ordered
}

pub fn allocate(
    needs: &[(Uuid, i32)],
    locations: &[Location],
    on_hand: &OnHand,
    prefer: bool,
    priority: &[Uuid],
) -> Vec<Allocation> {
    let ordered = walk_order(locations, prefer, priority);
    let mut remaining = on_hand.clone();
    needs
        .iter()
        .map(|&(sku_id, qty_needed)| {
            let mut left = qty_needed;
            let mut allocations = Vec::new();
            for location in &ordered {
                let available = remaining.entry((sku_id, location.id)).or_default();
                let take = whole_available_quantity(*available).min(i64::from(left)) as i32;
                if take > 0 {
                    allocations.push((location.id, take));
                    *available -= Decimal::from(take);
                    left -= take;
                }
                if left == 0 {
                    break;
                }
            }
            Allocation {
                sku_id,
                qty_needed,
                allocations,
            }
        })
        .collect()
}

pub fn allocations_need_confirm(
    lines: &[Allocation],
    locations: &[Location],
    on_hand: &OnHand,
) -> bool {
    let warehouse_ids = locations
        .iter()
        .filter(|row| row.kind == LocationType::Warehouse && !row.is_archived)
        .map(|row| row.id)
        .collect::<BTreeSet<_>>();
    lines.iter().any(|line| {
        if !line
            .allocations
            .iter()
            .any(|(location, qty)| *qty > 0 && !warehouse_ids.contains(location))
        {
            return false;
        }
        let warehouse_qty: i64 = warehouse_ids
            .iter()
            .map(|&location| {
                whole_available_quantity(
                    on_hand
                        .get(&(line.sku_id, location))
                        .copied()
                        .unwrap_or_default(),
                )
            })
            .sum();
        let warehouse_alloc: i64 = line
            .allocations
            .iter()
            .filter(|(location, _)| warehouse_ids.contains(location))
            .map(|(_, qty)| i64::from(*qty))
            .sum();
        warehouse_qty > warehouse_alloc || warehouse_qty < i64::from(line.qty_needed)
    })
}

#[cfg(test)]
#[path = "picks_allocator_tests.rs"]
mod tests;
