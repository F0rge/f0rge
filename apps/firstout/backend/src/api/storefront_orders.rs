use std::collections::BTreeSet;

use actix_web::{get, patch, post};
use chrono::{NaiveDate, SecondsFormat};
use serde::{Serialize, Serializer, de::DeserializeOwned};
use serde_json::{Value, json};
use utoipa::openapi::schema::{ObjectBuilder, Type};
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Json, Path},
    input::{DateInput, Fault, FromInput, Reader, SchemaRef, ge, gt, le, max_length, min_length},
    reply::{Reply, ok},
    session::Staff,
};
use crate::{
    application::{ops_commerce, storefront_fulfillment::CollectionStatus, storefront_orders},
    domain::{
        error::{Error, Result},
        permissions::Require,
        storefront_fulfillment::FulfillmentType,
        storefront_orders::{StorefrontHandoffListResponse, StorefrontHandoffResponse},
        storefront_paid_order::{
            self as snapshot, PaidOrderError, StorefrontPaidOrder as PaidSnapshot,
        },
        time::Timestamp,
    },
    input, text_enum,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_storefront_handoffs)
        .service(retry_storefront_handoff)
        .service(update_storefront_collection_status);
}

text_enum! {
    pub enum SalesChannel: Literal { Storefront = "storefront" }
}
text_enum! {
    pub enum StorefrontCurrency: Literal { Zar = "ZAR" }
}
text_enum! {
    pub enum LinePromiseKind: Literal { Stocked = "stocked", MadeToOrder = "made_to_order" }
}
text_enum! {
    pub enum OrderPromiseKind: Literal { Stocked = "stocked", MadeToOrder = "made_to_order", Mixed = "mixed" }
}
text_enum! {
    pub enum CollectionProgress: Literal { Ready = "ready_for_collection", Collected = "collected" }
}

/// Date input as Pydantic's JSON serializer emits it for a canonical paid snapshot.
#[derive(Debug, Clone, Copy)]
pub struct WireTime(pub DateInput);

impl Serialize for WireTime {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        let value = match self.0 {
            DateInput::Naive(datetime) => Timestamp::from(datetime).to_string(),
            DateInput::Aware(datetime) => {
                let precision = if datetime.timestamp_subsec_micros() == 0 {
                    SecondsFormat::Secs
                } else {
                    SecondsFormat::Micros
                };
                datetime.to_rfc3339_opts(precision, true)
            }
        };
        serializer.serialize_str(&value)
    }
}

impl FromInput for WireTime {
    type Inner = Self;

    fn schema_ref() -> SchemaRef {
        DateInput::schema_ref()
    }

    fn read(
        value: &Value,
        reader: &mut Reader,
        rule: &dyn Fn(Self) -> std::result::Result<Self, Fault>,
    ) -> Option<Self> {
        let parsed = DateInput::read(value, reader, &Ok)?;
        rule(Self(parsed))
            .map_err(|fault| reader.refuse(value, fault))
            .ok()
    }
}

input! {
    #[derive(Debug, Serialize)]
    pub struct StorefrontAddress {
        pub address_1: String, [min_length(1), max_length(250)];
        pub address_2: String = String::new(), [max_length(250)];
        pub city: String, [min_length(1), max_length(120)];
        pub province: String, [min_length(1), max_length(120)];
        pub postal_code: String, [min_length(1), max_length(32)];
        pub country_code: String, [min_length(2), max_length(2)];
    }
    strict
}

input! {
    #[derive(Debug, Serialize)]
    pub struct StorefrontCustomer {
        pub external_id: String, [min_length(1), max_length(255)];
        pub name: String, [min_length(1), max_length(255)];
        pub email: String, [min_length(3), max_length(254)];
        pub phone: String, [min_length(1), max_length(32)];
        pub billing_address: String = String::new(), [max_length(1000)];
    }
    strict
}

input! {
    #[derive(Debug, Serialize)]
    pub struct StorefrontFulfillment {
        pub r#type: FulfillmentType;
        pub reference: String, [min_length(1), max_length(255)];
        pub recipient: String, [min_length(1), max_length(255)];
        pub address: StorefrontAddress;
        pub fee_ex_minor_zar: i64, [ge(0)];
        pub fee_vat_minor_zar: i64, [ge(0)];
        pub fee_total_minor_zar: i64, [ge(0)];
    }
    strict check fee_balances
}

