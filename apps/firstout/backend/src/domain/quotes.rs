use super::text_enum::TextEnum;
use crate::{domain::time::Timestamp, text_enum};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

text_enum! {
    pub enum QuoteStatus {
        Draft = "draft",
        Sent = "sent",
        Accepted = "accepted",
        Expired = "expired",
        Cancelled = "cancelled",
        Converted = "converted",
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Quote {
    pub id: Uuid,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub quote_number: String,
    pub customer_id: Uuid,
    pub status: QuoteStatus,
    pub subtotal_ex_vat: Decimal,
    pub vat_amount: Decimal,
    pub total_inc_vat: Decimal,
    pub notes: Option<String>,
    pub created_by_user_id: Uuid,
    pub prices_include_vat: bool,
    pub sales_staff_id: Option<Uuid>,
    pub valid_until: Option<NaiveDate>,
    pub internal_note: Option<String>,
    pub converted_invoice_id: Option<Uuid>,
    pub vat_rate: Decimal,
}

#[derive(Debug, Clone, PartialEq)]
pub struct QuoteLine {
    pub id: Uuid,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub quote_id: Uuid,
    pub sku_id: Uuid,
    pub qty: i32,
    pub unit_ex_vat: Decimal,
    pub description: String,
    pub notes: Option<String>,
    pub discount_percent: Decimal,
    pub price_warning: Option<String>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct QuoteLineResponse {
    pub id: Uuid,
    pub sku_id: Uuid,
    pub our_ref: String,
    pub name: String,
    pub qty: i32,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub unit_ex_vat: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub discount_percent: Decimal,
    pub description: String,
    pub notes: Option<String>,
    pub price_warning: Option<String>,
    pub suspect_price_warning: Option<String>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct QuoteListItem {
    pub id: Uuid,
    pub quote_number: String,
    pub customer_id: Uuid,
    pub customer_name: String,
    pub status: QuoteStatus,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub subtotal_ex_vat: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub vat_amount: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub total_inc_vat: Decimal,
    pub notes: Option<String>,
    pub sales_staff_id: Option<Uuid>,
    pub sales_staff_name: Option<String>,
    pub valid_until: Option<NaiveDate>,
    pub issue_date: NaiveDate,
    pub converted_invoice_id: Option<Uuid>,
    pub converted_invoice_number: Option<String>,
    pub sales_order_id: Option<Uuid>,
    pub so_number: Option<String>,
    pub is_converted: bool,
    pub state: String,
    pub item_count: i64,
    pub items_label: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct QuoteResponse {
    pub id: Uuid,
    pub quote_number: String,
    pub customer_id: Uuid,
    pub customer_name: String,
    pub status: QuoteStatus,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub subtotal_ex_vat: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub vat_amount: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub total_inc_vat: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub vat_rate: Decimal,
    pub notes: Option<String>,
    pub internal_note: Option<String>,
    pub sales_staff_id: Option<Uuid>,
    pub valid_until: Option<NaiveDate>,
    pub issue_date: NaiveDate,
    pub converted_invoice_id: Option<Uuid>,
    pub converted_invoice_number: Option<String>,
    pub sales_order_id: Option<Uuid>,
    pub so_number: Option<String>,
    pub prices_include_vat: bool,
    pub lines: Vec<QuoteLineResponse>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl QuoteStatus {
    pub fn is_open(self) -> bool {
        matches!(self, Self::Draft | Self::Sent | Self::Expired)
    }

    pub fn is_converted(self) -> bool {
        matches!(self, Self::Converted | Self::Accepted)
    }
}

impl Quote {
    pub fn state(&self, today: NaiveDate) -> &str {
        if self.status.is_open() {
            if self.status == QuoteStatus::Expired
                || self.valid_until.is_some_and(|date| date < today)
            {
                "expired"
            } else {
                "open"
            }
        } else {
            self.status.as_str()
        }
    }

    pub fn require_open(&self, verb: &str) -> super::error::Result<()> {
        if self.status.is_open() {
            Ok(())
        } else {
            Err(super::error::Error::conflict(format!(
                "{} is {}; it cannot be {verb}",
                self.quote_number,
                self.status.as_str()
            )))
        }
    }
}

#[derive(Debug, Clone)]
pub struct QuoteLineInput {
    pub sku_id: Uuid,
    pub qty: i32,
    pub notes: Option<String>,
    pub unit_ex_vat: Option<Decimal>,
    pub discount_percent: Decimal,
}

#[derive(Debug, Clone)]
pub struct QuoteDraft {
    pub customer_id: Uuid,
    pub lines: Vec<QuoteLineInput>,
    pub notes: Option<String>,
    pub internal_note: Option<String>,
    pub valid_until: Option<NaiveDate>,
    pub sales_staff_id: Option<Uuid>,
}

#[derive(Debug, Default)]
pub struct QuoteChange {
    pub customer_id: Option<Uuid>,
    pub lines: Option<Vec<QuoteLineInput>>,
    pub notes: Option<Option<String>>,
    pub internal_note: Option<Option<String>>,
    pub valid_until: Option<Option<NaiveDate>>,
    pub sales_staff_id: Option<Option<Uuid>>,
}
