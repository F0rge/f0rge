//! Repeating invoice schedule routes.

use actix_web::{delete, get, patch, post};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use utoipa::openapi::{OpenApi, RefOr};
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Json, OptionalJson, Path},
    input::{FromInput, Patch, digits, ge, gt, le, max_length, min_length, strip},
    reply::{Reply, created, no_content, ok},
    session::Staff,
};
use crate::{
    application::repeating_invoices,
    domain::{
        permissions::Require,
        repeating_invoices::{
            RepeatingInvoiceChange, RepeatingInvoiceDraft, RepeatingInvoiceLine,
            RepeatingInvoiceResponse, RepeatingInvoiceRunResponse,
        },
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_repeating_invoices)
        .service(create_repeating_invoice)
        .service(get_repeating_invoice)
        .service(update_repeating_invoice)
        .service(run_repeating_invoice)
        .service(delete_repeating_invoice);
}

input! {
    #[derive(Debug)]
    pub struct RepeatingInvoiceLineCreate {
        pub description: String, [strip(), min_length(1), max_length(512)];
        pub qty: i32, [gt(0)];
        pub unit_ex_vat: Decimal, [digits(14, 2), gt(0)];
    }
}

impl From<RepeatingInvoiceLineCreate> for RepeatingInvoiceLine {
    fn from(line: RepeatingInvoiceLineCreate) -> Self {
        Self {
            description: line.description,
            qty: line.qty,
            unit_ex_vat: line.unit_ex_vat,
        }
    }
}

input! {
    #[derive(Debug)]
    pub struct RepeatingInvoiceCreate {
        pub customer_id: Uuid;
        pub name: Option<String> = None, [max_length(255)];
        pub day_of_month: i32, [ge(1), le(28)];
        pub next_date: NaiveDate;
        pub end_date: Option<NaiveDate> = None;
        pub lines: Vec<RepeatingInvoiceLineCreate>, [min_length(1)];
    }
}

input! {
    #[derive(Debug)]
    pub struct RepeatingInvoiceUpdate {
        pub customer_id: Option<Uuid> = None;
        pub name: Patch<String>, [max_length(255)];
        pub day_of_month: Option<i32> = None, [ge(1), le(28)];
        pub next_date: Option<NaiveDate> = None;
        pub end_date: Patch<NaiveDate>;
        pub lines: Option<Vec<RepeatingInvoiceLineCreate>> = None, [min_length(1)];
        pub is_active: Option<bool> = None;
    }
}

impl From<RepeatingInvoiceUpdate> for RepeatingInvoiceChange {
    fn from(body: RepeatingInvoiceUpdate) -> Self {
        Self {
            customer_id: body.customer_id,
            name: body.name.into_option(),
            day_of_month: body.day_of_month,
            next_date: body.next_date,
            end_date: body.end_date.into_option(),
            is_active: body.is_active,
            lines: body
                .lines
                .map(|lines| lines.into_iter().map(Into::into).collect()),
        }
    }
}

input! {
    #[derive(Debug)]
    pub struct RepeatingInvoiceRun {
        pub expected_next_date: NaiveDate;
    }
}

/// Use the same nullable JSON Schema as the input decoder and FastAPI.
pub(super) fn document_run_body(document: &mut OpenApi) {
    if let Some(RefOr::T(content)) = document
        .paths
        .paths
        .get_mut("/api/v1/repeating-invoices/{schedule_id}/run")
        .and_then(|path| path.post.as_mut())
        .and_then(|run| run.request_body.as_mut())
        .and_then(|body| match body {
            RefOr::T(body) => body.content.get_mut("application/json"),
            RefOr::Ref(_) => None,
        })
    {
        content.schema = Some(<Option<RepeatingInvoiceRun>>::schema_ref());
    }
}

#[utoipa::path(tag = "repeating-invoices", responses((status = 200, body = Vec<RepeatingInvoiceResponse>)))]
#[get("/api/v1/repeating-invoices")]
async fn list_repeating_invoices(staff: Staff) -> Reply {
    ok(staff
        .run(Require::STAFF, (), |tx, ()| repeating_invoices::list(tx))
        .await?)
}

#[utoipa::path(tag = "repeating-invoices", responses((status = 201, body = RepeatingInvoiceResponse)))]
#[post("/api/v1/repeating-invoices")]
async fn create_repeating_invoice(staff: Staff, body: Json<RepeatingInvoiceCreate>) -> Reply {
    created(
        staff
            .run_steps(Require::BOOKS_MUTATE, body, |steps, body| {
                let id = steps.tx(|tx| {
                    repeating_invoices::create(
                        tx,
                        RepeatingInvoiceDraft {
                            customer_id: body.customer_id,
                            name: body.name,
                            day_of_month: body.day_of_month,
                            next_date: body.next_date,
                            end_date: body.end_date,
                            lines: body.lines.into_iter().map(Into::into).collect(),
                        },
                    )
                })?;
                steps.tx(|tx| repeating_invoices::get(tx, id))
            })
            .await?,
    )
}

#[utoipa::path(tag = "repeating-invoices", responses((status = 200, body = RepeatingInvoiceResponse)))]
#[get("/api/v1/repeating-invoices/{schedule_id}")]
async fn get_repeating_invoice(staff: Staff, schedule_id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::STAFF, schedule_id, repeating_invoices::get)
        .await?)
}

#[utoipa::path(tag = "repeating-invoices", responses((status = 200, body = RepeatingInvoiceResponse)))]
#[patch("/api/v1/repeating-invoices/{schedule_id}")]
async fn update_repeating_invoice(
    staff: Staff,
    schedule_id: Path<Uuid>,
    body: Json<RepeatingInvoiceUpdate>,
) -> Reply {
    ok(staff
        .run_steps(
            Require::BOOKS_MUTATE,
            (schedule_id, body),
            |steps, (id, body)| {
                steps.tx(|tx| repeating_invoices::stage_update(tx, id, body.into()))?;
                steps.tx(|tx| repeating_invoices::get(tx, id))
            },
        )
        .await?)
}

#[utoipa::path(
    tag = "repeating-invoices",
    request_body(content = Option<RepeatingInvoiceRun>, content_type = "application/json"),
    responses((status = 201, body = RepeatingInvoiceRunResponse))
)]
#[post("/api/v1/repeating-invoices/{schedule_id}/run")]
async fn run_repeating_invoice(
    staff: Staff,
    schedule_id: Path<Uuid>,
    body: OptionalJson<RepeatingInvoiceRun>,
) -> Reply {
    created(
        staff
            .run(
                Require::BOOKS_MUTATE,
                (schedule_id, body),
                |tx, (id, body)| {
                    repeating_invoices::run(tx, id, body.map(|body| body.expected_next_date))
                },
            )
            .await?,
    )
}

#[utoipa::path(tag = "repeating-invoices", responses((status = 204, description = "Successful Response")))]
#[delete("/api/v1/repeating-invoices/{schedule_id}")]
async fn delete_repeating_invoice(staff: Staff, schedule_id: Path<Uuid>) -> Reply {
    staff
        .run(
            Require::BOOKS_MUTATE,
            schedule_id,
            repeating_invoices::delete,
        )
        .await?;
    no_content()
}
