use actix_web::get;
use utoipa_actix_web::service_config::ServiceConfig;

use super::{
    extract::Query,
    input::min_length,
    reply::{Reply, ok},
    session::Staff,
};
use crate::{
    application::search as service,
    domain::{permissions::Require, search::SearchResponse},
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(search);
}

input! {
    #[derive(Debug)]
    struct SearchQuery {
        pub q: String, [min_length(1)];
    }
}

#[utoipa::path(tag = "search", params(SearchQuery), responses((status = 200, body = SearchResponse)))]
#[get("/api/v1/search")]
async fn search(staff: Staff, query: Query<SearchQuery>) -> Reply {
    ok(staff
        .run(Require::STAFF, query, |tx, query| {
            service::search(tx, &query.q)
        })
        .await?)
}
