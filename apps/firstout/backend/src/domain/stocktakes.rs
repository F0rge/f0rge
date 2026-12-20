//! Counting the stock of a location. While a count is under way no stock moves there.

use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{quantity::Quantity, time::Timestamp};
use crate::text_enum;

text_enum! {
    pub enum StocktakeStatus {
        InProgress = "in_progress",
        Completed = "completed",
        Cancelled = "cancelled",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[schema(as = StocktakeLineResponse)]
pub struct StocktakeLine {
    pub id: Uuid,
    pub sku_id: Uuid,
    pub our_ref: String,
    pub our_barcode: String,
    pub name: String,
    pub category: Option<String>,
    /// On hand when the count started.
    pub expected_qty: Quantity,
    /// `None` until someone counts it. Completing leaves such a line alone.
    pub counted_qty: Option<Quantity>,
    pub variance: Option<Quantity>,
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[schema(as = StocktakeResponse)]
pub struct Stocktake {
    pub id: Uuid,
    pub location_id: Uuid,
    pub location_name: String,
    #[schema(inline = false)]
    pub status: StocktakeStatus,
    /// Counts only the SKUs of this category.
    pub category: Option<String>,
    pub started_at: Timestamp,
    pub completed_at: Option<Timestamp>,
    /// By our reference.
    pub lines: Vec<StocktakeLine>,
}

/// How far the count is off: counted less expected.
pub fn variance(expected: Quantity, counted: Option<Quantity>) -> Option<Quantity> {
    counted.map(|counted| Quantity(counted.0 - expected.0))
}
