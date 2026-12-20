//! Purchase orders, supplier costs and receipt read models.

use bigdecimal::BigDecimal;
use chrono::NaiveDate;
use rust_decimal::{Decimal, prelude::ToPrimitive};
use serde::Serialize;
use serde_json::Value;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    bills::PurchaseOrderBillLink,
    error::{Error, Result},
    landed_cost::exact_factory_subtotal,
    money::wide_decimal,
    quantity::Quantity,
    text::strip,
    text_enum::TextEnum,
    time::{Timestamp, UtcTimestamp},
};
use crate::text_enum;

text_enum! {
    pub enum PurchaseOrderStatus {
        PendingApproval = "pending_approval",
        Rejected = "rejected",
        Open = "open",
        OnWater = "on_water",
        Landed = "landed",
        Received = "received",
    }
}

/// Operational orders visible in Transit and Receive.
pub const INBOUND_STATUSES: [PurchaseOrderStatus; 3] = [
    PurchaseOrderStatus::OnWater,
    PurchaseOrderStatus::Landed,
    PurchaseOrderStatus::Received,
];

#[derive(Debug)]
pub struct ReceivedDates {
    pub ordered_at: UtcTimestamp,
    pub on_water_at: Option<UtcTimestamp>,
    pub received_at: UtcTimestamp,
}

#[derive(Debug)]
pub struct ReceivedSupplierOrder {
    pub supplier_id: Uuid,
    pub supplier_name: String,
    pub dates: ReceivedDates,
}

#[derive(Debug)]
pub struct ReceivedSkuLine {
    pub sku_id: Uuid,
    pub our_ref: String,
    pub name: String,
    pub lead_time_days: Option<i32>,
    pub dates: ReceivedDates,
}

impl PurchaseOrderStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::PendingApproval => "Pending approval",
            Self::Rejected => "Rejected",
            Self::Open => "Open",
            Self::OnWater => "On water",
            Self::Landed => "Landed",
            Self::Received => "Received",
        }
    }
}

text_enum! {
    pub enum LandingBillKind {
        Factory = "factory",
        Freight = "freight",
        Clearance = "clearance",
    }
}

#[derive(Debug)]
pub struct PurchaseOrder {
    pub id: Uuid,
    pub po_number: String,
    pub supplier_id: Uuid,
    pub proforma_id: Option<Uuid>,
    pub supplier_ref: Option<String>,
    pub notes: Option<String>,
    pub status: PurchaseOrderStatus,
    pub fx_to_zar: Option<Decimal>,
    pub received_location_id: Option<Uuid>,
    pub ordered_at: Option<UtcTimestamp>,
    pub on_water_at: Option<UtcTimestamp>,
    pub landed_at: Option<UtcTimestamp>,
    pub received_at: Option<UtcTimestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub is_archive: bool,
    pub cin7_source_payload: Option<Value>,
}

