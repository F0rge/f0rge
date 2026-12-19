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
    pub has_photo: bool,
    pub photo_version: Option<String>,
    pub retail_inc_vat: Option<Decimal>,
    pub available: Quantity,
    pub is_kit: bool,
    pub sell_multiple: i32,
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
