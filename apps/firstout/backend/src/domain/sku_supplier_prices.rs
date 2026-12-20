//! What each supplier asks for a SKU. Not a landed cost. Reorder reads the preferred
//! supplier's row.

use rust_decimal::Decimal;
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::time::Timestamp;

/// A row as stored.
#[derive(Debug, Clone, PartialEq)]
pub struct SupplierPrice {
    pub id: Uuid,
    pub sku_id: Uuid,
    pub supplier_id: Uuid,
    pub supplier_sku: Option<String>,
    pub latest_price: Option<Decimal>,
    pub fixed_price: Option<Decimal>,
    /// The least this supplier accepts, and the increment it ships in.
    pub min_order_qty: Option<i32>,
    pub pack_multiple: Option<i32>,
    pub updated_at: Timestamp,
}

/// A row as it is sent. Prices need stock.cost.view.
#[derive(Debug, Clone)]
pub struct SupplierPriceWrite {
    pub supplier_id: Uuid,
    pub supplier_sku: Option<String>,
    pub latest_price: Option<Decimal>,
    pub fixed_price: Option<Decimal>,
    pub min_order_qty: Option<i32>,
    pub pack_multiple: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct SkuSupplierPriceResponse {
    pub id: Uuid,
    pub supplier_id: Uuid,
    pub supplier_name: String,
    pub supplier_is_archived: bool,
    /// The preferred supplier's row is the one reorder reads.
    pub is_preferred: bool,
    pub supplier_sku: Option<String>,
    /// Null without stock.cost.view, as is the fixed price.
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub latest_price: Option<Decimal>,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub fixed_price: Option<Decimal>,
    pub min_order_qty: Option<i32>,
    pub pack_multiple: Option<i32>,
    pub updated_at: Timestamp,
}
