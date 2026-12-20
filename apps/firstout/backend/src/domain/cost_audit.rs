//! The history of a SKU's unit cost.

use rust_decimal::Decimal;
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::time::UtcTimestamp;
use crate::text_enum;

text_enum! {
    /// What changed the cost.
    pub enum UnitCostAuditSource {
        Land = "land",
        Receive = "receive",
        Correction = "correction",
        Opening = "opening",
        Stocktake = "stocktake",
        Adjustment = "adjustment",
        Import = "import",
        Return = "return",
        Layby = "layby",
        SalesOrder = "sales_order",
        Storefront = "storefront",
        TillPick = "till_pick",
        Till = "till",
    }
}

/// The purchase order line a cost came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OrderLine {
    pub po_id: Uuid,
    pub po_line_id: Uuid,
}

/// One entry to write.
#[derive(Debug, Clone, Copy)]
pub struct CostChange<'a> {
    pub sku_id: Uuid,
    pub location_id: Option<Uuid>,
    pub order_line: Option<OrderLine>,
    pub old_cost_zar: Option<Decimal>,
    pub new_cost_zar: Decimal,
    pub changed_by_user_id: Uuid,
    pub source: UnitCostAuditSource,
    pub note: Option<&'a str>,
}

/// One entry as the SKU page shows it.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct UnitCostAuditResponse {
    pub id: Uuid,
    pub sku_id: Uuid,
    pub location_id: Option<Uuid>,
    pub location_name: Option<String>,
    pub po_id: Option<Uuid>,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub old_cost_zar: Option<Decimal>,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub new_cost_zar: Decimal,
    pub changed_by_user_id: Uuid,
    pub changed_by_email: String,
    pub changed_by_display_name: Option<String>,
    #[schema(value_type = String)]
    pub source: UnitCostAuditSource,
    pub note: Option<String>,
    /// Ends in `Z` in the history. The answer to a correction has no offset, as in Python.
    #[schema(value_type = UtcTimestamp)]
    pub created_at: String,
}
