//! Which accounts each SKU category posts to.

use actix_web::{get, put};
use utoipa_actix_web::service_config::ServiceConfig;

use super::{
    extract::Json,
    input::{max_length, min_length},
    reply::{Reply, ok},
    session::Staff,
};
use crate::{
    application::category_accounts,
    domain::{
        accounts::CategoryCodes, category_accounts::CategoryAccountMap, permissions::Require,
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_category_maps).service(upsert_category_map);
}

input! {
    #[derive(Debug)]
    pub struct CategoryAccountMapUpsert {
        pub category: String, [min_length(1), max_length(64)];
        pub sales_code: String, [min_length(1), max_length(16)];
        pub cogs_code: String, [min_length(1), max_length(16)];
        pub stock_adj_code: String, [min_length(1), max_length(16)];
        pub count_var_code: String, [min_length(1), max_length(16)];
    }
}

#[utoipa::path(tag = "category-maps", responses((status = 200, body = Vec<CategoryAccountMap>)))]
#[get("/api/v1/category-maps")]
async fn list_category_maps(staff: Staff) -> Reply {
    ok(staff
        .run(Require::STAFF, (), |tx, ()| category_accounts::list(tx))
        .await?)
}

#[utoipa::path(tag = "category-maps", responses((status = 200, body = CategoryAccountMap)))]
#[put("/api/v1/category-maps")]
async fn upsert_category_map(staff: Staff, body: Json<CategoryAccountMapUpsert>) -> Reply {
    ok(staff
        .run(Require::BOOKS_MUTATE, body, |tx, body| {
            let codes = CategoryCodes {
                category: &body.category,
                sales: &body.sales_code,
                cogs: &body.cogs_code,
                stock_adjustment: &body.stock_adj_code,
                count_variance: &body.count_var_code,
            };
            category_accounts::upsert(tx, &codes)
        })
        .await?)
}
