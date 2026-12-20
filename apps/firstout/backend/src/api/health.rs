//! Liveness and readiness.

use std::time::Duration;

use actix_web::{HttpResponse, get, http::header::CACHE_CONTROL, rt::time::timeout};
use serde_json::json;
use utoipa_actix_web::service_config::ServiceConfig;

use super::{reply::Reply, session::Public};
use crate::application::release;

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(health).service(ready);
}

#[utoipa::path(tag = "health", responses((status = 200, body = std::collections::HashMap<String, String>)), extensions(("x-firstout-no-validation" = json!(true))))]
#[get("/api/v1/health")]
async fn health() -> Reply {
    Ok(HttpResponse::Ok()
        .insert_header((CACHE_CONTROL, "no-store"))
        .json(json!({"status": "ok"})))
}

/// Public, so a refusal never says why.
#[utoipa::path(tag = "health", responses((status = 200, body = serde_json::Value)), extensions(("x-firstout-no-validation" = json!(true))))]
#[get("/api/v1/ready")]
async fn ready(public: Public) -> Reply {
    let check = public.run((), |state, ()| release::check_readiness(state));
    let mut answer = match timeout(Duration::from_secs(5), check).await {
        Ok(Ok(Some(facts))) => HttpResponse::Ok().json(facts),
        _ => HttpResponse::ServiceUnavailable().json(json!({"status": "unavailable"})),
    };
    answer.headers_mut().insert(
        CACHE_CONTROL,
        actix_web::http::header::HeaderValue::from_static("no-store"),
    );
    Ok(answer)
}
