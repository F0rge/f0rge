//! Everything the SKU side panel and full view show, in one answer.

use chrono::{DateTime, Days, NaiveDate, Utc};
use rust_decimal::Decimal;
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    cost_audit::UnitCostAuditSource,
    inventory::LocationStockResponse,
    quantity::Quantity,
    sku_supplier_prices::SkuSupplierPriceResponse,
    skus::SkuResponse,
    time::{UtcTimestamp, shop_date},
};
use crate::text_enum;

text_enum! {
    /// A kind of document that holds stock.
    pub enum HeldKind: Literal { SalesOrder = "sales_order", Layby = "layby" }
}

text_enum! {
    /// Purchase orders still to arrive, earliest to arrive first.
    #[derive(PartialOrd, Ord)]
    pub enum ArrivingStatus: Literal { Landed = "landed", OnWater = "on_water", Open = "open" }
}

text_enum! {
    /// What an expected date was worked out from.
    pub enum ArrivalBasis: Literal { PlannedLeadTime = "planned_lead_time" }
}

/// Stock taken off the shelf for an open sales order or a layby.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[schema(as = SkuHeldDocument)]
pub struct HeldDocument {
    pub kind: HeldKind,
    pub id: Uuid,
    pub number: String,
    pub qty: Quantity,
}

/// A purchase order with the SKU that has not been received.
#[derive(Debug, Clone, PartialEq)]
pub struct ArrivingOrder {
    pub id: Uuid,
    pub po_number: String,
    pub status: ArrivingStatus,
    pub ordered_at: Option<DateTime<Utc>>,
    pub qty: Decimal,
}

impl ArrivingOrder {
    /// Sorts the first to arrive first.
    pub fn key(&self) -> (ArrivingStatus, bool, Option<DateTime<Utc>>, &str) {
        let is_undated = self.ordered_at.is_none();
        (self.status, is_undated, self.ordered_at, &self.po_number)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct SkuNextArrival {
    pub purchase_order_id: Uuid,
    pub po_number: String,
    pub status: ArrivingStatus,
    pub qty: Quantity,
    /// Only when it can be derived honestly: ordered date plus the SKU's planned lead time.
    pub expected_on: Option<NaiveDate>,
    pub expected_on_basis: Option<ArrivalBasis>,
}

impl SkuNextArrival {
    /// A date only before the goods ship: once on the water or landed no ETA is stored.
    pub fn new(order: ArrivingOrder, lead_time_days: Option<i32>) -> Self {
        let lead_time = lead_time_days.and_then(|days| u64::try_from(days).ok());
        let expected_on = lead_time
            .filter(|days| *days > 0 && order.status == ArrivingStatus::Open)
            .zip(order.ordered_at)
            .and_then(|(days, ordered_at)| shop_date(ordered_at).checked_add_days(Days::new(days)));
        Self {
            purchase_order_id: order.id,
            po_number: order.po_number,
            status: order.status,
            qty: Quantity(order.qty),
            expected_on,
            expected_on_basis: expected_on.map(|_| ArrivalBasis::PlannedLeadTime),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct SkuOverviewStock {
    pub on_hand: Quantity,
    pub held: Quantity,
    pub held_documents: Vec<HeldDocument>,
    /// Never below zero, like the till.
    pub available: Quantity,
    pub on_order: Quantity,
    pub next_arrival: Option<SkuNextArrival>,
    /// Weighted average over locations; null without stock.cost.view.
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub unit_cost_zar: Option<String>,
    pub locations: Vec<LocationStockResponse>,
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct SkuKitUse {
    pub parent_sku_id: Uuid,
    pub our_ref: String,
    pub name: String,
    pub qty: Quantity,
    pub parent_is_archived: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct SkuActivityEntry {
    pub id: Uuid,
    #[schema(value_type = String)]
    pub source: UnitCostAuditSource,
    pub source_label: &'static str,
    pub location_id: Option<Uuid>,
    pub location_name: Option<String>,
    pub created_at: UtcTimestamp,
    pub note: Option<String>,
    /// Null without stock.cost.view.
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub old_cost_zar: Option<Decimal>,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub new_cost_zar: Option<Decimal>,
}

pub fn source_label(source: UnitCostAuditSource) -> &'static str {
    match source {
        UnitCostAuditSource::Land => "Landed",
        UnitCostAuditSource::Receive => "Received",
        UnitCostAuditSource::Correction => "Cost correction",
        UnitCostAuditSource::Opening => "Opening stock",
        UnitCostAuditSource::Stocktake => "Stocktake",
        UnitCostAuditSource::Adjustment => "Stock adjustment",
        UnitCostAuditSource::Import => "CSV import",
        UnitCostAuditSource::Return => "Return",
        UnitCostAuditSource::Layby => "Layby",
        UnitCostAuditSource::SalesOrder => "Sales order",
        UnitCostAuditSource::Storefront => "Shop order",
        UnitCostAuditSource::TillPick => "Till pick",
        UnitCostAuditSource::Till => "Till sale",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct SkuOverviewResponse {
    pub sku: SkuResponse,
    pub stock: SkuOverviewStock,
    pub supplier_prices: Vec<SkuSupplierPriceResponse>,
    pub is_kit: bool,
    pub used_in_kits: Vec<SkuKitUse>,
    pub activity: Vec<SkuActivityEntry>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order(number: &str, status: ArrivingStatus, ordered_at: Option<&str>) -> ArrivingOrder {
        ArrivingOrder {
            id: Uuid::nil(),
            po_number: number.into(),
            status,
            ordered_at: ordered_at.map(|text| text.parse().unwrap()),
            qty: Decimal::ONE,
        }
    }

    #[test]
    fn the_furthest_along_and_then_the_oldest_order_arrives_first() {
        let (early, late) = ("2026-01-01T23:00:00Z", "2026-02-01T00:00:00Z");
        let mut orders = [
            order("undated", ArrivingStatus::Open, None),
            order("late", ArrivingStatus::Open, Some(late)),
            order("early", ArrivingStatus::Open, Some(early)),
            order("sea", ArrivingStatus::OnWater, Some(late)),
        ];
        orders.sort_by(|a, b| a.key().cmp(&b.key()));
        let numbers = orders.each_ref().map(|order| order.po_number.as_str());
        assert_eq!(numbers, ["sea", "early", "late", "undated"]);
        // 23:00 UTC is the next day in the shop.
        let expected = |order: &ArrivingOrder, days| SkuNextArrival::new(order.clone(), days);
        let arrival = expected(&orders[1], Some(30));
        assert_eq!(arrival.expected_on, NaiveDate::from_ymd_opt(2026, 2, 1));
        for (order, days) in [(&orders[0], 30), (&orders[0], 0), (&orders[3], 30)] {
            assert_eq!(expected(order, Some(days)).expected_on_basis, None);
        }
    }
}
