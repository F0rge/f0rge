//! Liveness. Lane i-release adds `/ready`.

use actix_web::{HttpResponse, get, http::header::CACHE_CONTROL};
use serde_json::json;
use utoipa_actix_web::service_config::ServiceConfig;

use super::reply::Reply;

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(health);
}

#[utoipa::path(tag = "health", responses((status = 200, body = std::collections::HashMap<String, String>)))]
#[get("/api/v1/health")]
async fn health() -> Reply {
    Ok(HttpResponse::Ok()
        .insert_header((CACHE_CONTROL, "no-store"))
        .json(json!({"status": "ok"})))
}
