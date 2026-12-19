//! Counting the stock of a location.

use actix_web::{get, patch, post};
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Json, Path, Query},
    input::{ge, le, max_length, min_length},
    reply::{Reply, created, ok},
    session::Staff,
};
use crate::{
    application::stocktakes,
    domain::{
        permissions::Require,
        quantity::Quantity,
        stocktakes::{Stocktake, StocktakeLine, StocktakeStatus},
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_stocktakes)
        .service(start_stocktake)
        .service(get_stocktake)
        .service(update_stocktake_line)
        .service(lookup_stocktake_line)
        .service(complete_stocktake)
        .service(cancel_stocktake);
}

input! {
    #[derive(Debug)]
    pub struct StocktakeListQuery {
        /// False leaves `lines` empty: a whole-shop count has thousands.
        pub include_lines: bool = true;
        pub status: Option<StocktakeStatus> = None;
        pub limit: Option<i64> = None, [ge(1), le(100)];
    }
}

input! {
    #[derive(Debug)]
    pub struct StocktakeCreate {
        pub location_id: Uuid;
        pub category: Option<String> = None, [max_length(64)];
    }
}

input! {
    /// `null` clears the count; leaving it out is an error.
    #[derive(Debug)]
    pub struct StocktakeLineCountUpdate {
        pub counted_qty: Option<Quantity>, [ge(0)];
    }
}

input! {
    #[derive(Debug)]
    pub struct StocktakeLookupRequest {
        pub barcode: String, [min_length(1)];
    }
}

#[utoipa::path(tag = "stocktakes", params(StocktakeListQuery), responses((status = 200, body = Vec<Stocktake>)))]
#[get("/api/v1/stocktakes")]
async fn list_stocktakes(staff: Staff, query: Query<StocktakeListQuery>) -> Reply {
    ok(staff
        .run(Require::STAFF, query, |tx, query| {
            stocktakes::list(tx, query.include_lines, query.status, query.limit)
        })
        .await?)
}

#[utoipa::path(tag = "stocktakes", responses((status = 201, body = Stocktake)))]
#[post("/api/v1/stocktakes")]
async fn start_stocktake(staff: Staff, body: Json<StocktakeCreate>) -> Reply {
    created(
        staff
            .run(Require::RECEIVE, body, |tx, body| {
                stocktakes::start(tx, body.location_id, body.category.as_deref())
            })
            .await?,
    )
}

#[utoipa::path(tag = "stocktakes", responses((status = 200, body = Stocktake)))]
#[get("/api/v1/stocktakes/{stocktake_id}")]
async fn get_stocktake(staff: Staff, stocktake_id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::STAFF, stocktake_id, stocktakes::get)
        .await?)
}

#[utoipa::path(tag = "stocktakes", responses((status = 200, body = StocktakeLine)))]
#[patch("/api/v1/stocktakes/{stocktake_id}/lines/{line_id}")]
async fn update_stocktake_line(
    staff: Staff,
    path: Path<(Uuid, Uuid)>,
    body: Json<StocktakeLineCountUpdate>,
) -> Reply {
    ok(staff
        .run(
            Require::RECEIVE,
            (path, body),
            |tx, ((stocktake_id, line_id), body)| {
                stocktakes::count_line(tx, stocktake_id, line_id, body.counted_qty)
            },
        )
        .await?)
}

#[utoipa::path(tag = "stocktakes", responses((status = 200, body = StocktakeLine)))]
#[post("/api/v1/stocktakes/{stocktake_id}/lookup")]
async fn lookup_stocktake_line(
    staff: Staff,
    stocktake_id: Path<Uuid>,
    body: Json<StocktakeLookupRequest>,
) -> Reply {
    ok(staff
        .run(
            Require::RECEIVE,
            (stocktake_id, body),
            |tx, (stocktake_id, body)| stocktakes::find_by_barcode(tx, stocktake_id, &body.barcode),
        )
        .await?)
}

#[utoipa::path(tag = "stocktakes", responses((status = 200, body = Stocktake)))]
#[post("/api/v1/stocktakes/{stocktake_id}/complete")]
async fn complete_stocktake(staff: Staff, stocktake_id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::RECEIVE, stocktake_id, stocktakes::complete)
        .await?)
}

#[utoipa::path(tag = "stocktakes", responses((status = 200, body = Stocktake)))]
#[post("/api/v1/stocktakes/{stocktake_id}/cancel")]
async fn cancel_stocktake(staff: Staff, stocktake_id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::RECEIVE, stocktake_id, stocktakes::cancel)
        .await?)
}
