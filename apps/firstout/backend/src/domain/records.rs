//! Read models for imported detail and history.

use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::quantity::Quantity;

crate::text_enum! {
    pub enum SalesHistoryKind: Literal { Invoice = "invoice", CreditNote = "credit_note" }
}

#[derive(Clone, Copy)]
pub enum Party {
    Customer,
    Supplier,
}

#[derive(Debug, Default)]
pub struct HistoryDates {
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AddressResponse {
    pub id: Uuid,
    pub address_type: Option<String>,
    pub is_default: bool,
    pub line1: Option<String>,
    pub line2: Option<String>,
    pub city: Option<String>,
    pub state: Option<String>,
    pub postcode: Option<String>,
    pub country: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ContactResponse {
    pub id: Uuid,
    pub name: Option<String>,
    pub job_title: Option<String>,
    pub phone: Option<String>,
    pub mobile: Option<String>,
    pub fax: Option<String>,
    pub email: Option<String>,
    pub website: Option<String>,
    pub comment: Option<String>,
    pub is_default: bool,
    pub include_in_emails: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SupplierPriceRow {
    pub id: Uuid,
    pub supplier_id: Uuid,
    pub supplier_name: String,
    pub sku_id: Uuid,
    pub our_ref: String,
    pub sku_name: String,
    pub supplier_sku: Option<String>,
    pub currency: String,
    #[schema(pattern = r"^(?!^[-+.]*$)[+-]?0*\d*\.?\d*$")]
    pub latest_price: Option<Decimal>,
    #[schema(pattern = r"^(?!^[-+.]*$)[+-]?0*\d*\.?\d*$")]
    pub fixed_price: Option<Decimal>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SalesHistoryRow {
    pub id: Uuid,
    #[schema(inline)]
    pub kind: SalesHistoryKind,
    pub document_id: Uuid,
    pub document_number: String,
    pub issue_date: NaiveDate,
    pub customer_id: Option<Uuid>,
    pub customer_name: Option<String>,
    pub sku_id: Option<Uuid>,
    pub our_ref: Option<String>,
    pub description: String,
    #[schema(pattern = r"^(?!^[-+.]*$)[+-]?0*\d*\.?\d*$")]
    pub qty: Decimal,
    #[schema(pattern = r"^(?!^[-+.]*$)[+-]?0*\d*\.?\d*$")]
    pub ex_vat: Decimal,
    #[schema(pattern = r"^(?!^[-+.]*$)[+-]?0*\d*\.?\d*$")]
    pub vat_amount: Decimal,
    #[schema(pattern = r"^(?!^[-+.]*$)[+-]?0*\d*\.?\d*$")]
    pub inc_vat: Decimal,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PurchaseHistoryRow {
    pub id: Uuid,
    pub bill_id: Uuid,
    pub bill_number: String,
    pub issue_date: NaiveDate,
    pub supplier_id: Uuid,
    pub supplier_name: String,
    pub description: String,
    pub qty: Quantity,
    pub currency: String,
    #[schema(pattern = r"^(?!^[-+.]*$)[+-]?0*\d*\.?\d*$")]
    pub unit_amount: Option<Decimal>,
    #[schema(pattern = r"^(?!^[-+.]*$)[+-]?0*\d*\.?\d*$")]
    pub amount_foreign: Option<Decimal>,
    pub fx_rate_known: bool,
    #[schema(pattern = r"^(?!^[-+.]*$)[+-]?0*\d*\.?\d*$")]
    pub bill_amount_zar: Option<Decimal>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct StockByBinRow {
    pub id: Uuid,
    pub is_archived: bool,
    pub location_id: Uuid,
    pub location_name: String,
    pub bin_id: Uuid,
    pub bin_code: String,
    pub sku_id: Uuid,
    pub our_ref: String,
    pub sku_name: String,
    pub on_hand: Quantity,
}

impl From<bool> for SalesHistoryKind {
    fn from(credit: bool) -> Self {
        if credit {
            Self::CreditNote
        } else {
            Self::Invoice
        }
    }
}
