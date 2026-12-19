use rust_decimal::Decimal;
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::quantity::Quantity;

#[derive(Debug, Serialize, ToSchema)]
pub struct SkuSearchHit {
    pub id: Uuid,
    pub our_ref: String,
    pub our_barcode: String,
    pub name: String,
    pub category: Option<String>,
    #[schema(default = false)]
    pub has_photo: bool,
    pub photo_version: Option<String>,
    #[schema(pattern = r"^(?!^[-+.]*$)[+-]?0*\d*\.?\d*$")]
    pub retail_inc_vat: Option<Decimal>,
    #[schema(value_type = f64, default = 0.0)]
    pub available: Quantity,
    #[schema(default = false)]
    pub is_kit: bool,
    #[schema(default = 1)]
    pub sell_multiple: i32,
    #[schema(default = 1)]
    pub min_sell_qty: i32,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PurchaseOrderSearchHit {
    pub id: Uuid,
    pub po_number: String,
    pub status: String,
    pub supplier_name: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct InvoiceSearchHit {
    pub id: Uuid,
    pub invoice_number: String,
    pub customer_name: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SearchResponse {
    pub q: String,
    pub skus: Vec<SkuSearchHit>,
    pub purchase_orders: Vec<PurchaseOrderSearchHit>,
    pub invoices: Vec<InvoiceSearchHit>,
}
