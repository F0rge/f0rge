//! Till pricing and checkout.

use std::collections::HashSet;

use actix_web::post;
use chrono::NaiveDate;
use rust_decimal::Decimal;
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::Json,
    input::{ge, gt, le, matches_pattern, max_length, min_length},
    reply::{Reply, created, ok},
    session::Staff,
};
use crate::{
    application::till,
    domain::{
        permissions::Require,
        sale_line_pricing::SalePricePreview,
        tax_invoices::tidy_note,
        till::{TillPrice, TillSale, TillSaleResponse, TillTender},
        till_basket::TillBasketLine,
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(preview_till_prices).service(create_till_sale);
}

/// Python declares a numeric zero, even though the runtime default is a Decimal.
pub(super) fn document_sale_discount_default(document: &mut utoipa::openapi::OpenApi) {
    use utoipa::openapi::{RefOr, Schema};

    if let Some(components) = &mut document.components
        && let Some(RefOr::T(Schema::Object(line))) =
            components.schemas.get_mut("TillSaleLineCreate")
        && let Some(RefOr::T(Schema::AnyOf(discount))) = line.properties.get_mut("discount_percent")
    {
        discount.default = Some(serde_json::json!(0));
    }
}

input! {
    #[derive(Debug)]
    pub struct TillSaleLineCreate {
        pub sku_id: Uuid;
        pub qty: i32, [gt(0)];
        pub discount_percent: Decimal = Decimal::ZERO, [ge(0), le(100)];
    }
}

impl From<TillSaleLineCreate> for TillBasketLine {
    fn from(line: TillSaleLineCreate) -> Self {
        Self {
            sku_id: line.sku_id,
            qty: line.qty,
            discount_percent: line.discount_percent,
        }
    }
}

input! {
    #[derive(Debug)]
    pub struct TillPriceRequest {
        pub lines: Vec<TillSaleLineCreate>, [min_length(1)];
        pub customer_id: Option<Uuid> = None;
        pub basket_id: Option<Uuid> = None;
        pub quote_id: Option<Uuid> = None;
    }
}

input! {
    #[derive(Debug)]
    pub struct TillSaleCreate {
        pub lines: Vec<TillSaleLineCreate>, [min_length(1)];
        pub customer_id: Option<Uuid> = None;
        pub basket_id: Option<Uuid> = None;
        pub quote_id: Option<Uuid> = None;
        pub location_id: Uuid;
        pub tender: TillTender;
        pub due_date: Option<NaiveDate> = None;
        pub price_revision: Option<String> = None, [matches_pattern("^[0-9a-f]{64}$", is_price_revision)];
        pub pick_id: Option<Uuid> = None;
        pub pick_ids: Vec<Uuid> = Vec::new() => factory;
        pub credit_override: bool = false;
        pub credit_override_reason: Option<String> = None;
        pub basket_version: Option<i32> = None, [ge(1)];
        pub note_printed: Option<String> = None, [max_length(2000)];
        pub note_internal: Option<String> = None, [max_length(2000)];
        pub sales_staff_id: Option<Uuid> = None;
    }
}

fn is_price_revision(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

#[utoipa::path(tag = "till", responses((status = 200, body = SalePricePreview)))]
#[post("/api/v1/till/price-preview")]
async fn preview_till_prices(staff: Staff, body: Json<TillPriceRequest>) -> Reply {
    ok(staff
        .run(Require::TILL, body, |tx, body| {
            till::preview(
                tx,
                &TillPrice {
                    lines: body.lines.into_iter().map(Into::into).collect(),
                    customer_id: body.customer_id,
                    basket_id: body.basket_id,
                    quote_id: body.quote_id,
                },
            )
        })
        .await?)
}

#[utoipa::path(tag = "till", responses((status = 201, body = TillSaleResponse)))]
#[post("/api/v1/till/sales")]
async fn create_till_sale(staff: Staff, body: Json<TillSaleCreate>) -> Reply {
    created(
        staff
            .run(Require::TILL, body, |tx, body| {
                let mut seen = HashSet::new();
                till::create(
                    tx,
                    TillSale {
                        price: TillPrice {
                            lines: body.lines.into_iter().map(Into::into).collect(),
                            customer_id: body.customer_id,
                            basket_id: body.basket_id,
                            quote_id: body.quote_id,
                        },
                        location_id: body.location_id,
                        tender: body.tender,
                        due_date: body.due_date,
                        price_revision: body.price_revision,
                        pick_ids: body
                            .pick_ids
                            .into_iter()
                            .chain(body.pick_id)
                            .filter(|id| seen.insert(*id))
                            .collect(),
                        credit_override: body.credit_override,
                        credit_override_reason: body.credit_override_reason,
                        basket_version: body.basket_version,
                        note_printed: tidy_note(body.note_printed.as_deref()),
                        note_internal: tidy_note(body.note_internal.as_deref()),
                        sales_staff_id: body.sales_staff_id,
                    },
                )
            })
            .await?,
    )
}
