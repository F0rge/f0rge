//! Held till sales and durable receipts for idempotent hold and resume.

use std::collections::BTreeMap;

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    error::Error,
    till_basket::{Cart, StoredLine, TillBasket, TillBasketLine},
    time::UtcTimestamp,
};

#[derive(Debug, Clone)]
pub struct HoldSale {
    pub id: Uuid,
    pub location_id: Uuid,
    pub cart: Cart,
    pub basket_id: Option<Uuid>,
}

#[derive(Debug)]
pub struct ResumeSale {
    pub location_id: Uuid,
    pub operation_id: Uuid,
    pub version: i32,
    pub current: Option<HoldSale>,
    pub basket_id: Option<Uuid>,
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
pub struct HeldSaleLine {
    pub sku_id: Uuid,
    pub qty: i32,
    pub discount_percent: Decimal,
    pub sku_code: String,
    pub sku_name: String,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub estimated_total_inc_vat: Option<Decimal>,
    #[serde(default, skip_serializing)]
    #[schema(ignore)]
    pub kept_qty: Option<i32>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct HeldSale {
    pub id: Uuid,
    pub reference: String,
    pub location_id: Uuid,
    pub customer_id: Option<Uuid>,
    pub customer_name: String,
    pub held_by_name: String,
    pub held_at: UtcTimestamp,
    pub expires_at: UtcTimestamp,
    pub version: i32,
    pub note: Option<String>,
    pub note_printed: Option<String>,
    pub note_internal: Option<String>,
    pub sales_staff_id: Option<Uuid>,
    pub quote_id: Option<Uuid>,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub estimated_total_inc_vat: Option<Decimal>,
    pub pick_id: Option<Uuid>,
    pub linked_pick_ids: BTreeMap<Uuid, Uuid>,
    pub lines: Vec<HeldSaleLine>,
}

impl HeldSale {
    pub fn reference(id: Uuid) -> String {
        format!("HS-{}", id.simple().to_string()[..12].to_ascii_uppercase())
    }

    pub fn cart(&self) -> Cart {
        Cart {
            customer_id: self.customer_id,
            note: self.note.clone(),
            note_printed: self.note_printed.clone(),
            note_internal: self.note_internal.clone(),
            sales_staff_id: self.sales_staff_id,
            quote_id: self.quote_id,
            pick_id: self.pick_id,
            linked_pick_ids: self.linked_pick_ids.clone(),
            lines: self
                .lines
                .iter()
                .map(|line| StoredLine {
                    line: TillBasketLine {
                        sku_id: line.sku_id,
                        qty: line.qty,
                        discount_percent: line.discount_percent,
                    },
                    kept_qty: line.kept_qty,
                })
                .collect(),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HeldSaleResumeResult {
    pub resumed_id: Uuid,
    pub held_current_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub basket: Option<TillBasket>,
}

#[derive(Debug)]
pub struct Receipt {
    pub request_hash: String,
    pub held_sale_id: Uuid,
    pub held_current_id: Option<Uuid>,
}

impl Receipt {
    pub fn verify(&self, hash: &str) -> super::error::Result<()> {
        if self.request_hash == hash {
            Ok(())
        } else {
            Err(Error::conflict(
                "This held-sale operation ID was already used with different details",
            ))
        }
    }
}

#[derive(Clone, Copy)]
pub struct Operation {
    pub location_id: Uuid,
    pub actor_id: Uuid,
    pub action: &'static str,
    pub id: Uuid,
}

#[derive(Debug, thiserror::Error)]
#[error("The held sale expired")]
pub struct HeldSaleExpired(pub UtcTimestamp);

pub fn resume_changed(message: &str) -> Error {
    Error::coded_conflict("held_resume_target_changed", message)
}