/// Validate an already parsed field as a snapshot so errors keep the nested HTTP location.
fn check_snapshot<T: DeserializeOwned>(
    input: &impl Serialize,
    validate: impl FnOnce(&T) -> std::result::Result<(), PaidOrderError>,
) -> std::result::Result<(), Fault> {
    let value = serde_json::to_value(input).map_err(Fault::value_error)?;
    let value = serde_json::from_value(value).map_err(Fault::value_error)?;
    validate(&value).map_err(Fault::value_error)
}

fn fee_balances(fee: &StorefrontFulfillment) -> std::result::Result<(), Fault> {
    check_snapshot(fee, snapshot::StorefrontFulfillment::validate)
}

input! {
    #[derive(Debug, Serialize)]
    pub struct StorefrontLinePromise {
        pub kind: LinePromiseKind;
        pub offer_id: Option<Uuid> = None;
        pub min_lead_time_days: Option<i64> = None, [ge(0)];
        pub max_lead_time_days: Option<i64> = None, [ge(0)];
        pub estimated_from: NaiveDate;
        pub estimated_by: NaiveDate;
        pub expires_at: Option<WireTime> = None;
    }
    strict check line_promise
}

fn promise_window(from: NaiveDate, by: NaiveDate) -> std::result::Result<(), Fault> {
    if by < from {
        return Err(Fault::value_error(
            "promise end date precedes its start date",
        ));
    }
    Ok(())
}

fn line_promise(promise: &StorefrontLinePromise) -> std::result::Result<(), Fault> {
    check_snapshot(promise, snapshot::StorefrontLinePromise::validate)
}

input! {
    #[derive(Debug, Serialize)]
    pub struct StorefrontOrderPromise {
        pub version: PromiseVersion;
        pub kind: OrderPromiseKind;
        pub accepted_at: WireTime;
        pub estimated_from: NaiveDate;
        pub estimated_by: NaiveDate;
    }
    strict check order_window
}

/// The Python integer literal accepts equal numeric and boolean inputs, then stores 1.
#[derive(Debug)]
pub struct PromiseVersion;

impl Serialize for PromiseVersion {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_u8(1)
    }
}

impl FromInput for PromiseVersion {
    type Inner = Self;

    fn schema_ref() -> SchemaRef {
        ObjectBuilder::new()
            .schema_type(Type::Integer)
            .enum_values(Some([1]))
            .into()
    }

    fn read(
        value: &Value,
        reader: &mut Reader,
        rule: &dyn Fn(Self) -> std::result::Result<Self, Fault>,
    ) -> Option<Self> {
        if value.as_f64() != Some(1.0) && !matches!(value, Value::Bool(true)) {
            reader.refuse(
                value,
                Fault::new("literal_error", "Input should be 1").with(json!({"expected": "1"})),
            );
            return None;
        }
        rule(Self).map_err(|fault| reader.refuse(value, fault)).ok()
    }
}

fn order_window(promise: &StorefrontOrderPromise) -> std::result::Result<(), Fault> {
    promise_window(promise.estimated_from, promise.estimated_by)
}

fn is_zero(number: &i64) -> bool {
    *number == 0
}

input! {
    #[derive(Debug, Serialize)]
    pub struct StorefrontOrderLine {
        pub external_line_id: String, [min_length(1), max_length(255)];
        pub source_sku_id: Uuid;
        pub sku: String, [min_length(1), max_length(100)];
        pub title: String, [min_length(1), max_length(255)];
        pub quantity: i32, [gt(0), le(10000)];
        pub unit_ex_minor_zar: i64, [ge(0)];
        #[serde(skip_serializing_if = "is_zero")]
        pub unit_ex_remainder_minor_zar: i64 = 0, [ge(0)];
        pub ex_minor_zar: i64, [ge(0)];
        pub vat_minor_zar: i64, [ge(0)];
        pub total_minor_zar: i64, [ge(0)];
        pub fulfillment_promise: Option<StorefrontLinePromise> = None;
    }
    strict check line_balances
}

fn line_balances(line: &StorefrontOrderLine) -> std::result::Result<(), Fault> {
    check_snapshot(line, snapshot::StorefrontOrderLine::validate)
}

input! {
    #[derive(Debug, Serialize)]
    pub struct StorefrontOrderTotals {
        pub subtotal_ex_minor_zar: i64, [ge(0)];
        pub tax_minor_zar: i64, [ge(0)];
        pub delivery_ex_minor_zar: i64, [ge(0)];
        pub delivery_tax_minor_zar: i64, [ge(0)];
        pub delivery_total_minor_zar: i64, [ge(0)];
        pub total_minor_zar: i64, [gt(0)];
    }
    strict
}

