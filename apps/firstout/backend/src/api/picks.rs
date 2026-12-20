use actix_web::{get, patch, post};
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Json, Path, Query},
    input::{Fault, gt, min_length},
    reply::{Reply, created, ok, pdf},
    session::Staff,
    stored_files::BinaryDownload,
};
use crate::{
    application::picks::{self, PickInput},
    domain::{
        permissions::Require,
        picks::{
            PickDefaultAllocationsResponse, PickPreviewResponse, PickResponse, PickSourceType,
            PickStatus,
        },
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(preview_pick)
        .service(create_pick)
        .service(list_picks)
        .service(get_pick)
        .service(get_pick_default_allocations)
        .service(update_pick)
        .service(confirm_pick)
        .service(get_pick_pdf)
        .service(complete_pick)
        .service(cancel_pick);
}

input! {
    pub struct PickPreviewRequest {
        pub sku_id: Uuid;
        pub qty: i32, [gt(0)];
    }
}

input! {
    pub struct PickCreate {
        pub sku_id: Option<Uuid> = None;
        pub qty: Option<i32> = None, [gt(0)];
        pub customer_id: Option<Uuid> = None;
        pub invoice_id: Option<Uuid> = None;
        pub layby_id: Option<Uuid> = None;
        pub sales_order_line_id: Option<Uuid> = None;
    } check pick_origin
}

fn pick_origin(body: &PickCreate) -> Result<(), Fault> {
    let count = [
        body.sku_id,
        body.invoice_id,
        body.layby_id,
        body.sales_order_line_id,
    ]
    .into_iter()
    .flatten()
    .count();
    let message = if count != 1 {
        "Provide sku_id, invoice_id, layby_id, or sales_order_line_id"
    } else if body.sku_id.is_some() && body.qty.is_none() {
        "qty is required for a till-origin pick"
    } else if body.sku_id.is_none() && body.qty.is_some() {
        "qty is only valid with sku_id"
    } else {
        return Ok(());
    };
    Err(Fault::value_error(message))
}

impl PickCreate {
    fn origin(self) -> PickInput {
        if let Some(id) = self.invoice_id {
            PickInput::Invoice(id)
        } else if let Some(id) = self.layby_id {
            PickInput::Layby(id)
        } else if let Some(id) = self.sales_order_line_id {
            PickInput::OrderLine(id)
        } else {
            PickInput::Till {
                sku: self.sku_id.expect("validated pick origin"),
                qty: self.qty.expect("validated till quantity"),
                customer: self.customer_id,
            }
        }
    }
}

input! {
    pub struct PickAllocationUpdate {
        pub location_id: Uuid;
        pub qty: i32, [gt(0)];
    }
}

input! {
    pub struct PickLineUpdate {
        pub sku_id: Uuid;
        pub allocations: Vec<PickAllocationUpdate> = Vec::new() => factory;
    }
}

input! {
    pub struct PickUpdate {
        pub lines: Vec<PickLineUpdate>, [min_length(1)];
    }
}

input! {
    pub struct PickConfirm {
        pub confirm_split: bool = false;
    }
}

input! {
    pub struct PickComplete {
        pub staging_location_id: Option<Uuid> = None;
        pub collect_from_showroom: bool = false;
    }
}

input! {
    pub struct PickListQuery {
        pub source_type: Option<PickSourceType> = None;
        pub exclude_status: Option<Vec<PickStatus>> = None;
        /// Leave out cancelled and invoiced picks.
        pub open_only: bool = false;
    }
}

#[utoipa::path(tag = "picks", responses((status = 200, body = PickPreviewResponse)))]
#[post("/api/v1/picks/preview")]
async fn preview_pick(staff: Staff, input: Json<PickPreviewRequest>) -> Reply {
    ok(staff
        .run(Require::PICKS_MUTATE, input, |tx, body| {
            picks::preview(tx, body.sku_id, body.qty)
        })
        .await?)
}

#[utoipa::path(tag = "picks", responses((status = 201, body = PickResponse)))]
#[post("/api/v1/picks")]
async fn create_pick(staff: Staff, input: Json<PickCreate>) -> Reply {
    created(
        staff
            .run(Require::PICKS_MUTATE, input, |tx, body| {
                picks::create(tx, body.origin())
            })
            .await?,
    )
}

#[utoipa::path(tag = "picks", params(PickListQuery), responses((status = 200, body = Vec<PickResponse>)))]
#[get("/api/v1/picks")]
async fn list_picks(staff: Staff, query: Query<PickListQuery>) -> Reply {
    ok(staff
        .run(Require::STAFF, query, |tx, query| {
            picks::list(
                tx,
                query.source_type,
                query.open_only,
                query.exclude_status.as_deref().unwrap_or_default(),
            )
        })
        .await?)
}

#[utoipa::path(tag = "picks", responses((status = 200, body = PickResponse)))]
#[get("/api/v1/picks/{pick_id}")]
async fn get_pick(staff: Staff, pick_id: Path<Uuid>) -> Reply {
    ok(staff.run(Require::STAFF, pick_id, picks::get).await?)
}

#[utoipa::path(tag = "picks", responses((status = 200, body = PickDefaultAllocationsResponse)))]
#[get("/api/v1/picks/{pick_id}/default-allocations")]
async fn get_pick_default_allocations(staff: Staff, pick_id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::STAFF, pick_id, picks::default_allocations)
        .await?)
}

