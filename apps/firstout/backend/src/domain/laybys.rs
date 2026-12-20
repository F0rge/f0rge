use crate::{domain::time::Timestamp, text_enum};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::Serialize;
use serde_json::Value;
use utoipa::ToSchema;
use uuid::Uuid;

text_enum! {
    pub enum LaybyStatus {
        Open = "open",
        Ready = "ready",
        Completed = "completed",
        Cancelled = "cancelled",
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Layby {
    pub id: Uuid,
    pub layby_number: String,
    pub customer_id: Uuid,
    pub location_id: Uuid,
    pub invoice_id: Option<Uuid>,
    pub due_date: NaiveDate,
    pub hold_stock: bool,
    pub status: LaybyStatus,
    pub subtotal_ex_vat: Decimal,
    pub vat_amount: Decimal,
    pub total_inc_vat: Decimal,
    pub amount_paid: Decimal,
    pub notes: Option<String>,
    pub created_by_user_id: Uuid,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub vat_rate: Decimal,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LaybyLine {
    pub id: Uuid,
    pub layby_id: Uuid,
    pub sku_id: Uuid,
    pub qty: i32,
    pub unit_ex_vat: Decimal,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub hold_unit_cost_zar: Option<Decimal>,
    pub kit_hold: Option<Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LaybyPayment {
    pub id: Uuid,
    pub layby_id: Uuid,
    pub amount: Decimal,
    pub tender: String,
    pub paid_on: NaiveDate,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct LaybyLineResponse {
    pub id: Uuid,
    pub sku_id: Uuid,
    pub our_ref: String,
    pub name: String,
    pub qty: i32,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub unit_ex_vat: Decimal,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct LaybyPaymentResponse {
    pub id: Uuid,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub amount: Decimal,
    pub tender: String,
    pub paid_on: NaiveDate,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct LaybyListItem {
    pub id: Uuid,
    pub layby_number: String,
    pub customer_id: Uuid,
    pub customer_name: String,
    pub customer_email: Option<String>,
    pub location_id: Uuid,
    pub location_name: String,
    pub invoice_id: Option<Uuid>,
    pub due_date: NaiveDate,
    pub hold_stock: bool,
    pub status: LaybyStatus,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub subtotal_ex_vat: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub vat_amount: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub total_inc_vat: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub amount_paid: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub balance: Decimal,
    pub notes: Option<String>,
    pub items_label: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct LaybyResponse {
    pub id: Uuid,
    pub layby_number: String,
    pub customer_id: Uuid,
    pub customer_name: String,
    pub customer_email: Option<String>,
    pub location_id: Uuid,
    pub location_name: String,
    pub invoice_id: Option<Uuid>,
    pub due_date: NaiveDate,
    pub hold_stock: bool,
    pub status: LaybyStatus,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub subtotal_ex_vat: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub vat_amount: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub total_inc_vat: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub vat_rate: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub amount_paid: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub balance: Decimal,
    pub notes: Option<String>,
    pub lines: Vec<LaybyLineResponse>,
    pub payments: Vec<LaybyPaymentResponse>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

text_enum! {
    pub enum LaybyTender: Literal { Cash = "cash", Card = "card" }
}

#[derive(Debug, Clone)]
pub struct LaybyDraft {
    pub customer_id: Uuid,
    pub location_id: Uuid,
    pub due_date: NaiveDate,
    pub hold_stock: bool,
    pub deposit_amount: Decimal,
    pub tender: LaybyTender,
    pub lines: Vec<(Uuid, i32)>,
    pub notes: Option<String>,
}

impl Layby {
    pub fn is_active(&self) -> bool {
        matches!(self.status, LaybyStatus::Open | LaybyStatus::Ready)
    }

    pub fn record_payment(&mut self, paid: Decimal) {
        self.amount_paid = paid;
        self.status = if self.amount_paid >= self.total_inc_vat {
            LaybyStatus::Ready
        } else {
            LaybyStatus::Open
        };
    }
}
