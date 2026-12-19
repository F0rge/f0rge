//! Stock corrected by hand.

use actix_web::{delete, get, patch, post};
use rust_decimal::Decimal;
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Json, Path, Query},
    input::{Patch, gt},
    reply::{Reply, created, no_content, ok},
    session::Staff,
};
use crate::{
    application::stock_adjustments,
    domain::{
        permissions::Require,
        quantity::Quantity,
        stock_adjustments::{
            StockAdjustmentLineResponse, StockAdjustmentReason, StockAdjustmentResponse,
        },
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_adjustments)
        .service(create_adjustment)
        .service(get_adjustment)
        .service(add_adjustment_line)
        .service(update_adjustment_line)
        .service(delete_adjustment_line)
        .service(complete_adjustment)
        .service(cancel_adjustment);
}

input! {
    #[derive(Debug)]
    pub struct AdjustmentListQuery {
        /// False leaves `lines` empty.
        pub include_lines: bool = true;
    }
}

input! {
    #[derive(Debug)]
    pub struct StockAdjustmentCreate {
        pub location_id: Uuid;
        pub reason: StockAdjustmentReason;
        pub notes: Option<String> = None;
    }
}

input! {
    #[derive(Debug)]
    pub struct StockAdjustmentLineCreate {
        pub sku_id: Uuid;
        pub qty_delta: Quantity;
        pub unit_cost_zar: Option<Decimal> = None, [gt(0)];
    }
}

input! {
    #[derive(Debug)]
    pub struct StockAdjustmentLineUpdate {
        pub qty_delta: Patch<Quantity>;
        pub unit_cost_zar: Patch<Decimal>, [gt(0)];
    }
}

#[utoipa::path(tag = "adjustments", params(AdjustmentListQuery), responses((status = 200, body = Vec<StockAdjustmentResponse>)))]
#[get("/api/v1/adjustments")]
async fn list_adjustments(staff: Staff, query: Query<AdjustmentListQuery>) -> Reply {
    ok(staff
        .run(Require::STAFF, query, |tx, query| {
            stock_adjustments::list(tx, query.include_lines)
        })
        .await?)
}

#[utoipa::path(tag = "adjustments", responses((status = 201, body = StockAdjustmentResponse)))]
#[post("/api/v1/adjustments")]
async fn create_adjustment(staff: Staff, body: Json<StockAdjustmentCreate>) -> Reply {
    created(
        staff
            .run(Require::RECEIVE, body, |tx, body| {
                let user_id = tx.user_id()?;
                let notes = body.notes.as_deref();
                stock_adjustments::create(tx, body.location_id, body.reason, notes, user_id)
            })
            .await?,
    )
}

#[utoipa::path(tag = "adjustments", responses((status = 200, body = StockAdjustmentResponse)))]
#[get("/api/v1/adjustments/{adjustment_id}")]
async fn get_adjustment(staff: Staff, adjustment_id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::STAFF, adjustment_id, stock_adjustments::get)
        .await?)
}

#[utoipa::path(tag = "adjustments", responses((status = 201, body = StockAdjustmentLineResponse)))]
#[post("/api/v1/adjustments/{adjustment_id}/lines")]
async fn add_adjustment_line(
    staff: Staff,
    adjustment_id: Path<Uuid>,
    body: Json<StockAdjustmentLineCreate>,
) -> Reply {
    created(
        staff
            .run(Require::RECEIVE, (adjustment_id, body), |tx, (id, line)| {
                let quantity = line.qty_delta.0;
                stock_adjustments::add_line(tx, id, line.sku_id, quantity, line.unit_cost_zar)
            })
            .await?,
    )
}

#[utoipa::path(tag = "adjustments", responses((status = 200, body = StockAdjustmentLineResponse)))]
#[patch("/api/v1/adjustments/{adjustment_id}/lines/{line_id}")]
async fn update_adjustment_line(
    staff: Staff,
    path: Path<(Uuid, Uuid)>,
    body: Json<StockAdjustmentLineUpdate>,
) -> Reply {
    ok(staff
        .run(
            Require::RECEIVE,
            (path, body),
            |tx, ((adjustment_id, line_id), body)| {
                let quantity = body.qty_delta.into_option();
                stock_adjustments::update_line(
                    tx,
                    adjustment_id,
                    line_id,
                    quantity.map(|quantity| quantity.map(|quantity| quantity.0)),
                    body.unit_cost_zar.into_option(),
                )
            },
        )
        .await?)
}

#[utoipa::path(tag = "adjustments", responses((status = 204)))]
#[delete("/api/v1/adjustments/{adjustment_id}/lines/{line_id}")]
async fn delete_adjustment_line(staff: Staff, path: Path<(Uuid, Uuid)>) -> Reply {
    staff
        .run(Require::RECEIVE, path, |tx, (adjustment_id, line_id)| {
            stock_adjustments::delete_line(tx, adjustment_id, line_id)
        })
        .await?;
    no_content()
}

#[utoipa::path(tag = "adjustments", responses((status = 200, body = StockAdjustmentResponse)))]
#[post("/api/v1/adjustments/{adjustment_id}/complete")]
async fn complete_adjustment(staff: Staff, adjustment_id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::RECEIVE, adjustment_id, |tx, id| {
            let user_id = tx.user_id()?;
            stock_adjustments::complete(tx, id, user_id)
        })
        .await?)
}

#[utoipa::path(tag = "adjustments", responses((status = 200, body = StockAdjustmentResponse)))]
#[post("/api/v1/adjustments/{adjustment_id}/cancel")]
async fn cancel_adjustment(staff: Staff, adjustment_id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::RECEIVE, adjustment_id, stock_adjustments::cancel)
        .await?)
}