impl PurchaseOrder {
    pub fn operational(&self) -> Result<()> {
        if self.is_archive {
            return Err(Error::conflict(
                "Imported historical documents are read-only",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct NewPurchaseOrder {
    pub supplier_id: Uuid,
    pub proforma_id: Option<Uuid>,
    pub supplier_ref: Option<String>,
    pub notes: Option<String>,
    pub submit_for_approval: bool,
    pub lines: Vec<LineWrite>,
}

#[derive(Debug, Clone)]
pub struct LineWrite {
    pub id: Option<Uuid>,
    pub sku_id: Option<Uuid>,
    pub supplier_code: Option<String>,
    pub description: Option<String>,
    pub notes: Option<String>,
    pub qty: i64,
    pub factory_unit_amount: Decimal,
    /// The caller's exact decimal text for the immediate mutation reply.
    pub factory_amount_spelling: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PoLine {
    pub id: Uuid,
    pub po_id: Uuid,
    pub sku_id: Option<Uuid>,
    pub supplier_code: Option<String>,
    pub description: Option<String>,
    pub notes: Option<String>,
    pub qty: Decimal,
    pub factory_unit_amount: Option<Decimal>,
    pub unit_cost_zar: Option<Decimal>,
}

#[derive(Debug)]
pub struct OrderSku {
    pub sku_id: Uuid,
    pub our_ref: String,
    pub our_barcode: String,
    pub name: String,
    pub fabric: String,
    pub carton_count: i32,
}

#[derive(Debug)]
pub struct OrderLine {
    pub row: PoLine,
    pub sku: Option<OrderSku>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PoLineResponse {
    pub id: Uuid,
    pub sku_id: Option<Uuid>,
    pub our_ref: Option<String>,
    pub our_barcode: Option<String>,
    pub name: String,
    pub fabric: Option<String>,
    pub supplier_code: Option<String>,
    pub description: Option<String>,
    pub notes: Option<String>,
    pub needs_sku: bool,
    pub carton_count: Option<i32>,
    pub qty: Quantity,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub factory_unit_amount: Option<String>,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub unit_cost_zar: Option<String>,
    pub source_cost: Option<String>,
    pub source_total: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct LandingBillResponse {
    pub kind: String,
    pub invoice_number: String,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub amount: Decimal,
    pub currency: String,
    pub bill_id: Option<Uuid>,
}

macro_rules! order_views {
    ($($(#[$attr:meta])* $field:ident: $type:ty),+ $(,)?) => {
        #[derive(Debug, Serialize, ToSchema)]
        pub struct PurchaseOrderListItem {
            $($(#[$attr])* pub $field: $type,)+
            pub line_count: usize,
            pub needs_sku_count: usize,
        }

        #[derive(Debug, Serialize, ToSchema)]
        pub struct PurchaseOrderResponse {
            $($(#[$attr])* pub $field: $type,)+
            pub needs_sku_count: usize,
            pub lines: Vec<PoLineResponse>,
            pub bills: Vec<LandingBillResponse>,
            pub linked_bills: Vec<PurchaseOrderBillLink>,
            pub sellable_qty: f64,
            pub expected_cartons: f64,
        }

        impl PurchaseOrderResponse {
            fn from_parts(item: PurchaseOrderListItem, lines: Vec<PoLineResponse>, bills: Vec<LandingBillResponse>) -> Self {
                let (sellable_qty, expected_cartons) = lines.iter().filter(|line| line.sku_id.is_some())
                    .fold((0.0, 0.0), |(units, cartons), line| {
                        let qty = line.qty.0.to_f64().unwrap_or_default();
                        let carton_count = line.carton_count.filter(|count| *count != 0).unwrap_or(1);
                        (units + qty, cartons + qty * f64::from(carton_count))
                    });
                Self { $($field: item.$field,)+ needs_sku_count: item.needs_sku_count,
                    lines, bills, linked_bills: Vec::new(), sellable_qty, expected_cartons }
            }
        }
    };
}

order_views! {
    is_archive: bool,
    source_amounts_known: bool,
    source_currency_known: bool,
    id: Uuid,
    po_number: String,
    status: String,
    supplier_id: Uuid,
    supplier_name: String,
    proforma_id: Option<Uuid>,
    supplier_ref: Option<String>,
    notes: Option<String>,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    fx_to_zar: Option<String>,
    received_location_id: Option<Uuid>,
    ordered_at: Option<UtcTimestamp>,
    on_water_at: Option<UtcTimestamp>,
    landed_at: Option<UtcTimestamp>,
    received_at: Option<UtcTimestamp>,
    created_at: Timestamp,
    updated_at: Timestamp,
}

impl PurchaseOrder {
    pub fn source_currency_known(&self) -> bool {
        self.source_fact("currency_known")
    }

    fn source_fact(&self, key: &str) -> bool {
        self.cin7_source_payload
            .as_ref()
            .and_then(|payload| payload["facts"][key].as_bool())
            .unwrap_or(true)
    }

    pub fn into_item(
        self,
        supplier_name: String,
        line_count: usize,
        needs_sku_count: usize,
    ) -> PurchaseOrderListItem {
        PurchaseOrderListItem {
            is_archive: self.is_archive,
            source_amounts_known: self.source_fact("amounts_known"),
            source_currency_known: self.source_currency_known(),
            id: self.id,
            po_number: self.po_number,
            status: self.status.as_str().into(),
            supplier_id: self.supplier_id,
            supplier_name,
            proforma_id: self.proforma_id,
            supplier_ref: self.supplier_ref,
            notes: self.notes,
            fx_to_zar: self.fx_to_zar.map(|amount| amount.to_string()),
            line_count,
            needs_sku_count,
            received_location_id: self.received_location_id,
            ordered_at: self.ordered_at,
            on_water_at: self.on_water_at,
            landed_at: self.landed_at,
            received_at: self.received_at,
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }

    pub fn into_response(
        self,
        supplier_name: String,
        lines: Vec<OrderLine>,
        bills: Vec<LandingBillResponse>,
    ) -> PurchaseOrderResponse {
        let source = self
            .cin7_source_payload
            .as_ref()
            .filter(|payload| payload["facts"]["raw_costs_available"].as_bool() == Some(true));
        let lines: Vec<_> = lines
            .into_iter()
            .map(|line| line.into_response(source))
            .collect();
        let missing = lines.iter().filter(|line| line.needs_sku).count();
        PurchaseOrderResponse::from_parts(
            self.into_item(supplier_name, lines.len(), missing),
            lines,
            bills,
        )
    }
}

impl OrderLine {
    pub fn description(&self) -> &str {
        self.row
            .description
            .as_deref()
            .map(strip)
            .filter(|text| !text.is_empty())
            .or_else(|| {
                self.sku
                    .as_ref()
                    .map(|sku| sku.name.as_str())
                    .filter(|name| !name.is_empty())
            })
            .unwrap_or("—")
    }

    fn into_response(self, source: Option<&Value>) -> PoLineResponse {
        let sku = self.sku;
        let source = source
            .and_then(|payload| payload["rows"].as_array())
            .and_then(|rows| {
                let reference = &sku.as_ref()?.our_ref;
                rows.iter()
                    .rev()
                    .find(|row| row["SKU"].as_str() == Some(reference))
            });
        let raw = |key| {
            source
                .and_then(|row| row.get(key))
                .and_then(Value::as_str)
                .map(str::to_owned)
        };
        PoLineResponse {
            id: self.row.id,
            sku_id: self.row.sku_id,
            our_ref: sku.as_ref().map(|sku| sku.our_ref.clone()),
            our_barcode: sku.as_ref().map(|sku| sku.our_barcode.clone()),
            name: sku.as_ref().map_or_else(
                || {
                    self.row
                        .description
                        .clone()
                        .filter(|value| !value.is_empty())
                        .unwrap_or_else(|| "Needs a SKU".into())
                },
                |sku| sku.name.clone(),
            ),
            fabric: sku.as_ref().map(|sku| sku.fabric.clone()),
            supplier_code: self.row.supplier_code,
            description: self.row.description,
            notes: self.row.notes,
            needs_sku: self.row.sku_id.is_none(),
            carton_count: sku.map(|sku| sku.carton_count),
            qty: Quantity(self.row.qty),
            factory_unit_amount: self
                .row
                .factory_unit_amount
                .map(|amount| amount.to_string()),
            unit_cost_zar: self.row.unit_cost_zar.map(|amount| amount.to_string()),
            source_cost: raw("Cost"),
            source_total: raw("Total"),
        }
    }
}

pub fn nonblank(value: Option<&str>) -> Option<String> {
    value
        .map(strip)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

pub fn require_complete_lines(lines: &[OrderLine], step: &str) -> Result<()> {
    let missing = lines
        .iter()
        .filter(|line| line.row.sku_id.is_none())
        .count();
    if missing != 0 {
        let noun = if missing == 1 { "line" } else { "lines" };
        return Err(Error::validation(format!(
            "This purchase order still has {missing} {noun} without a SKU. Fill those in before {step}."
        )));
    }
    Ok(())
}

/// Compare the submitted amounts before each line is stored at four places.
pub(crate) fn estimated_factory_total_zar(lines: &[LineWrite], rate: Decimal) -> BigDecimal {
    let weights = lines
        .iter()
        .map(|line| (Decimal::from(line.qty), line.factory_unit_amount));
    exact_factory_subtotal(weights) * wide_decimal(rate)
}

pub struct LandingUpload {
    pub kind: LandingBillKind,
    pub invoice_number: String,
    pub amount: BigDecimal,
    pub currency: Option<String>,
    pub pdf: Vec<u8>,
}

pub struct SupplierOrderDocument {
    pub po_number: String,
    pub date: NaiveDate,
    pub status: PurchaseOrderStatus,
    pub supplier_name: String,
    pub supplier_ref: Option<String>,
    pub currency: String,
    pub notes: Option<String>,
    pub lines: Vec<SupplierOrderLine>,
}

pub struct SupplierOrderLine {
    pub supplier_code: Option<String>,
    pub description: String,
    pub our_ref: Option<String>,
    pub fabric: Option<String>,
    pub notes: Option<String>,
    pub qty: Decimal,
    pub unit_price: Decimal,
}
