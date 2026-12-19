use actix_web::get;
use utoipa_actix_web::service_config::ServiceConfig;

use super::{
    extract::{PageQuery, Query},
    records::{RecordListPage, RecordListPageQuery},
    reply::{Reply, ok},
    session::Staff,
};
use crate::{
    application::audit,
    domain::{
        audit::{AuditEventItem, AuditSource},
        permissions::Require,
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_audit_events);
}

input! {
    #[derive(Debug)]
    struct AuditQuery {
        pub source: Option<AuditSource> = None;
    }
}

type AuditPage = RecordListPage<AuditEventItem>;

#[utoipa::path(tag = "audit", params(AuditQuery, RecordListPageQuery), responses((status = 200, body = AuditPage)))]
#[get("/api/v1/audit/events")]
async fn list_audit_events(
    staff: Staff,
    query: Query<AuditQuery>,
    page: Query<PageQuery>,
) -> Reply {
    ok(staff
        .run(Require::STAFF, (query, page), |tx, (query, page)| {
            audit::list_events(tx, Some(&page.into()), query.source)
        })
        .await?)
}
