use std::collections::{BTreeMap, BTreeSet};

use rust_decimal::Decimal;
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::text_enum;

use super::{
    error::{Error, Result},
    quantity::Quantity,
    time::Timestamp,
};

text_enum! {
    pub enum TransferStatus {
        Draft = "draft",
        InTransit = "in_transit",
        Received = "received",
        Cancelled = "cancelled",
    }
}

pub struct TransferDraft {
    pub from_location_id: Uuid,
    pub to_location_id: Uuid,
    pub notes: Option<String>,
    pub pick_id: Option<Uuid>,
    pub lines: Vec<TransferLineDraft>,
}

pub struct TransferLineDraft {
    pub sku_id: Uuid,
    pub qty: Decimal,
    pub from_bin_id: Option<Uuid>,
    pub to_bin_id: Option<Uuid>,
}

#[derive(Serialize, ToSchema)]
pub struct TransferLineResponse {
    pub id: Uuid,
    pub sku_id: Uuid,
    pub sku_our_ref: String,
    pub sku_name: String,
    pub qty_dispatched: Quantity,
    pub qty_received: Option<Quantity>,
    pub from_bin_id: Option<Uuid>,
    pub to_bin_id: Option<Uuid>,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub unit_cost_zar: Option<Decimal>,
}

#[derive(Serialize, ToSchema)]
pub struct TransferResponse {
    pub id: Uuid,
    pub transfer_number: String,
    pub status: TransferStatus,
    pub from_location_id: Uuid,
    pub from_location_name: String,
    pub to_location_id: Uuid,
    pub to_location_name: String,
    pub notes: Option<String>,
    pub created_by_user_id: Uuid,
    pub dispatched_at: Option<Timestamp>,
    pub dispatched_by_user_id: Option<Uuid>,
    pub received_at: Option<Timestamp>,
    pub received_by_user_id: Option<Uuid>,
    pub received_display_name: Option<String>,
    pub pick_id: Option<Uuid>,
    pub lines: Vec<TransferLineResponse>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl TransferResponse {
    pub fn lines_in_movement_order(&self) -> Vec<&TransferLineResponse> {
        let mut lines = self.lines.iter().collect::<Vec<_>>();
        lines.sort_by_key(|line| (line.sku_id, line.id));
        lines
    }

    pub fn mask_costs(&mut self, show_cost: bool) {
        if !show_cost {
            for line in &mut self.lines {
                line.unit_cost_zar = None;
            }
        }
    }

    pub fn require_status(&self, status: TransferStatus, message: &'static str) -> Result<()> {
        if self.status != status {
            return Err(Error::conflict(message));
        }
        Ok(())
    }
}

impl TransferLineResponse {
    pub fn dispatch_cost(&self) -> Result<Decimal> {
        self.unit_cost_zar
            .ok_or_else(|| Error::conflict("Source location has no unit cost for this SKU"))
    }
}

pub fn receipt_quantities(
    lines: &[TransferLineResponse],
    input: Vec<(Uuid, Decimal)>,
) -> Result<BTreeMap<Uuid, Decimal>> {
    let count = input.len();
    let quantities = input.into_iter().collect::<BTreeMap<_, _>>();
    if quantities.len() != count {
        return Err(Error::validation("Duplicate transfer line"));
    }
    let expected = lines.iter().map(|line| line.id).collect::<BTreeSet<_>>();
    if !expected.iter().eq(quantities.keys()) {
        return Err(Error::validation(
            "Receive must include every transfer line",
        ));
    }
    Ok(quantities)
}
