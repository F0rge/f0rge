//! Open basket and current reservations.

use actix_web::{get, put};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Json, Path, Query},
    input::{Fault, FromInput, Reader, SchemaRef, digits, ge, gt, le, max_length},
    reply::{Reply, ok},
    session::Staff,
};
use crate::{
    application::till_basket,
    domain::{
        permissions::Require,
        stock_reservations::TillReservation,
        tax_invoices::tidy_note,
        till_basket::{Cart, StoredLine, TillBasket, TillBasketLine, check_lines},
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(get_till_basket)
        .service(replace_till_basket)
        .service(list_till_reservations);
}

input! {
    #[derive(Debug)]
    pub struct TillLocationQuery {
        pub location_id: Uuid;
    }
}

input! {
    #[derive(Debug)]
    pub struct HeldSaleLineCreate {
        pub sku_id: Uuid;
        pub qty: i32, [gt(0), le(999_999)];
        pub discount_percent: Decimal = Decimal::ZERO, [digits(7, 4), ge(0), le(100)];
    }
    strict
}

#[derive(Debug, Default)]
pub struct LinkedPicks(pub BTreeMap<Uuid, Uuid>);

impl FromInput for LinkedPicks {
    type Inner = Self;

    fn schema_ref() -> SchemaRef {
        utoipa::openapi::ObjectBuilder::new()
            .schema_type(utoipa::openapi::schema::Type::Object)
            .max_properties(Some(100))
            .additional_properties(Some(utoipa::openapi::schema::AdditionalProperties::RefOr(
                Uuid::schema_ref(),
            )))
            .into()
    }

    fn read(
        value: &Value,
        reader: &mut Reader,
        rule: &dyn Fn(Self) -> Result<Self, Fault>,
    ) -> Option<Self> {
        let Some(object) = value.as_object() else {
            reader.refuse(
                value,
                Fault::new("dict_type", "Input should be a valid dictionary"),
            );
            return None;
        };
        let mut linked = BTreeMap::new();
        let mut refused = false;
        for (sku, pick) in object {
            let sku_id = reader.within(sku.as_str(), |reader| {
                reader.within("[key]", |reader| Uuid::read(&json!(sku), reader, &Ok))
            });
            let pick_id = reader.within(sku.as_str(), |reader| Uuid::read(pick, reader, &Ok));
            match (sku_id, pick_id) {
                (Some(sku), Some(pick)) => {
                    linked.insert(sku, pick);
                }
                _ => refused = true,
            }
        }
        if refused {
            return None;
        }
        let length = linked.len();
        if length > 100 {
            reader.refuse(
                value,
                Fault::new(
                    "too_long",
                    format!(
                        "Dictionary should have at most 100 items after validation, not {length}"
                    ),
                )
                .with(json!({
                    "field_type": "Dictionary", "max_length": 100, "actual_length": length,
                })),
            );
            return None;
        }
        rule(Self(linked))
            .map_err(|fault| reader.refuse(value, fault))
            .ok()
    }
}

input! {
    #[derive(Debug)]
    pub struct TillBasketUpdate {
        pub version: i32, [ge(1)];
        pub operation_id: Uuid;
        pub customer_id: Option<Uuid> = None;
        pub note: Option<String> = None, [max_length(500)];
        pub note_printed: Option<String> = None, [max_length(2000)];
        pub note_internal: Option<String> = None, [max_length(2000)];
        pub sales_staff_id: Option<Uuid> = None;
        pub quote_id: Option<Uuid> = None;
        pub pick_id: Option<Uuid> = None;
        pub linked_pick_ids: LinkedPicks = LinkedPicks::default();
        pub lines: Vec<HeldSaleLineCreate> = Vec::new() => factory, [max_length(100)];
    }
    strict
    check valid_basket
}

fn valid_basket(body: &TillBasketUpdate) -> Result<(), Fault> {
    validate(&body.lines, &body.linked_pick_ids)
}

pub(super) fn validate(lines: &[HeldSaleLineCreate], picks: &LinkedPicks) -> Result<(), Fault> {
    check_lines(lines.iter().map(|line| line.sku_id), &picks.0).map_err(Fault::value_error)
}

macro_rules! cart {
    ($body:ident) => {
        Cart {
            customer_id: $body.customer_id,
            note: tidy_note($body.note.as_deref()),
            note_printed: tidy_note($body.note_printed.as_deref()),
            note_internal: tidy_note($body.note_internal.as_deref()),
            sales_staff_id: $body.sales_staff_id,
            quote_id: $body.quote_id,
            pick_id: $body.pick_id,
            linked_pick_ids: $body.linked_pick_ids.0,
            lines: $body
                .lines
                .into_iter()
                .map(|line| StoredLine {
                    line: TillBasketLine {
                        sku_id: line.sku_id,
                        qty: line.qty,
                        discount_percent: line.discount_percent,
                    },
                    kept_qty: None,
                })
                .collect(),
        }
    };
}

pub(super) use cart;

#[utoipa::path(tag = "till", params(TillLocationQuery), responses((status = 200, body = TillBasket)))]
#[get("/api/v1/till/basket")]
async fn get_till_basket(staff: Staff, query: Query<TillLocationQuery>) -> Reply {
    ok(staff
        .run(Require::TILL, query, |tx, query| {
            till_basket::get_or_create(tx, query.location_id)
        })
        .await?)
}

#[utoipa::path(tag = "till", responses((status = 200, body = TillBasket)))]
#[put("/api/v1/till/basket/{basket_id}")]
async fn replace_till_basket(
    staff: Staff,
    basket_id: Path<Uuid>,
    body: Json<TillBasketUpdate>,
) -> Reply {
    ok(staff
        .run(Require::TILL, (basket_id, body), |tx, (id, body)| {
            till_basket::replace(tx, id, body.version, body.operation_id, cart!(body))
        })
        .await?)
}

#[utoipa::path(tag = "till", params(TillLocationQuery), responses((status = 200, body = Vec<TillReservation>)))]
#[get("/api/v1/till/reservations")]
async fn list_till_reservations(staff: Staff, query: Query<TillLocationQuery>) -> Reply {
    ok(staff
        .run(Require::TILL, query, |tx, query| {
            till_basket::reservations(tx, query.location_id)
        })
        .await?)
}
