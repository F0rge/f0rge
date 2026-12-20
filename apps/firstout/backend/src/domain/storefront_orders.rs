use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::{
    ToSchema,
    openapi::{
        Ref, RefOr, Schema,
        schema::{AnyOfBuilder, ObjectBuilder, Type},
    },
};
use uuid::Uuid;

use crate::text_enum;

use super::{
    error::{Error, Result},
    sales_orders::{CommerceOrder, StorefrontHandoffStatus},
    storefront_fulfillment::{FulfillmentStatus, FulfillmentType},
    storefront_paid_order::{LinePromiseKind, StorefrontPaidOrder, StorefrontTime},
    text_enum::TextEnum,
    time::Timestamp,
};

#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct StorefrontHandoffLineSnapshot {
    pub external_line_id: String,
    pub title: String,
    pub sku: String,
    pub quantity: i64,
    pub unit_ex_minor_zar: i64,
    pub total_minor_zar: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct StorefrontHandoffResponse {
    pub id: Uuid,
    pub external_order_id: String,
    pub correlation_id: String,
    #[schema(inline)]
    pub status: StorefrontHandoffStatus,
    pub failure_code: Option<String>,
    pub attempt_count: i32,
    pub last_attempt_at: Option<Timestamp>,
    pub imported_at: Option<Timestamp>,
    pub sales_order_id: Uuid,
    pub payment_journal_id: Uuid,
    pub fulfillment_type: FulfillmentType,
    pub fulfillment_status: FulfillmentStatus,
    pub fulfillment_revision: i32,
    #[schema(schema_with = order_promise_schema)]
    pub fulfillment_promise: Option<Value>,
    pub lines: Vec<StorefrontHandoffLineSnapshot>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

fn order_promise_schema() -> RefOr<Schema> {
    AnyOfBuilder::new()
        .item(Ref::from_schema_name("StorefrontOrderPromise"))
        .item(ObjectBuilder::new().schema_type(Type::Null))
        .into()
}

impl TryFrom<CommerceOrder> for StorefrontHandoffResponse {
    type Error = Error;

    fn try_from(row: CommerceOrder) -> Result<Self> {
        let lines = row
            .payload
            .get("lines")
            .cloned()
            .map(serde_json::from_value)
            .transpose()
            .map_err(|_| Error::internal("Invalid storefront handoff line summary"))?;
        let fulfillment_type = match row.payload["fulfillment"].get("type") {
            None => FulfillmentType::Delivery,
            Some(value) => value
                .as_str()
                .and_then(FulfillmentType::parse)
                .ok_or_else(|| Error::internal("Invalid storefront fulfillment type"))?,
        };
        Ok(Self {
            id: row.id,
            external_order_id: row.external_order_id,
            correlation_id: row.correlation_id,
            status: StorefrontHandoffStatus::parse(&row.status)
                .ok_or_else(|| Error::internal("Invalid storefront handoff status"))?,
            failure_code: row.failure_code,
            attempt_count: row.attempt_count,
            last_attempt_at: row.last_attempt_at,
            imported_at: row.imported_at,
            sales_order_id: row.sales_order_id,
            payment_journal_id: row.payment_journal_id,
            fulfillment_type,
            fulfillment_status: FulfillmentStatus::parse(&row.fulfillment_status)
                .ok_or_else(|| Error::internal("Invalid storefront fulfillment status"))?,
            fulfillment_revision: row.fulfillment_revision,
            fulfillment_promise: row
                .payload
                .get("fulfillment_promise")
                .cloned()
                .filter(|value| !value.is_null()),
            lines: lines.unwrap_or_default(),
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct StorefrontHandoffListResponse {
    pub items: Vec<StorefrontHandoffResponse>,
}

text_enum! {
    pub enum ReceiptStatus: Literal {
        Imported = "imported", Missing = "missing", StockConflict = "stock_conflict", Failed = "failed",
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct StorefrontOrderStatusItem {
    pub external_order_id: String,
    pub status: ReceiptStatus,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct StorefrontOrderStatusResponse {
    pub items: Vec<StorefrontOrderStatusItem>,
}

pub fn money(minor: impl Into<Decimal>) -> Decimal {
    let mut amount = minor.into() / Decimal::ONE_HUNDRED;
    amount.rescale(2);
    amount
}

pub fn as_utc(value: &StorefrontTime) -> DateTime<Utc> {
    match value {
        StorefrontTime::Local(value) => value.and_utc(),
        StorefrontTime::Offset(value) => value.to_utc(),
    }
}

pub fn stocked_requirements(order: &StorefrontPaidOrder) -> BTreeMap<Uuid, i64> {
    let mut required = BTreeMap::new();
    for line in &order.lines {
        if line
            .fulfillment_promise
            .as_ref()
            .is_none_or(|promise| promise.kind == LinePromiseKind::Stocked)
        {
            *required.entry(line.source_sku_id).or_insert(0) += i64::from(line.quantity);
        }
    }
    required
}

pub fn paid_line_notes(order: &StorefrontPaidOrder, only_stocked: bool) -> BTreeSet<String> {
    order
        .lines
        .iter()
        .filter(|line| {
            !only_stocked
                || line
                    .fulfillment_promise
                    .as_ref()
                    .is_none_or(|promise| promise.kind == LinePromiseKind::Stocked)
        })
        .map(|line| format!("Storefront line {}", line.external_line_id))
        .collect()
}

pub fn has_made_to_order(order: &StorefrontPaidOrder) -> bool {
    order.lines.iter().any(|line| {
        line.fulfillment_promise
            .as_ref()
            .is_some_and(|promise| promise.kind == LinePromiseKind::MadeToOrder)
    })
}

/// Python's canonical JSON sorts object keys and escapes every non-ASCII code point
/// before hashing. This also handles a supplementary code point as two UTF-16 escapes.
pub fn canonical_json(payload: &Value) -> Result<String> {
    use std::fmt::Write as _;

    fn sorted(value: &Value) -> Value {
        match value {
            Value::Object(object) => {
                let ordered: BTreeMap<_, _> = object
                    .iter()
                    .map(|(key, value)| (key.clone(), sorted(value)))
                    .collect();
                Value::Object(ordered.into_iter().collect())
            }
            Value::Array(values) => Value::Array(values.iter().map(sorted).collect()),
            _ => value.clone(),
        }
    }

    let json = serde_json::to_string(&sorted(payload)).map_err(Error::internal)?;
    let mut canonical = String::with_capacity(json.len());
    for character in json.chars() {
        if character.is_ascii() && character != '\u{7f}' {
            canonical.push(character);
        } else {
            for unit in character.encode_utf16(&mut [0; 2]) {
                write!(canonical, "\\u{unit:04x}").map_err(Error::internal)?;
            }
        }
    }
    Ok(canonical)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::canonical_json;

    #[test]
    fn canonical_paid_digest_input_matches_python_ascii_json() {
        let payload =
            json!({"price": 115001, "customer": {"name": "Zoë 😀", "address": "A\nB\u{7f}"}});
        assert_eq!(
            canonical_json(&payload).unwrap(),
            r#"{"customer":{"address":"A\nB\u007f","name":"Zo\u00eb \ud83d\ude00"},"price":115001}"#
        );
    }
}
