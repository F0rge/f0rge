//! Price lists and the prices in them.

use actix_web::{delete, get, patch, post, put};
use rust_decimal::Decimal;
use serde::Serialize;
use utoipa::ToSchema;
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Json, Path, Query},
    input::{gt, min_length},
    party_archive::PartyArchiveUpdate,
    reply::{Reply, created, no_content, ok},
    session::Staff,
};
use crate::{
    application::price_lists,
    domain::{
        permissions::Require,
        price_lists::{ListedPrice, PriceListSummary, PricedList},
        pricing::is_cin7_generated_price_list,
        time::Timestamp,
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_price_lists)
        .service(list_price_list_options)
        .service(archive_price_list)
        .service(create_price_list)
        .service(get_price_list)
        .service(update_price_list)
        .service(delete_price_list)
        .service(upsert_price_list_item)
        .service(delete_price_list_item);
}

input! {
    #[derive(Debug)]
    pub struct PriceListQuery {
        pub archived: bool = false;
    }
}

input! {
    #[derive(Debug)]
    pub struct PriceListCreate {
        pub name: String, [min_length(1)];
        pub till_require_listed_price: bool = false;
    }
}

input! {
    #[derive(Debug)]
    pub struct PriceListUpdate {
        pub name: String, [min_length(1)];
        pub till_require_listed_price: Option<bool> = None;
    }
}

