//! VAT201 worksheet and saved period routes.

use actix_web::{get, post};
use chrono::NaiveDate;
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Json, OptionalJson, Path, Query},
    input::{max_length, min_length},
    reply::{Reply, created, ok},
    reports::{RangeQuery, download},
    session::Staff,
};
use crate::{
    application::vat201,
    domain::{
        permissions::Require,
        vat201::{
            LateVatItem, Vat201Draft, Vat201PeriodDetailResponse, Vat201PeriodResponse,
            build_vat201_csv,
        },
    },
    input,
};

input! {
    #[derive(Debug)]
    pub struct Vat201PeriodCreate {
        pub period_from: NaiveDate;
        pub period_to: NaiveDate;
    }
}

input! {
    #[derive(Debug)]
    pub struct Vat201PeriodLock {
        pub lock_books: bool = false;
    }
}

input! {
    #[derive(Debug)]
    pub struct Vat201PeriodReopen {
        pub reason: String, [min_length(1), max_length(512)];
    }
}

#[utoipa::path(tag = "reports", params(RangeQuery), responses((status = 200, body = Vat201Draft)))]
#[get("/api/v1/reports/vat201")]
async fn vat201_draft(staff: Staff, query: Query<RangeQuery>) -> Reply {
    ok(staff
        .run(Require::STAFF, query, |tx, query| {
            vat201::draft_for_viewer(tx, query.from, query.to)
        })
        .await?)
}

#[utoipa::path(tag = "reports", params(RangeQuery), responses((status = 200, description = "Successful Response", body = serde_json::Value)))]
#[get("/api/v1/reports/vat201/csv")]
async fn vat201_csv(staff: Staff, query: Query<RangeQuery>) -> Reply {
    let draft = staff
        .run(Require::STAFF, query, |tx, query| {
            vat201::draft_for_viewer(tx, query.from, query.to)
        })
        .await?;
    send_csv("vat201-draft", &draft)
}

#[utoipa::path(tag = "reports", params(RangeQuery), responses((status = 200, description = "Successful Response", body = serde_json::Value)))]
#[get("/api/v1/reports/vat201/pdf")]
async fn vat201_pdf(staff: Staff, query: Query<RangeQuery>) -> Reply {
    let draft = staff
        .run(Require::STAFF, query, |tx, query| {
            vat201::draft_for_viewer(tx, query.from, query.to)
        })
        .await?;
    send_pdf("vat201-draft", &draft)
}

#[utoipa::path(tag = "vat201", responses((status = 200, body = Vec<Vat201PeriodResponse>)))]
#[get("/api/v1/vat201/periods")]
async fn list_periods(staff: Staff) -> Reply {
    ok(staff
        .run(Require::STAFF, (), |tx, ()| vat201::list(tx))
        .await?)
}

#[utoipa::path(tag = "vat201", responses((status = 201, body = Vat201PeriodDetailResponse)))]
#[post("/api/v1/vat201/periods")]
async fn create_period(staff: Staff, body: Json<Vat201PeriodCreate>) -> Reply {
    created(
        staff
            .run(Require::BOOKS_MUTATE, body, |tx, body| {
                vat201::create(tx, body.period_from, body.period_to)
            })
            .await?,
    )
}

#[utoipa::path(tag = "vat201", responses((status = 200, body = inline(Vec<LateVatItem>))))]
#[get("/api/v1/vat201/periods/late-items")]
async fn vat_late_items(staff: Staff) -> Reply {
    ok(staff
        .run(Require::STAFF, (), |tx, ()| vat201::late_items(tx))
        .await?)
}

#[utoipa::path(tag = "vat201", responses((status = 200, body = Vat201PeriodDetailResponse)))]
#[get("/api/v1/vat201/periods/{period_id}")]
async fn get_period(staff: Staff, id: Path<Uuid>) -> Reply {
    ok(staff.run(Require::STAFF, id, vat201::get).await?)
}

#[utoipa::path(tag = "vat201", request_body = ref("#/components/schemas/Vat201PeriodLock"), responses((status = 200, body = Vat201PeriodDetailResponse)))]
#[post("/api/v1/vat201/periods/{period_id}/lock")]
async fn lock_period(staff: Staff, id: Path<Uuid>, body: OptionalJson<Vat201PeriodLock>) -> Reply {
    ok(staff
        .run(Require::BOOKS_MUTATE, (id, body), |tx, (id, body)| {
            vat201::lock(tx, id, body.is_some_and(|body| body.lock_books))
        })
        .await?)
}

#[utoipa::path(tag = "vat201", responses((status = 200, body = Vat201PeriodDetailResponse)))]
#[post("/api/v1/vat201/periods/{period_id}/reopen")]
async fn reopen_period(staff: Staff, id: Path<Uuid>, body: Json<Vat201PeriodReopen>) -> Reply {
    ok(staff
        .run(Require::OWNER, (id, body), |tx, (id, body)| {
            vat201::reopen(tx, id, &body.reason)
        })
        .await?)
}

#[utoipa::path(tag = "vat201", responses((status = 200, description = "Successful Response", body = serde_json::Value)))]
#[get("/api/v1/vat201/periods/{period_id}/csv")]
async fn period_csv(staff: Staff, id: Path<Uuid>) -> Reply {
    let period = staff.run(Require::STAFF, id, vat201::get).await?;
    send_csv("vat201", &period.draft)
}

#[utoipa::path(tag = "vat201", responses((status = 200, description = "Successful Response", body = serde_json::Value)))]
#[get("/api/v1/vat201/periods/{period_id}/pdf")]
async fn period_pdf(staff: Staff, id: Path<Uuid>) -> Reply {
    let period = staff.run(Require::STAFF, id, vat201::get).await?;
    send_pdf("vat201", &period.draft)
}

fn send_csv(prefix: &str, draft: &Vat201Draft) -> Reply {
    download(
        &format!("{prefix}-{}-to-{}.csv", draft.period_from, draft.period_to),
        "text/csv; charset=utf-8",
        build_vat201_csv(draft),
    )
}

fn send_pdf(prefix: &str, draft: &Vat201Draft) -> Reply {
    download(
        &format!("{prefix}-{}-to-{}.pdf", draft.period_from, draft.period_to),
        "application/pdf",
        vat201::print_worksheet(draft)?,
    )
}

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(vat201_draft)
        .service(vat201_csv)
        .service(vat201_pdf)
        .service(list_periods)
        .service(create_period)
        .service(vat_late_items)
        .service(get_period)
        .service(lock_period)
        .service(reopen_period)
        .service(period_csv)
        .service(period_pdf);
}

/// Utoipa's JSON extractor annotation cannot express a directly referenced,
/// optional body or propagate the model's validation rules from input!.
pub(super) fn document_request_constraints(document: &mut utoipa::openapi::OpenApi) {
    use serde_json::json;
    use utoipa::openapi::{RefOr, Schema};

    let Some(components) = &mut document.components else {
        return;
    };
    for (model, property) in [
        ("Vat201PeriodLock", "lock_books"),
        ("Vat201PeriodReopen", "reason"),
    ] {
        if let Some(RefOr::T(Schema::Object(schema))) = components.schemas.get_mut(model)
            && let Some(RefOr::T(Schema::Object(field))) = schema.properties.get_mut(property)
        {
            if model == "Vat201PeriodLock" {
                field.default = Some(json!(false));
            } else {
                field.min_length = Some(1);
                field.max_length = Some(512);
            }
        }
    }
}
