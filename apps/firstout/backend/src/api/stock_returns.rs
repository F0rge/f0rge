//! Stock return routes.

use actix_web::{get, post};
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Json, PageQuery, Path, Query},
    input::{gt, min_length},
    reply::{Reply, created, ok},
    session::Staff,
};
use crate::{
    application::stock_returns,
    domain::{
        page::Page,
        permissions::Require,
        stock_returns::{
            NewStockReturn, RequestedReturnLine, StockReturnDisposition, StockReturnListItem,
            StockReturnReason, StockReturnResponse, StockReturnStatus,
        },
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_returns)
        .service(create_return)
        .service(get_return)
        .service(complete_return)
        .service(cancel_return);
}

input! {
    #[derive(Debug)]
    pub struct StockReturnListQuery {
        pub status: Option<StockReturnStatus> = None;
    }
}

input! {
    #[derive(Debug)]
    pub struct StockReturnLineCreate {
        pub invoice_line_id: Uuid;
        pub sku_id: Option<Uuid> = None;
        pub qty: i32, [gt(0)];
    }
}

input! {
    #[derive(Debug)]
    pub struct StockReturnCreate {
        pub invoice_id: Uuid;
        pub location_id: Uuid;
        pub reason: StockReturnReason;
        pub disposition: StockReturnDisposition;
        pub notes: Option<String> = None;
        pub lines: Vec<StockReturnLineCreate>, [min_length(1)];
    }
}

type ReturnPage = Page<StockReturnListItem>;

#[utoipa::path(tag = "returns", params(PageQuery, StockReturnListQuery), responses((status = 200, body = ReturnPage)))]
#[get("/api/v1/returns")]
async fn list_returns(
    staff: Staff,
    page: Query<PageQuery>,
    filter: Query<StockReturnListQuery>,
) -> Reply {
    ok(staff
        .run(Require::STAFF, (page, filter), |tx, (page, filter)| {
            stock_returns::list(tx, &page.into(), filter.status)
        })
        .await?)
}

#[utoipa::path(tag = "returns", responses((status = 201, body = StockReturnResponse)))]
#[post("/api/v1/returns")]
async fn create_return(staff: Staff, body: Json<StockReturnCreate>) -> Reply {
    created(
        staff
            .run(Require::RETURNS_MUTATE, body, |tx, body| {
                let actor = tx.user_id()?;
                stock_returns::create(
                    tx,
                    NewStockReturn {
                        invoice_id: body.invoice_id,
                        location_id: body.location_id,
                        reason: body.reason,
                        disposition: body.disposition,
                        notes: body.notes,
                        lines: body
                            .lines
                            .into_iter()
                            .map(|line| RequestedReturnLine {
                                invoice_line_id: line.invoice_line_id,
                                sku_id: line.sku_id,
                                qty: line.qty,
                            })
                            .collect(),
                    },
                    actor,
                )
            })
            .await?,
    )
}

#[utoipa::path(tag = "returns", responses((status = 200, body = StockReturnResponse)))]
#[get("/api/v1/returns/{return_id}")]
async fn get_return(staff: Staff, return_id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::STAFF, return_id, stock_returns::get)
        .await?)
}

#[utoipa::path(tag = "returns", responses((status = 200, body = StockReturnResponse)))]
#[post("/api/v1/returns/{return_id}/complete")]
async fn complete_return(staff: Staff, return_id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::RETURNS_MUTATE, return_id, |tx, id| {
            let actor = tx.user_id()?;
            stock_returns::complete(tx, id, actor)
        })
        .await?)
}

#[utoipa::path(tag = "returns", responses((status = 200, body = StockReturnResponse)))]
#[post("/api/v1/returns/{return_id}/cancel")]
async fn cancel_return(staff: Staff, return_id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::RETURNS_MUTATE, return_id, stock_returns::cancel)
        .await?)
}
