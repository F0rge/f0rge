//! Books workspace and account ledger report routes.

use actix_web::get;
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Path, Query},
    reply::{Reply, ok},
    reports::RangeQuery,
    session::Staff,
};
use crate::{
    application::{books_reports, vat201},
    domain::{
        books_reports::{AccountLedger, BooksLedger, PreLockSummary, VatSources},
        permissions::Require,
    },
};

#[utoipa::path(tag = "reports", params(RangeQuery), responses((status = 200, body = BooksLedger)))]
#[get("/api/v1/reports/ledger")]
async fn books_ledger(staff: Staff, query: Query<RangeQuery>) -> Reply {
    ok(staff
        .snapshot()
        .run(Require::STAFF, query, |tx, query| {
            books_reports::ledger(tx, query.from, query.to)
        })
        .await?)
}

#[utoipa::path(tag = "accounts", params(RangeQuery), responses((status = 200, body = AccountLedger)))]
#[get("/api/v1/accounts/{account_id}/ledger")]
async fn account_ledger(staff: Staff, id: Path<Uuid>, query: Query<RangeQuery>) -> Reply {
    ok(staff
        .snapshot()
        .run(Require::STAFF, (id, query), |tx, (id, query)| {
            books_reports::account_ledger(tx, id, query.from, query.to)
        })
        .await?)
}

#[utoipa::path(tag = "reports", params(RangeQuery), responses((status = 200, body = PreLockSummary)))]
#[get("/api/v1/reports/pre-lock")]
async fn books_pre_lock(staff: Staff, query: Query<RangeQuery>) -> Reply {
    ok(staff
        .run(Require::STAFF, query, |tx, query| {
            books_reports::pre_lock(tx, query.from, query.to)
        })
        .await?)
}

#[utoipa::path(tag = "reports", responses((status = 200, body = VatSources)))]
#[get("/api/v1/reports/vat-sources/{period_id}")]
async fn vat_period_sources(staff: Staff, period: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::STAFF, period, vat201::vat_sources)
        .await?)
}

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(account_ledger)
        .service(books_ledger)
        .service(books_pre_lock)
        .service(vat_period_sources);
}