#[utoipa::path(tag = "picks", responses((status = 200, body = PickResponse)))]
#[patch("/api/v1/picks/{pick_id}")]
async fn update_pick(staff: Staff, pick_id: Path<Uuid>, input: Json<PickUpdate>) -> Reply {
    ok(staff
        .run(Require::PICKS_MUTATE, (pick_id, input), |tx, (id, body)| {
            let changes = body
                .lines
                .into_iter()
                .map(|line| {
                    (
                        line.sku_id,
                        line.allocations
                            .into_iter()
                            .map(|allocation| (allocation.location_id, allocation.qty))
                            .collect(),
                    )
                })
                .collect();
            picks::update(tx, id, changes)
        })
        .await?)
}

#[utoipa::path(tag = "picks", responses((status = 200, body = PickResponse)))]
#[post("/api/v1/picks/{pick_id}/confirm")]
async fn confirm_pick(staff: Staff, pick_id: Path<Uuid>, input: Json<PickConfirm>) -> Reply {
    ok(staff
        .run(Require::PICKS_MUTATE, (pick_id, input), |tx, (id, body)| {
            picks::confirm(tx, id, body.confirm_split, tx.user_id()?)
        })
        .await?)
}

#[utoipa::path(tag = "picks", responses((status = 200, body = inline(BinaryDownload), content_type = "application/pdf")))]
#[get("/api/v1/picks/{pick_id}/pdf")]
async fn get_pick_pdf(staff: Staff, pick_id: Path<Uuid>) -> Reply {
    pdf(staff.run(Require::STAFF, pick_id, picks::build_pdf).await?)
}

#[utoipa::path(tag = "picks", responses((status = 200, body = PickResponse)))]
#[post("/api/v1/picks/{pick_id}/complete")]
async fn complete_pick(staff: Staff, pick_id: Path<Uuid>, input: Json<PickComplete>) -> Reply {
    ok(staff
        .run_steps(
            Require::PICKS_MUTATE,
            (pick_id, input),
            |steps, (id, body)| {
                let staged = steps.tx(|tx| {
                    picks::complete(
                        tx,
                        id,
                        body.staging_location_id,
                        body.collect_from_showroom,
                        tx.user_id()?,
                    )
                })?;
                if staged {
                    steps.tx(|tx| picks::ensure_delivery(tx, id, tx.user_id()?))?;
                }
                steps.tx(|tx| picks::get(tx, id))
            },
        )
        .await?)
}

#[utoipa::path(tag = "picks", responses((status = 200, body = PickResponse)))]
#[post("/api/v1/picks/{pick_id}/cancel")]
async fn cancel_pick(staff: Staff, pick_id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::PICKS_MUTATE, pick_id, picks::cancel)
        .await?)
}