input! {
    #[derive(Debug, Serialize)]
    pub struct StorefrontPayment {
        pub provider: String, [min_length(1), max_length(64)];
        pub reference: String, [min_length(1), max_length(255)];
        pub captured_at: WireTime;
        pub amount_minor_zar: i64, [gt(0)];
        pub currency_code: StorefrontCurrency;
    }
    strict
}

input! {
    #[derive(Debug, Serialize)]
    pub struct StorefrontPaidOrder {
        pub company_id: Uuid;
        pub channel: SalesChannel;
        pub external_order_id: String, [min_length(1), max_length(255)];
        pub external_payment_id: String, [min_length(1), max_length(255)];
        pub correlation_id: String, [min_length(1), max_length(255)];
        pub currency_code: StorefrontCurrency;
        pub customer: StorefrontCustomer;
        pub fulfillment: StorefrontFulfillment;
        pub lines: Vec<StorefrontOrderLine>, [min_length(1), max_length(100)];
        pub totals: StorefrontOrderTotals;
        pub payment: StorefrontPayment;
        pub fulfillment_promise: Option<StorefrontOrderPromise> = None;
    }
    strict check paid_order_balances
}

fn paid_order_balances(order: &StorefrontPaidOrder) -> std::result::Result<(), Fault> {
    let payload = serde_json::to_value(order).map_err(Fault::value_error)?;
    PaidSnapshot::from_payload(payload)
        .map(|_| ())
        .map_err(Fault::value_error)
}

impl StorefrontPaidOrder {
    pub fn payload(&self) -> Result<Value> {
        serde_json::to_value(self).map_err(Error::internal)
    }
}

input! {
    #[derive(Debug)]
    pub struct StorefrontOrderStatusRequest {
        pub external_order_ids: Vec<String>, [min_length(1), max_length(500), valid_order_ids];
    }
    strict
}

fn valid_order_ids(ids: Vec<String>) -> std::result::Result<Vec<String>, Fault> {
    let unique: BTreeSet<_> = ids.iter().collect();
    if unique.len() != ids.len() {
        return Err(Fault::value_error("duplicate external order identity"));
    }
    if ids
        .iter()
        .any(|id| id.trim().is_empty() || id.chars().count() > 255)
    {
        return Err(Fault::value_error(
            "external order identities must contain 1 to 255 characters",
        ));
    }
    Ok(ids)
}

input! {
    #[derive(Debug)]
    pub struct StorefrontCollectionStatusUpdate {
        pub status: CollectionProgress;
    }
    strict
}

#[utoipa::path(tag = "storefront-orders", responses((status = 200, body = StorefrontHandoffListResponse)))]
#[get("/api/v1/storefront/orders")]
async fn list_storefront_handoffs(staff: Staff) -> Reply {
    ok(staff
        .run(Require::STOREFRONT_HANDOFF_READ, (), |tx, ()| {
            storefront_orders::list(tx)
        })
        .await?)
}

#[utoipa::path(tag = "storefront-orders", params(("handoff_id" = Uuid, Path)), responses((status = 200, body = StorefrontHandoffResponse)))]
#[post("/api/v1/storefront/orders/{handoff_id}/retry")]
async fn retry_storefront_handoff(staff: Staff, handoff_id: Path<Uuid>) -> Reply {
    ok(staff
        .run_steps(Require::ORDERS, handoff_id, |steps, id| {
            let (company, user) =
                steps.tx(|tx| Ok((ops_commerce::require_company_staff(tx)?, tx.user_id()?)))?;
            storefront_orders::retry(steps.state(), company, user, id)
        })
        .await?)
}

#[utoipa::path(tag = "storefront-orders", params(("handoff_id" = Uuid, Path)), request_body = StorefrontCollectionStatusUpdate, responses((status = 200, body = StorefrontHandoffResponse)))]
#[patch("/api/v1/storefront/orders/{handoff_id}/collection-status")]
async fn update_storefront_collection_status(
    staff: Staff,
    handoff_id: Path<Uuid>,
    body: Json<StorefrontCollectionStatusUpdate>,
) -> Reply {
    ok(staff
        .run(
            Require::DELIVERIES_MUTATE,
            (handoff_id, body),
            |tx, (id, body)| {
                let status = match body.status {
                    CollectionProgress::Ready => CollectionStatus::Ready,
                    CollectionProgress::Collected => CollectionStatus::Collected,
                };
                storefront_orders::update_collection(tx, id, status)
            },
        )
        .await?)
}
