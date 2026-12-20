//! Books periods: locking a stretch of dates against postings.

use actix_web::{get, post};
use chrono::NaiveDate;
use serde::Serialize;
use utoipa::ToSchema;
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Json, Path},
    input::{max_length, min_length},
    reply::{Reply, created, ok},
    session::Staff,
};
use crate::{
    application::books_periods,
    domain::{
        books_periods::{BooksPeriod, BooksPeriodEvent, BooksPeriodStatus},
        permissions::Require,
        time::Timestamp,
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_books_periods)
        .service(create_books_period)
        .service(lock_books_through)
        .service(get_books_period)
        .service(lock_books_period)
        .service(reopen_books_period);
}

input! {
    #[derive(Debug)]
    pub struct BooksPeriodCreate {
        pub period_from: NaiveDate;
        pub period_to: NaiveDate;
    }
}

input! {
    #[derive(Debug)]
    pub struct BooksPeriodReopen {
        pub reason: String, [min_length(1), max_length(512)];
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BooksPeriodDetailResponse {
    pub id: Uuid,
    pub period_from: NaiveDate,
    pub period_to: NaiveDate,
    pub status: BooksPeriodStatus,
    pub locked_at: Option<Timestamp>,
    pub locked_by_user_id: Option<Uuid>,
    pub reopen_reason: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub events: Vec<BooksPeriodEvent>,
}

impl From<(BooksPeriod, Vec<BooksPeriodEvent>)> for BooksPeriodDetailResponse {
    fn from((period, events): (BooksPeriod, Vec<BooksPeriodEvent>)) -> Self {
        Self {
            id: period.id,
            period_from: period.period_from,
            period_to: period.period_to,
            status: period.status,
            locked_at: period.locked_at,
            locked_by_user_id: period.locked_by_user_id,
            reopen_reason: period.reopen_reason,
            created_at: period.created_at,
            updated_at: period.updated_at,
            events,
        }
    }
}

#[utoipa::path(tag = "books-periods", responses((status = 200, body = Vec<BooksPeriod>)))]
#[get("/api/v1/books-periods")]
async fn list_books_periods(staff: Staff) -> Reply {
    ok(staff
        .run(Require::STAFF, (), |tx, ()| books_periods::list(tx))
        .await?)
}

#[utoipa::path(tag = "books-periods", responses((status = 201, body = BooksPeriod)))]
#[post("/api/v1/books-periods")]
async fn create_books_period(staff: Staff, body: Json<BooksPeriodCreate>) -> Reply {
    created(
        staff
            .run(Require::BOOKS_MUTATE, body, |tx, body| {
                books_periods::create(tx, body.period_from, body.period_to)
            })
            .await?,
    )
}

#[utoipa::path(tag = "books-periods", responses((status = 200, body = Vec<BooksPeriod>)))]
#[post("/api/v1/books-periods/lock-through")]
async fn lock_books_through(staff: Staff, body: Json<BooksPeriodCreate>) -> Reply {
    ok(staff
        .run(Require::BOOKS_MUTATE, body, |tx, body| {
            let user_id = tx.user_id()?;
            books_periods::lock_through(tx, body.period_from, body.period_to, user_id)
        })
        .await?)
}

#[utoipa::path(
    tag = "books-periods",
    responses((status = 200, body = BooksPeriodDetailResponse))
)]
#[get("/api/v1/books-periods/{period_id}")]
async fn get_books_period(staff: Staff, id: Path<Uuid>) -> Reply {
    let found = staff.run(Require::STAFF, id, books_periods::get).await?;
    ok(BooksPeriodDetailResponse::from(found))
}

#[utoipa::path(tag = "books-periods", responses((status = 200, body = BooksPeriod)))]
#[post("/api/v1/books-periods/{period_id}/lock")]
async fn lock_books_period(staff: Staff, id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::BOOKS_MUTATE, id, |tx, id| {
            let user_id = tx.user_id()?;
            books_periods::lock(tx, id, user_id)
        })
        .await?)
}

#[utoipa::path(tag = "books-periods", responses((status = 200, body = BooksPeriod)))]
#[post("/api/v1/books-periods/{period_id}/reopen")]
async fn reopen_books_period(staff: Staff, id: Path<Uuid>, body: Json<BooksPeriodReopen>) -> Reply {
    ok(staff
        .run(Require::OWNER, (id, body), |tx, (id, body)| {
            let user_id = tx.user_id()?;
            books_periods::reopen(tx, id, user_id, &body.reason)
        })
        .await?)
}
