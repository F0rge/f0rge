//! Stock corrected by hand: a draft with lines, completed once.

use rust_decimal::Decimal;
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    error::{Error, Result},
    quantity::Quantity,
    time::Timestamp,
};
use crate::text_enum;

text_enum! {
    pub enum StockAdjustmentReason {
        Opening = "opening",
        Damage = "damage",
        Theft = "theft",
        CountFix = "count_fix",
        WriteOff = "write_off",
    }
}

text_enum! {
    pub enum StockAdjustmentStatus {
        Draft = "draft",
        Completed = "completed",
        Cancelled = "cancelled",
    }
}

impl StockAdjustmentReason {
    pub fn check_quantity(self, qty_delta: Decimal) -> Result<()> {
        let refusal = match self {
            _ if qty_delta.is_zero() => "qty_delta must not be zero",
            Self::Opening if qty_delta < Decimal::ZERO => {
                "opening adjustments must increase quantity"
            }
            Self::Damage | Self::Theft | Self::WriteOff if qty_delta > Decimal::ZERO => {
                "qty_delta must be negative for this reason"
            }
            _ => return Ok(()),
        };
        Err(Error::validation(refusal))
    }
}

/// An adjustment without its lines.
#[derive(Debug, Clone, PartialEq)]
pub struct Adjustment {
    pub id: Uuid,
    pub location_id: Uuid,
    pub location_name: String,
    pub reason: StockAdjustmentReason,
    pub notes: Option<String>,
    pub status: StockAdjustmentStatus,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl Adjustment {
    pub fn require_draft(&self) -> Result<()> {
        if self.status != StockAdjustmentStatus::Draft {
            return Err(Error::conflict("Adjustment is not a draft"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AdjustmentLine {
    pub id: Uuid,
    pub adjustment_id: Uuid,
    pub sku_id: Uuid,
    pub our_ref: String,
    pub name: String,
    pub category: Option<String>,
    pub qty_delta: Decimal,
    /// What an increase costs. `None` takes the location's cost.
    pub unit_cost_zar: Option<Decimal>,
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct StockAdjustmentLineResponse {
    pub id: Uuid,
    pub sku_id: Uuid,
    pub our_ref: String,
    pub name: String,
    pub qty_delta: Quantity,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub unit_cost_zar: Option<Decimal>,
    /// On hand before and after. Once completed, the stock of today is the one after.
    pub current_qty: Quantity,
    pub new_qty: Quantity,
}

impl StockAdjustmentLineResponse {
    pub fn new(line: AdjustmentLine, on_hand: Decimal, status: StockAdjustmentStatus) -> Self {
        let (current_qty, new_qty) = if status == StockAdjustmentStatus::Completed {
            (on_hand - line.qty_delta, on_hand)
        } else {
            (on_hand, on_hand + line.qty_delta)
        };
        Self {
            id: line.id,
            sku_id: line.sku_id,
            our_ref: line.our_ref,
            name: line.name,
            qty_delta: Quantity(line.qty_delta),
            unit_cost_zar: line.unit_cost_zar,
            current_qty: Quantity(current_qty),
            new_qty: Quantity(new_qty),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct StockAdjustmentResponse {
    pub id: Uuid,
    pub location_id: Uuid,
    pub location_name: String,
    #[schema(inline = false)]
    pub reason: StockAdjustmentReason,
    pub notes: Option<String>,
    #[schema(inline = false)]
    pub status: StockAdjustmentStatus,
    /// By our reference.
    pub lines: Vec<StockAdjustmentLineResponse>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_reason_has_its_direction() {
        use StockAdjustmentReason::{CountFix, Damage, Opening, Theft, WriteOff};
        let allows = |reason: StockAdjustmentReason, qty: i64| {
            let qty = Decimal::from(qty);
            reason.check_quantity(qty).is_ok()
        };
        for reason in [Damage, Theft, WriteOff] {
            assert!(allows(reason, -1) && !allows(reason, 1));
        }
        assert!(allows(Opening, 1) && !allows(Opening, -1));
        assert!(allows(CountFix, 1) && allows(CountFix, -1) && !allows(CountFix, 0));
    }
}
