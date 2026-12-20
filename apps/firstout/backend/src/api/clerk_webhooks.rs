//! Clerk's webhook. The sender proves itself with a signature over the body.

use actix_web::{
    HttpRequest, HttpResponse, post,
    web::{BytesMut, Payload},
};
use futures_util::StreamExt;
use serde_json::json;
use utoipa_actix_web::service_config::ServiceConfig;

use super::{
    reply::{Reply, ok},
    session::{Public, header},
};
use crate::{
    application::clerk_webhooks,
    domain::{clerk_webhooks::Delivery, error::Error},
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(clerk_webhook);
}

const MAX_EVENT: usize = 1_000_000;

#[utoipa::path(tag = "webhooks", responses((status = 200, body = std::collections::BTreeMap<String, Value>)), extensions(("x-firstout-no-validation" = json!(true))))]
#[post("/api/v1/webhooks/clerk")]
async fn clerk_webhook(public: Public, req: HttpRequest, mut payload: Payload) -> Reply {
    let mut body = BytesMut::new();
    while let Some(chunk) = payload.next().await {
        let chunk = chunk.map_err(|_| Error::validation("There was an error parsing the body"))?;
        // Stops reading at the limit: the sender is not known yet.
        if body.len() + chunk.len() > MAX_EVENT {
            return Ok(HttpResponse::PayloadTooLarge().json(json!({"detail": "Webhook too large"})));
        }
        body.extend_from_slice(&chunk);
    }
    // Svix sends both spellings. Python reads the event ID from the first one only.
    let either = |name: &str| {
        header(&req, &format!("svix-{name}"))
            .or_else(|| header(&req, &format!("webhook-{name}")))
            .unwrap_or_default()
    };
    let delivery = Delivery {
        id: either("id"),
        timestamp: either("timestamp"),
        signature: either("signature"),
    };
    let outcome = public
        .run((), move |state, ()| {
            clerk_webhooks::receive(state, &delivery, &body)
        })
        .await?;
    ok(json!({"status": outcome}))
}
