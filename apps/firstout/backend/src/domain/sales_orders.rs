use crate::{domain::time::Timestamp, text_enum};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::Serialize;
use serde_json::Value;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    error::{Error, Result},
    sale_line_pricing::{LineAmounts, line_amounts},
    storefront_paid_order::StorefrontPaidOrder,
    tax_invoices::NewInvoiceLine,
};
use std::collections::{BTreeSet, HashMap};

text_enum! {
    pub enum SalesOrderStatus {
        Draft = "draft",
        Open = "open",
        AwaitingStock = "awaiting_stock",
        Invoiced = "invoiced",
        Cancelled = "cancelled",
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SalesOrder {
    pub id: Uuid,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub so_number: String,
    pub customer_id: Uuid,
    pub quote_id: Option<Uuid>,
    pub location_id: Option<Uuid>,
    pub invoice_id: Option<Uuid>,
    pub hold_stock: bool,
    pub awaiting_stock: bool,
    pub status: SalesOrderStatus,
    pub subtotal_ex_vat: Decimal,
    pub vat_amount: Decimal,
    pub total_inc_vat: Decimal,
    pub amount_paid: Decimal,
    pub notes: Option<String>,
    pub created_by_user_id: Option<Uuid>,
    pub fulfillment_promise: Option<Value>,
    pub is_archive: bool,
    pub prices_include_vat: bool,
    pub cin7_source_payload: Option<Value>,
    pub vat_rate: Decimal,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SalesOrderLine {
    pub id: Uuid,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub sales_order_id: Uuid,
    pub sku_id: Uuid,
    pub qty: i32,
    pub unit_ex_vat: Decimal,
    pub description: String,
    pub notes: Option<String>,
    pub held_qty: i32,
    pub hold_location_id: Option<Uuid>,
    pub hold_unit_cost_zar: Option<Decimal>,
    pub fulfillment_promise: Option<Value>,
    pub price_warning: Option<String>,
    pub discount_percent: Option<Decimal>,
    pub kit_hold: Option<Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SalesOrderPayment {
    pub id: Uuid,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub sales_order_id: Uuid,
    pub amount: Decimal,
    pub tender: String,
    pub paid_on: NaiveDate,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SalesOrderLineResponse {
    pub id: Uuid,
    pub sku_id: Uuid,
    pub our_ref: String,
    pub name: String,
    pub qty: i32,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub unit_ex_vat: Decimal,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub discount_percent: Option<Decimal>,
    pub description: String,
    pub notes: Option<String>,
    pub price_warning: Option<String>,
    pub suspect_price_warning: Option<String>,
    pub held_qty: i32,
    pub hold_location_id: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SalesOrderPaymentResponse {
    pub id: Uuid,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub amount: Decimal,
    pub tender: String,
    pub paid_on: NaiveDate,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SalesOrderListItem {
    pub is_archive: bool,
    pub source_amounts_known: bool,
    pub source_currency_known: bool,
    pub id: Uuid,
    pub so_number: String,
    pub customer_id: Uuid,
    pub customer_name: String,
    pub quote_id: Option<Uuid>,
    pub location_id: Option<Uuid>,
    pub location_name: Option<String>,
    pub invoice_id: Option<Uuid>,
    pub hold_stock: bool,
    pub awaiting_stock: bool,
    pub status: SalesOrderStatus,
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
pub struct SalesOrderResponse {
    pub is_archive: bool,
    pub source_amounts_known: bool,
    pub source_currency_known: bool,
    pub id: Uuid,
    pub so_number: String,
    pub customer_id: Uuid,
    pub customer_name: String,
    pub quote_id: Option<Uuid>,
    pub location_id: Option<Uuid>,
    pub location_name: Option<String>,
    pub invoice_id: Option<Uuid>,
    pub invoice_number: Option<String>,
    #[schema(inline)]
    pub storefront_handoff_status: Option<StorefrontHandoffStatus>,
    pub hold_stock: bool,
    pub awaiting_stock: bool,
    pub status: SalesOrderStatus,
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
    pub prices_include_vat: bool,
    pub lines: Vec<SalesOrderLineResponse>,
    pub payments: Vec<SalesOrderPaymentResponse>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

text_enum! {
    pub enum StorefrontHandoffStatus: Literal {
        Pending = "pending",
        Processing = "processing",
        StockConflict = "stock_conflict",
        Imported = "imported",
        Failed = "failed",
    }
}

text_enum! {
    pub enum SalesOrderTender: Literal { Cash = "cash", Eft = "eft" }
}

#[derive(Debug, Clone, Copy)]
pub struct DepositPayment {
    pub amount: Decimal,
    pub tender: SalesOrderTender,
}

#[derive(Debug, Clone, Copy)]
pub struct ConfirmOrder {
    pub location_id: Option<Uuid>,
    pub hold_stock: bool,
    pub deposit: Option<DepositPayment>,
}

#[derive(Debug, Clone)]
pub struct OrderLineInput {
    pub sku_id: Uuid,
    pub qty: i32,
    pub notes: Option<String>,
}

impl SalesOrderStatus {
    pub fn is_open(self) -> bool {
        matches!(self, Self::Open | Self::AwaitingStock)
    }
}

impl SalesOrderResponse {
    /// Staff-only explanations and cost warnings stay inside the staff application.
    pub fn for_customer(mut self) -> Self {
        for line in &mut self.lines {
            line.price_warning = line.price_warning.as_deref().and_then(|warning| {
                super::pricing::customer_price_warning(warning, Some(&line.our_ref))
            });
            line.suspect_price_warning = None;
        }
        self
    }
}

/// The storefront handoff stored alongside a sales order. The paid payload is immutable.
#[derive(Debug, Clone, PartialEq)]
pub struct CommerceOrder {
    pub id: Uuid,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub company_id: Uuid,
    pub channel: String,
    pub external_order_id: String,
    pub external_payment_id: String,
    pub gateway_provider: String,
    pub gateway_reference: String,
    pub currency_code: String,
    pub captured_amount_minor: i32,
    pub payload_sha256: String,
    pub payload: Value,
    pub correlation_id: String,
    pub status: String,
    pub failure_code: Option<String>,
    pub attempt_count: i32,
    pub last_attempt_at: Option<Timestamp>,
    pub imported_at: Option<Timestamp>,
    pub sales_order_id: Uuid,
    pub payment_journal_id: Uuid,
    pub fulfillment_status: String,
    pub fulfillment_revision: i32,
    pub cancelled_at: Option<Timestamp>,
}

#[derive(Debug)]
pub struct TaxSnapshot {
    lines: Vec<LineAmounts>,
    delivery: LineAmounts,
}

pub fn storefront_snapshot(
    lines: &[SalesOrderLine],
    payload: serde_json::Value,
) -> Result<TaxSnapshot> {
    let paid = StorefrontPaidOrder::from_payload(payload).map_err(Error::internal)?;
    let by_identity: HashMap<_, _> = paid
        .lines
        .into_iter()
        .map(|line| (format!("Storefront line {}", line.external_line_id), line))
        .collect();
    let mismatch = || Error::conflict("Storefront order lines no longer match the paid snapshot");
    let keys: BTreeSet<_> = lines
        .iter()
        .filter_map(|line| line.notes.as_deref())
        .collect();
    if lines.len() != by_identity.len() || keys.len() != by_identity.len() {
        return Err(mismatch());
    }
    let lines = lines
        .iter()
        .map(|line| {
            let paid = line
                .notes
                .as_ref()
                .and_then(|notes| by_identity.get(notes))
                .ok_or_else(mismatch)?;
            if line.sku_id != paid.source_sku_id
                || line.qty != paid.quantity
                || line.unit_ex_vat != minor(paid.unit_ex_minor_zar)
            {
                return Err(mismatch());
            }
            Ok(LineAmounts {
                ex_vat: minor(paid.ex_minor_zar),
                vat: minor(paid.vat_minor_zar),
                inc_vat: minor(paid.total_minor_zar),
            })
        })
        .collect::<Result<_>>()?;
    let delivery = LineAmounts {
        ex_vat: minor(paid.totals.delivery_ex_minor_zar),
        vat: minor(paid.totals.delivery_tax_minor_zar),
        inc_vat: minor(paid.totals.delivery_total_minor_zar),
    };
    Ok(TaxSnapshot { lines, delivery })
}

fn minor(amount: u64) -> Decimal {
    Decimal::from_i128_with_scale(i128::from(amount), 2)
}

pub fn invoice_lines(
    order: &SalesOrder,
    lines: &[SalesOrderLine],
    snapshot: Option<&TaxSnapshot>,
) -> Result<Vec<NewInvoiceLine>> {
    let mut billed = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let amount = match snapshot {
            Some(snapshot) => {
                let amount = snapshot.lines.get(index).ok_or_else(|| {
                    Error::validation("Storefront tax snapshot does not match order lines")
                })?;
                if amount.ex_vat + amount.vat != amount.inc_vat {
                    return Err(Error::validation(
                        "Storefront tax snapshot line does not balance",
                    ));
                }
                *amount
            }
            None => line_amounts(
                line.unit_ex_vat,
                line.qty,
                line.discount_percent,
                order.vat_rate,
            ),
        };
        billed.push(NewInvoiceLine {
            description: line.description.clone(),
            qty: line.qty,
            unit_ex_vat: line.unit_ex_vat,
            discount_percent: line.discount_percent,
            ex_vat: amount.ex_vat,
            inc_vat: amount.inc_vat,
            vat_amount: amount.vat,
            sku_id: Some(line.sku_id),
            price_warning: line.price_warning.clone(),
            till_no_stock_required: false,
        });
    }
    if let Some(snapshot) = snapshot {
        let delivery = &snapshot.delivery;
        if delivery.ex_vat + delivery.vat != delivery.inc_vat {
            return Err(Error::validation(
                "Storefront delivery tax snapshot does not balance",
            ));
        }
        if !delivery.inc_vat.is_zero() || !delivery.ex_vat.is_zero() || !delivery.vat.is_zero() {
            billed.push(NewInvoiceLine {
                description: "Storefront delivery".into(),
                qty: 1,
                unit_ex_vat: delivery.ex_vat,
                discount_percent: None,
                ex_vat: delivery.ex_vat,
                inc_vat: delivery.inc_vat,
                vat_amount: delivery.vat,
                sku_id: None,
                price_warning: None,
                till_no_stock_required: false,
            });
        }
        if billed.iter().map(|line| line.ex_vat).sum::<Decimal>() != order.subtotal_ex_vat
            || billed.iter().map(|line| line.vat_amount).sum::<Decimal>() != order.vat_amount
            || billed.iter().map(|line| line.inc_vat).sum::<Decimal>() != order.total_inc_vat
        {
            return Err(Error::validation(
                "Storefront tax snapshot does not match the paid order",
            ));
        }
    }
    Ok(billed)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::domain::error::Kind;

    fn order_line(sku_id: Uuid, label: &str, qty: i32, unit_minor: u64) -> SalesOrderLine {
        let now = Timestamp::new(
            NaiveDate::from_ymd_opt(2026, 12, 19)
                .unwrap()
                .and_hms_opt(0, 0, 0)
                .unwrap(),
        );
        SalesOrderLine {
            id: Uuid::new_v4(),
            created_at: now,
            updated_at: now,
            sales_order_id: Uuid::nil(),
            sku_id,
            qty,
            unit_ex_vat: minor(unit_minor),
            description: label.into(),
            notes: Some(format!("Storefront line {label}")),
            held_qty: 0,
            hold_location_id: None,
            hold_unit_cost_zar: None,
            fulfillment_promise: None,
            price_warning: None,
            discount_percent: None,
            kit_hold: None,
        }
    }

    #[test]
    fn paid_tax_snapshot_matches_reordered_lines_by_identity() {
        let mto = Uuid::new_v4();
        let stocked = Uuid::new_v4();
        let payload = json!({
            "company_id": Uuid::nil(), "channel": "storefront",
            "external_order_id": "synthetic-order", "external_payment_id": "synthetic-payment",
            "correlation_id": "synthetic-correlation", "currency_code": "ZAR",
            "customer": {"external_id":"synthetic-customer","name":"Synthetic buyer","email":"a@example.com","phone":"+27110000001"},
            "fulfillment": {"type":"delivery","reference":"synthetic-delivery","recipient":"Synthetic buyer",
                "address":{"address_1":"Fixture Street","city":"Johannesburg","province":"Gauteng",
                    "postal_code":"2000","country_code":"ZA"},
                "fee_ex_minor_zar":10000,"fee_vat_minor_zar":1500,"fee_total_minor_zar":11500},
            "payment": {"provider":"synthetic","reference":"synthetic-capture",
                "captured_at":"2026-10-13T10:00:00Z","amount_minor_zar":326500,"currency_code":"ZAR"},
            "lines": [
                {"external_line_id": "line-mto", "source_sku_id": mto, "quantity": 2,
                 "sku":"MTO","title":"Synthetic table",
                 "unit_ex_minor_zar": 86956, "unit_ex_remainder_minor_zar": 1, "ex_minor_zar": 173913,
                 "vat_minor_zar": 26087, "total_minor_zar": 200000},
                {"external_line_id": "line-stocked", "source_sku_id": stocked, "quantity": 1,
                 "sku":"STOCKED","title":"Synthetic chair",
                 "unit_ex_minor_zar": 100000, "ex_minor_zar": 100000,
                 "vat_minor_zar": 15000, "total_minor_zar": 115000},
            ],
            "totals": {"subtotal_ex_minor_zar":273913, "tax_minor_zar":42587, "total_minor_zar":326500,
                       "delivery_ex_minor_zar": 10000, "delivery_tax_minor_zar": 1500,
                       "delivery_total_minor_zar": 11500}
        });
        let mut lines = [
            order_line(stocked, "line-stocked", 1, 100000),
            order_line(mto, "line-mto", 2, 86956),
        ];
        let snapshot = storefront_snapshot(&lines, payload.clone()).unwrap();
        let amounts: Vec<_> = snapshot
            .lines
            .iter()
            .map(|line| (line.ex_vat, line.vat, line.inc_vat))
            .collect();
        assert_eq!(
            amounts,
            [
                (minor(100000), minor(15000), minor(115000)),
                (minor(173913), minor(26087), minor(200000)),
            ]
        );
        assert_eq!(snapshot.delivery.inc_vat, minor(11500));

        lines[1].qty = 3;
        let error = storefront_snapshot(&lines, payload).unwrap_err();
        assert!(error.is(Kind::Conflict));
        assert_eq!(
            error.to_string(),
            "Storefront order lines no longer match the paid snapshot"
        );
    }
}
