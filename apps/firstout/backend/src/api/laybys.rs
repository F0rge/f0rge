use actix_web::{get, post};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Json, PageQuery, Path, Query},
    input::{gt, min_length},
    quotes::BinaryPdf,
    reply::{Reply, created, ok, pdf},
    session::Staff,
};
use crate::{
    application::laybys,
    domain::{
        laybys::{LaybyDraft, LaybyListItem, LaybyResponse, LaybyStatus, LaybyTender},
        page::Page,
        permissions::Require,
        sale_line_pricing::SalePricePreview,
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_laybys)
        .service(create_layby)
        .service(preview_layby_prices)
        .service(get_layby)
        .service(get_layby_pdf)
        .service(add_layby_payment)
        .service(complete_layby)
        .service(cancel_layby);
}

input! {
    pub struct LaybyLineCreate {
        pub sku_id: Uuid;
        pub qty: i32, [gt(0)];
    }
}

input! {
    pub struct LaybyCreate {
        pub customer_id: Uuid;
        pub location_id: Uuid;
        pub due_date: NaiveDate;
        pub hold_stock: bool;
        pub deposit_amount: Decimal, [gt(0)];
        pub tender: LaybyTender;
        pub lines: Vec<LaybyLineCreate>, [min_length(1)];
        pub notes: Option<String> = None;
    }
}

input! {
    pub struct LaybyPreviewRequest {
        pub customer_id: Uuid;
        pub lines: Vec<LaybyLineCreate>, [min_length(1)];
    }
}

input! {
    pub struct LaybyPaymentCreate {
        pub amount: Decimal, [gt(0)];
        pub tender: LaybyTender;
    }
}

input! {
    pub struct LaybyFilter {
        pub status: Option<LaybyStatus> = None;
    }
}

type LaybyPage = Page<LaybyListItem>;

#[utoipa::path(tag = "laybys", params(PageQuery, LaybyFilter), responses((status = 200, body = LaybyPage)))]
#[get("/api/v1/laybys")]
async fn list_laybys(staff: Staff, page: Query<PageQuery>, filter: Query<LaybyFilter>) -> Reply {
    ok(staff
        .run(Require::STAFF, (page, filter), |tx, (page, filter)| {
            laybys::list(tx, &page.into(), filter.status)
        })
        .await?)
}

#[utoipa::path(tag = "laybys", responses((status = 201, body = LaybyResponse)))]
#[post("/api/v1/laybys")]
async fn create_layby(staff: Staff, body: Json<LaybyCreate>) -> Reply {
    created(
        staff
            .run(Require::LAYBYS, body, |tx, body| {
                let user = tx.user_id()?;
                let id = laybys::stage_create(
                    tx,
                    LaybyDraft {
                        customer_id: body.customer_id,
                        location_id: body.location_id,
                        due_date: body.due_date,
                        hold_stock: body.hold_stock,
                        deposit_amount: body.deposit_amount,
                        tender: body.tender,
                        lines: body
                            .lines
                            .into_iter()
                            .map(|line| (line.sku_id, line.qty))
                            .collect(),
                        notes: body.notes,
                    },
                    user,
                )?;
                tx.checkpoint()?;
                laybys::get(tx, id)
            })
            .await?,
    )
}

#[utoipa::path(tag = "laybys", responses((status = 200, body = SalePricePreview)))]
#[post("/api/v1/laybys/preview")]
async fn preview_layby_prices(staff: Staff, body: Json<LaybyPreviewRequest>) -> Reply {
    ok(staff
        .run(Require::LAYBYS, body, |tx, body| {
            let user = tx.user_id()?;
            let lines: Vec<_> = body
                .lines
                .into_iter()
                .map(|line| (line.sku_id, line.qty))
                .collect();
            laybys::preview(tx, body.customer_id, &lines, user)
        })
        .await?)
}

#[utoipa::path(tag = "laybys", responses((status = 200, body = LaybyResponse)))]
#[get("/api/v1/laybys/{layby_id}")]
async fn get_layby(staff: Staff, id: Path<Uuid>) -> Reply {
    ok(staff.run(Require::STAFF, id, laybys::get).await?)
}

#[utoipa::path(tag = "laybys", responses((status = 200, body = inline(BinaryPdf), content_type = "application/pdf")))]
#[get("/api/v1/laybys/{layby_id}/pdf")]
async fn get_layby_pdf(staff: Staff, id: Path<Uuid>) -> Reply {
    let (bytes, _) = staff.run(Require::STAFF, id, laybys::build_pdf).await?;
    pdf(bytes)
}

#[utoipa::path(tag = "laybys", responses((status = 201, body = LaybyResponse)))]
#[post("/api/v1/laybys/{layby_id}/payments")]
async fn add_layby_payment(staff: Staff, id: Path<Uuid>, body: Json<LaybyPaymentCreate>) -> Reply {
    created(
        staff
            .run(Require::LAYBYS, (id, body), |tx, (id, body)| {
                let paid = laybys::stage_add_payment(tx, id, body.amount, body.tender)?;
                tx.checkpoint()?;
                laybys::after_payment(tx, paid)
            })
            .await?,
    )
}

#[utoipa::path(tag = "laybys", responses((status = 200, body = LaybyResponse)))]
#[post("/api/v1/laybys/{layby_id}/complete")]
async fn complete_layby(staff: Staff, id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::LAYBYS, id, |tx, id| {
            let user = tx.user_id()?;
            laybys::stage_complete(tx, id, user)?;
            tx.checkpoint()?;
            laybys::get(tx, id)
        })
        .await?)
}

#[utoipa::path(tag = "laybys", responses((status = 200, body = LaybyResponse)))]
#[post("/api/v1/laybys/{layby_id}/cancel")]
async fn cancel_layby(staff: Staff, id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::LAYBYS, id, |tx, id| {
            let user = tx.user_id()?;
            laybys::stage_cancel(tx, id, user)?;
            tx.checkpoint()?;
            laybys::get(tx, id)
        })
        .await?)
}
