//! Till pricing requests, tenders and the sale receipt.

use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    payments::PaymentTender, quantity::Quantity, tax_invoices::InvoiceLineResponse,
    till_basket::TillBasketLine,
};
use crate::text_enum;

text_enum! {
    pub enum TillTender: Literal {
        Statement = "statement", Cash = "cash", Card = "card", Deposit = "deposit", Eft = "eft"
    }
}

impl TillTender {
    pub fn payment(self) -> Option<PaymentTender> {
        match self {
            Self::Statement => None,
            Self::Cash => Some(PaymentTender::Cash),
            Self::Card => Some(PaymentTender::Card),
            Self::Deposit => Some(PaymentTender::Deposit),
            Self::Eft => Some(PaymentTender::Eft),
        }
    }
}

#[derive(Debug)]
pub struct TillPrice {
    pub lines: Vec<TillBasketLine>,
    pub customer_id: Option<Uuid>,
    pub basket_id: Option<Uuid>,
    pub quote_id: Option<Uuid>,
}

#[derive(Debug)]
pub struct TillSale {
    pub price: TillPrice,
    pub location_id: Uuid,
    pub tender: TillTender,
    pub due_date: Option<NaiveDate>,
    pub price_revision: Option<String>,
    /// Candidate picks in the original cashier-supplied order.
    pub pick_ids: Vec<Uuid>,
    pub credit_override: bool,
    pub credit_override_reason: Option<String>,
    pub basket_version: Option<i32>,
    pub note_printed: Option<String>,
    pub note_internal: Option<String>,
    pub sales_staff_id: Option<Uuid>,
}

#[derive(Serialize, ToSchema)]
pub struct TillSaleLocationStock {
    pub location_id: Uuid,
    pub location_name: String,
    pub on_hand: Quantity,
}

#[derive(Serialize, ToSchema)]
pub struct TillSaleResponse {
    pub invoice_id: Uuid,
    pub pick_id: Option<Uuid>,
    pub invoice_number: String,
    pub payment_id: Option<Uuid>,
    pub payment_number: Option<String>,
    pub tender: TillTender,
    pub issue_date: NaiveDate,
    pub due_date: Option<NaiveDate>,
    pub on_account: bool,
    pub quote_number: Option<String>,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub subtotal_ex_vat: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub vat_amount: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub total_inc_vat: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub vat_rate: Decimal,
    pub prices_include_vat: bool,
    pub lines: Vec<InvoiceLineResponse>,
    pub location: TillSaleLocationStock,
}

#[derive(Serialize)]
pub struct KitBlock {
    pub sku_id: Uuid,
    pub sku_code: String,
    pub sku_name: String,
    pub qty: i32,
    pub location_id: Uuid,
    pub location_name: String,
    pub reason: &'static str,
    pub message: String,
}

impl KitBlock {
    pub fn new(
        sku: &super::skus::Sku,
        qty: i32,
        location: &super::locations::Location,
        missing: bool,
    ) -> Self {
        let start = format!(
            "{} ({}) is a kit and some of its parts aren't in stock at {}",
            sku.name, sku.our_ref, location.name
        );
        let (reason, message) = if missing {
            (
                "missing_parts",
                format!(
                    "{start} or anywhere else. Receive the missing parts before this kit can be sold."
                ),
            )
        } else {
            (
                "split_pick",
                format!(
                    "{start}. Create a pick so the warehouse knows where the parts come from, then complete the sale."
                ),
            )
        };
        Self {
            sku_id: sku.id,
            sku_code: sku.our_ref.clone(),
            sku_name: sku.name.clone(),
            qty,
            location_id: location.id,
            location_name: location.name.clone(),
            reason,
            message,
        }
    }
}
