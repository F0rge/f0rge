//! Where every SKU is in stock, for the stock screens.

use rust_decimal::Decimal;
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::quantity::Quantity;

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct BinOnHandResponse {
    pub bin_id: Uuid,
    pub code: String,
    pub on_hand: Quantity,
}

/// Costs are null without `stock.cost.view`, here and below.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct LocationStockResponse {
    pub location_id: Uuid,
    pub location_name: String,
    pub on_hand: Quantity,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub unit_cost_zar: Option<Decimal>,
    pub bins: Vec<BinOnHandResponse>,
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct InventorySkuResponse {
    pub is_archived: bool,
    pub sku_id: Uuid,
    pub our_ref: String,
    pub name: String,
    pub on_order: Quantity,
    pub on_hand: Quantity,
    pub sellable: bool,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub unit_cost_zar: Option<Decimal>,
    pub locations: Vec<LocationStockResponse>,
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct InventoryLevelLocation {
    pub location_id: Uuid,
    pub location_name: String,
    pub on_hand: Quantity,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub unit_cost_zar: Option<Decimal>,
}

/// Where a SKU is on hand. Costs are null without stock.cost.view.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct InventoryLevel {
    pub sku_id: Uuid,
    pub on_hand: Quantity,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub unit_cost_zar: Option<Decimal>,
    pub locations: Vec<InventoryLevelLocation>,
}
