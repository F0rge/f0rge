//! Validates the accepted paid-order snapshot before the stock or invoice workflow uses it.
//! Its shape and invariants follow the legacy StorefrontPaidOrder model.

use std::{collections::BTreeSet, fmt};

use chrono::{DateTime, FixedOffset, NaiveDate, NaiveDateTime};
use serde::Deserialize;
use serde_json::Value;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaidOrderError(&'static str);

impl fmt::Display for PaidOrderError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(self.0)
    }
}

impl std::error::Error for PaidOrderError {}

type Validation<T = ()> = Result<T, PaidOrderError>;

fn check(valid: bool, message: &'static str) -> Validation {
    if valid {
        Ok(())
    } else {
        Err(PaidOrderError(message))
    }
}

fn bounded(value: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&value.chars().count())
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum StorefrontTime {
    Offset(DateTime<FixedOffset>),
    Local(NaiveDateTime),
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
pub enum Currency {
    #[serde(rename = "ZAR")]
    Zar,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    Storefront,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FulfillmentType {
    Delivery,
    Collection,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LinePromiseKind {
    Stocked,
    MadeToOrder,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OrderPromiseKind {
    Stocked,
    MadeToOrder,
    Mixed,
}

impl From<LinePromiseKind> for OrderPromiseKind {
    fn from(kind: LinePromiseKind) -> Self {
        match kind {
            LinePromiseKind::Stocked => Self::Stocked,
            LinePromiseKind::MadeToOrder => Self::MadeToOrder,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StorefrontAddress {
    pub address_1: String,
    #[serde(default)]
    pub address_2: String,
    pub city: String,
    pub province: String,
    pub postal_code: String,
    pub country_code: String,
}

impl StorefrontAddress {
    fn validate(&self) -> Validation {
        check(
            bounded(&self.address_1, 1, 250)
                && bounded(&self.address_2, 0, 250)
                && bounded(&self.city, 1, 120)
                && bounded(&self.province, 1, 120)
                && bounded(&self.postal_code, 1, 32)
                && bounded(&self.country_code, 2, 2),
            "invalid storefront fulfillment address",
        )
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StorefrontCustomer {
    pub external_id: String,
    pub name: String,
    pub email: String,
    pub phone: String,
    #[serde(default)]
    pub billing_address: String,
}

impl StorefrontCustomer {
    fn validate(&self) -> Validation {
        check(
            bounded(&self.external_id, 1, 255)
                && bounded(&self.name, 1, 255)
                && bounded(&self.email, 3, 254)
                && bounded(&self.phone, 1, 32)
                && bounded(&self.billing_address, 0, 1000),
            "invalid storefront customer",
        )
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StorefrontFulfillment {
    pub r#type: FulfillmentType,
    pub reference: String,
    pub recipient: String,
    pub address: StorefrontAddress,
    pub fee_ex_minor_zar: u64,
    pub fee_vat_minor_zar: u64,
    pub fee_total_minor_zar: u64,
}

impl StorefrontFulfillment {
    pub(crate) fn validate(&self) -> Validation {
        check(
            bounded(&self.reference, 1, 255) && bounded(&self.recipient, 1, 255),
            "invalid storefront fulfillment reference or recipient",
        )?;
        self.address.validate()?;
        check(
            self.fee_ex_minor_zar.checked_add(self.fee_vat_minor_zar)
                == Some(self.fee_total_minor_zar),
            "delivery fee components do not balance",
        )
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StorefrontLinePromise {
    pub kind: LinePromiseKind,
    pub offer_id: Option<Uuid>,
    pub min_lead_time_days: Option<u64>,
    pub max_lead_time_days: Option<u64>,
    pub estimated_from: NaiveDate,
    pub estimated_by: NaiveDate,
    pub expires_at: Option<StorefrontTime>,
}

impl StorefrontLinePromise {
    pub(crate) fn validate(&self) -> Validation {
        check(
            self.estimated_by >= self.estimated_from,
            "promise end date precedes its start date",
        )?;
        if self.kind == LinePromiseKind::MadeToOrder {
            let (Some(_), Some(min), Some(max)) = (
                self.offer_id,
                self.min_lead_time_days,
                self.max_lead_time_days,
            ) else {
                return Err(PaidOrderError(
                    "made-to-order promise requires its offer and lead-time range",
                ));
            };
            check(max >= min, "maximum lead time precedes minimum lead time")?;
            check(
                self.expires_at.is_some(),
                "made-to-order promise requires its offer expiry",
            )?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StorefrontOrderPromise {
    pub version: u64,
    pub kind: OrderPromiseKind,
    pub accepted_at: StorefrontTime,
    pub estimated_from: NaiveDate,
    pub estimated_by: NaiveDate,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StorefrontOrderLine {
    pub external_line_id: String,
    pub source_sku_id: Uuid,
    pub sku: String,
    pub title: String,
    pub quantity: i32,
    pub unit_ex_minor_zar: u64,
    #[serde(default)]
    pub unit_ex_remainder_minor_zar: u64,
    pub ex_minor_zar: u64,
    pub vat_minor_zar: u64,
    pub total_minor_zar: u64,
    pub fulfillment_promise: Option<StorefrontLinePromise>,
}

impl StorefrontOrderLine {
    pub(crate) fn validate(&self) -> Validation {
        check(
            bounded(&self.external_line_id, 1, 255)
                && bounded(&self.sku, 1, 100)
                && bounded(&self.title, 1, 255)
                && (1..=10000).contains(&self.quantity),
            "invalid storefront order line",
        )?;
        let qty = self.quantity.unsigned_abs().into();
        check(
            self.ex_minor_zar.checked_add(self.vat_minor_zar) == Some(self.total_minor_zar),
            "order line components do not balance",
        )?;
        check(
            self.unit_ex_remainder_minor_zar < qty,
            "order line unit rounding remainder exceeds its quantity",
        )?;
        check(
            self.unit_ex_minor_zar
                .checked_mul(qty)
                .and_then(|amount| amount.checked_add(self.unit_ex_remainder_minor_zar))
                == Some(self.ex_minor_zar),
            "order line unit price does not match its subtotal",
        )?;
        if let Some(promise) = &self.fulfillment_promise {
            promise.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StorefrontOrderTotals {
    pub subtotal_ex_minor_zar: u64,
    pub tax_minor_zar: u64,
    pub delivery_ex_minor_zar: u64,
    pub delivery_tax_minor_zar: u64,
    pub delivery_total_minor_zar: u64,
    pub total_minor_zar: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StorefrontPayment {
    pub provider: String,
    pub reference: String,
    pub captured_at: StorefrontTime,
    pub amount_minor_zar: u64,
    pub currency_code: Currency,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StorefrontPaidOrder {
    pub company_id: Uuid,
    pub channel: Channel,
    pub external_order_id: String,
    pub external_payment_id: String,
    pub correlation_id: String,
    pub currency_code: Currency,
    pub customer: StorefrontCustomer,
    pub fulfillment: StorefrontFulfillment,
    pub lines: Vec<StorefrontOrderLine>,
    pub totals: StorefrontOrderTotals,
    pub payment: StorefrontPayment,
    pub fulfillment_promise: Option<StorefrontOrderPromise>,
}

impl StorefrontPaidOrder {
    /// The stored JSON uses the canonical types emitted at checkout. Errors name an
    /// invariant without embedding supplier, customer or payload data.
    pub fn from_payload(payload: Value) -> Validation<Self> {
        let order: Self = serde_json::from_value(payload)
            .map_err(|_| PaidOrderError("invalid storefront paid-order shape"))?;
        order.validate()?;
        Ok(order)
    }

    pub fn validate(&self) -> Validation {
        check(
            bounded(&self.external_order_id, 1, 255)
                && bounded(&self.external_payment_id, 1, 255)
                && bounded(&self.correlation_id, 1, 255)
                && (1..=100).contains(&self.lines.len()),
            "invalid storefront paid-order identities or line count",
        )?;
        self.customer.validate()?;
        self.fulfillment.validate()?;
        check(
            bounded(&self.payment.provider, 1, 64)
                && bounded(&self.payment.reference, 1, 255)
                && self.payment.amount_minor_zar > 0,
            "invalid storefront payment",
        )?;
        for line in &self.lines {
            line.validate()?;
        }
        self.validate_totals()?;
        let identities: BTreeSet<_> = self
            .lines
            .iter()
            .map(|line| &line.external_line_id)
            .collect();
        check(
            identities.len() == self.lines.len(),
            "external order line identities must be unique",
        )?;
        self.validate_promise()
    }

    fn validate_totals(&self) -> Validation {
        let totals = &self.totals;
        let line_ex: u128 = self
            .lines
            .iter()
            .map(|line| u128::from(line.ex_minor_zar))
            .sum();
        let line_tax: u128 = self
            .lines
            .iter()
            .map(|line| u128::from(line.vat_minor_zar))
            .sum();
        check(
            line_ex == u128::from(totals.subtotal_ex_minor_zar),
            "order subtotal does not match its lines",
        )?;
        check(
            line_tax + u128::from(totals.delivery_tax_minor_zar)
                == u128::from(totals.tax_minor_zar),
            "order tax does not match its lines and delivery",
        )?;
        check(
            totals
                .delivery_ex_minor_zar
                .checked_add(totals.delivery_tax_minor_zar)
                == Some(totals.delivery_total_minor_zar),
            "delivery totals do not balance",
        )?;
        let expected = u128::from(totals.subtotal_ex_minor_zar)
            + u128::from(totals.tax_minor_zar)
            + u128::from(totals.delivery_ex_minor_zar);
        check(
            totals.total_minor_zar > 0 && expected == u128::from(totals.total_minor_zar),
            "order total does not balance",
        )?;
        check(
            self.payment.amount_minor_zar == totals.total_minor_zar,
            "captured payment does not match the order total",
        )?;
        check(
            self.payment.currency_code == self.currency_code,
            "payment currency does not match the order currency",
        )
    }

    fn validate_promise(&self) -> Validation {
        let promises = self
            .lines
            .iter()
            .filter_map(|line| line.fulfillment_promise.as_ref());
        let Some(order) = &self.fulfillment_promise else {
            return check(
                !promises
                    .clone()
                    .any(|promise| promise.kind == LinePromiseKind::MadeToOrder),
                "made-to-order lines require an order fulfillment promise",
            );
        };

        check(
            order.version == 1,
            "invalid storefront order promise version",
        )?;
        check(
            order.estimated_by >= order.estimated_from,
            "promise end date precedes its start date",
        )?;
        check(
            promises.clone().count() == self.lines.len(),
            "order promise requires a promise snapshot for every line",
        )?;
        let first = promises
            .clone()
            .next()
            .ok_or(PaidOrderError("order promise has no lines"))?;
        let expected_kind = if promises.clone().all(|promise| promise.kind == first.kind) {
            first.kind.into()
        } else {
            OrderPromiseKind::Mixed
        };
        check(
            order.kind == expected_kind,
            "order promise kind does not match its line promises",
        )?;
        check(
            promises.clone().map(|line| line.estimated_from).max() == Some(order.estimated_from)
                && promises.map(|line| line.estimated_by).max() == Some(order.estimated_by),
            "order promise window does not match the accepted no-split promise",
        )
    }
}