input! {
    #[derive(Debug)]
    pub struct PriceListItemUpsert {
        pub sku_id: Uuid;
        pub unit_ex_vat: Decimal, [gt(0)];
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PriceListItemResponse {
    pub sku_id: Uuid,
    pub our_ref: String,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub unit_ex_vat: Decimal,
    /// Strictly under the average cost of what is on hand.
    pub below_average_cost: bool,
}

impl From<ListedPrice> for PriceListItemResponse {
    fn from(item: ListedPrice) -> Self {
        Self {
            sku_id: item.sku_id,
            our_ref: item.our_ref,
            unit_ex_vat: item.unit_ex_vat,
            below_average_cost: item.below_average_cost,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PriceListResponse {
    pub id: Uuid,
    pub name: String,
    pub is_archived: bool,
    pub till_require_listed_price: bool,
    pub items: Vec<PriceListItemResponse>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    /// Pricing skips such a list and uses the customer's classification.
    pub is_cin7_generated: bool,
}

impl From<PricedList> for PriceListResponse {
    fn from(PricedList { list, items }: PricedList) -> Self {
        Self {
            is_cin7_generated: is_cin7_generated_price_list(&list.name),
            id: list.id,
            name: list.name,
            is_archived: list.is_archived,
            till_require_listed_price: list.till_require_listed_price,
            items: items.into_iter().map(PriceListItemResponse::from).collect(),
            created_at: list.created_at,
            updated_at: list.updated_at,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PriceListOption {
    pub id: Uuid,
    pub name: String,
    pub till_require_listed_price: bool,
    /// Pricing skips such a list and uses the customer's classification.
    pub is_cin7_generated: bool,
}

impl From<PriceListSummary> for PriceListOption {
    fn from(list: PriceListSummary) -> Self {
        Self {
            is_cin7_generated: is_cin7_generated_price_list(&list.name),
            id: list.id,
            name: list.name,
            till_require_listed_price: list.till_require_listed_price,
        }
    }
}

#[utoipa::path(tag = "price-lists", params(PriceListQuery), responses((status = 200, body = Vec<PriceListResponse>)))]
#[get("/api/v1/price-lists")]
async fn list_price_lists(staff: Staff, query: Query<PriceListQuery>) -> Reply {
    let found = staff
        .run(Require::STAFF, query, |tx, query| {
            price_lists::list(tx, Some(query.archived))
        })
        .await?;
    ok(found
        .into_iter()
        .map(PriceListResponse::from)
        .collect::<Vec<_>>())
}

#[utoipa::path(tag = "price-lists", responses((status = 200, body = Vec<PriceListOption>)))]
#[get("/api/v1/price-lists/options")]
async fn list_price_list_options(staff: Staff) -> Reply {
    let found = staff
        .run(Require::STAFF, (), |tx, ()| price_lists::list_options(tx))
        .await?;
    ok(found
        .into_iter()
        .map(PriceListOption::from)
        .collect::<Vec<_>>())
}

#[utoipa::path(tag = "price-lists", responses((status = 200, body = PriceListResponse)))]
#[patch("/api/v1/price-lists/{price_list_id}/archive")]
async fn archive_price_list(staff: Staff, id: Path<Uuid>, body: Json<PartyArchiveUpdate>) -> Reply {
    let list = staff
        .run(Require::CATALOGUE_MUTATE, (id, body), |tx, (id, body)| {
            price_lists::set_archived(tx, id, body.is_archived)
        })
        .await?;
    ok(PriceListResponse::from(list))
}

#[utoipa::path(tag = "price-lists", responses((status = 201, body = PriceListResponse)))]
#[post("/api/v1/price-lists")]
async fn create_price_list(staff: Staff, body: Json<PriceListCreate>) -> Reply {
    let list = staff
        .run(Require::CATALOGUE_MUTATE, body, |tx, body| {
            price_lists::create(tx, &body.name, body.till_require_listed_price)
        })
        .await?;
    created(PriceListResponse::from(list))
}

#[utoipa::path(tag = "price-lists", responses((status = 200, body = PriceListResponse)))]
#[get("/api/v1/price-lists/{price_list_id}")]
async fn get_price_list(staff: Staff, id: Path<Uuid>) -> Reply {
    let list = staff.run(Require::STAFF, id, price_lists::get).await?;
    ok(PriceListResponse::from(list))
}

#[utoipa::path(tag = "price-lists", responses((status = 200, body = PriceListResponse)))]
#[patch("/api/v1/price-lists/{price_list_id}")]
async fn update_price_list(staff: Staff, id: Path<Uuid>, body: Json<PriceListUpdate>) -> Reply {
    let list = staff
        .run(Require::CATALOGUE_MUTATE, (id, body), |tx, (id, body)| {
            price_lists::update(tx, id, &body.name, body.till_require_listed_price)
        })
        .await?;
    ok(PriceListResponse::from(list))
}

#[utoipa::path(tag = "price-lists", responses((status = 204)))]
#[delete("/api/v1/price-lists/{price_list_id}")]
async fn delete_price_list(staff: Staff, id: Path<Uuid>) -> Reply {
    staff
        .run(Require::CATALOGUE_MUTATE, id, price_lists::delete)
        .await?;
    no_content()
}

#[utoipa::path(tag = "price-lists", responses((status = 200, body = PriceListResponse)))]
#[put("/api/v1/price-lists/{price_list_id}/items")]
async fn upsert_price_list_item(
    staff: Staff,
    id: Path<Uuid>,
    body: Json<PriceListItemUpsert>,
) -> Reply {
    let list = staff
        .run(Require::CATALOGUE_MUTATE, (id, body), |tx, (id, body)| {
            price_lists::upsert_item(tx, id, body.sku_id, body.unit_ex_vat)
        })
        .await?;
    ok(PriceListResponse::from(list))
}

#[utoipa::path(tag = "price-lists", responses((status = 200, body = PriceListResponse)))]
#[delete("/api/v1/price-lists/{price_list_id}/items/{sku_id}")]
async fn delete_price_list_item(staff: Staff, ids: Path<(Uuid, Uuid)>) -> Reply {
    let list = staff
        .run(Require::CATALOGUE_MUTATE, ids, |tx, (id, sku_id)| {
            price_lists::delete_item(tx, id, sku_id)
        })
        .await?;
    ok(PriceListResponse::from(list))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_price_list_says_whether_cin7_generated_it() {
        for (name, generated) in [
            ("Cin7 Retail", true),
            ("Cin7 Tier 10", true),
            (" Cin7 Tier 4 ", true),
            ("Cin7 Tier 0", false),
            ("Decorator", false),
        ] {
            let option = PriceListOption::from(PriceListSummary {
                id: Uuid::nil(),
                name: name.into(),
                till_require_listed_price: false,
            });
            let shown = serde_json::json!(option);
            assert_eq!(shown["is_cin7_generated"], generated, "{name}");
        }
    }
}
