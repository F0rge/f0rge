use std::collections::BTreeSet;

use actix_web::{HttpRequest, get, post};
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Json, Path, Query},
    input::{DateInput, Fault, gt, le, max_length, min_length, pattern},
    ops_commerce::{EventQuery, machine_request},
    reply::{Reply, ok},
    session::{Public, Staff},
    storefront_orders::StorefrontCurrency,
};
use crate::{
    application::{ops_commerce, storefront_refunds},
    domain::{
        permissions::Require,
        storefront_refunds::workflow::{
            DispatchStatus, EventSource, ProviderEvent, ProviderOutcome, RefundRequest,
            StorefrontRefundCommandList, StorefrontRefundProviderEventResponse,
            StorefrontRefundResponse, StorefrontRefundStatusResponse,
        },
        text_enum::TextEnum,
        time::Timestamp,
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_refund_commands)
        .service(record_refund_dispatch_outcome)
        .service(record_refund_event)
        .service(get_storefront_refunds)
        .service(request_storefront_refund);
}

input! {
    pub struct StorefrontRefundLineSelection {
        pub external_line_id: String, [min_length(1), max_length(255)];
        pub quantity: i64, [gt(0), le(10000)];
    }
    strict
}

input! {
    pub struct StorefrontRefundRequest {
        pub idempotency_key: Uuid;
        pub amount_minor: Option<i64> = None, [gt(0)];
        pub selected_lines: Option<Vec<StorefrontRefundLineSelection>> = None, [min_length(1), max_length(100)];
        pub cancel_order: bool = false;
    }
    strict check exactly_one_selection
}

fn exactly_one_selection(request: &StorefrontRefundRequest) -> Result<(), Fault> {
    if request.amount_minor.is_some() == request.selected_lines.is_some() {
        return Err(Fault::value_error(
            "Provide exactly one of amount_minor or selected_lines",
        ));
    }
    if let Some(lines) = &request.selected_lines {
        let mut ids = BTreeSet::new();
        if !lines.iter().all(|line| ids.insert(&line.external_line_id)) {
            return Err(Fault::value_error(
                "Selected Storefront line identities must be unique",
            ));
        }
    }
    Ok(())
}

impl From<StorefrontRefundRequest> for RefundRequest {
    fn from(body: StorefrontRefundRequest) -> Self {
        Self {
            idempotency_key: body.idempotency_key,
            amount_minor: body.amount_minor,
            selected_lines: body
                .selected_lines
                .into_iter()
                .flatten()
                .map(|line| (line.external_line_id, line.quantity))
                .collect(),
            cancel_order: body.cancel_order,
        }
    }
}

input! {
    pub struct StorefrontRefundDispatchOutcome {
        pub status: DispatchStatus;
        pub failure_code: Option<String> = None, [max_length(64)];
    }
    strict
}

input! {
    pub struct StorefrontRefundProviderEvent {
        pub request_id: Option<Uuid> = None;
        pub provider_refund_id: String, [min_length(1), max_length(128)];
        pub webhook_id: Option<String> = None, [max_length(200)];
        pub event_source: EventSource;
        pub referenced_capture_id: String, [min_length(1), max_length(128)];
        pub event_timestamp: DateInput;
        pub amount_minor: i64, [gt(0)];
        pub currency_code: StorefrontCurrency;
        pub result_code: String, [min_length(1), max_length(32)];
        pub outcome: ProviderOutcome;
        pub canonical_sha256: String, [canonical_sha256];
        pub signature_verified: bool;
    }
    strict
}

fn canonical_sha256(value: String) -> Result<String, Fault> {
    pattern(value, "^[a-f0-9]{64}$", |text| {
        text.len() == 64 && text.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
    })
}

impl From<StorefrontRefundProviderEvent> for ProviderEvent {
    fn from(body: StorefrontRefundProviderEvent) -> Self {
        Self {
            request_id: body.request_id,
            provider_refund_id: body.provider_refund_id,
            webhook_id: body.webhook_id,
            source: body.event_source,
            referenced_capture_id: body.referenced_capture_id,
            timestamp: Timestamp::from(body.event_timestamp.to_utc()),
            amount_minor: body.amount_minor,
            currency_code: body.currency_code.as_str().into(),
            result_code: body.result_code,
            outcome: body.outcome,
            canonical_sha256: body.canonical_sha256,
            signature_verified: body.signature_verified,
        }
    }
}

#[utoipa::path(tag = "storefront-orders", params(("handoff_id" = Uuid, Path)), request_body = StorefrontRefundRequest,
    responses((status = 200, body = StorefrontRefundResponse)))]
#[post("/api/v1/storefront/orders/{handoff_id}/refunds")]
async fn request_storefront_refund(
    staff: Staff,
    handoff_id: Path<Uuid>,
    body: Json<StorefrontRefundRequest>,
) -> Reply {
    ok(staff
        .run(
            Require::STOREFRONT_REFUNDS,
            (handoff_id, body),
            |tx, (id, body)| storefront_refunds::request(tx, id, body.into()),
        )
        .await?)
}

#[utoipa::path(tag = "storefront-orders", params(("handoff_id" = Uuid, Path)),
    responses((status = 200, body = StorefrontRefundStatusResponse)))]
#[get("/api/v1/storefront/orders/{handoff_id}/refunds")]
async fn get_storefront_refunds(staff: Staff, handoff_id: Path<Uuid>) -> Reply {
    ok(staff
        .run(
            Require::STOREFRONT_REFUNDS,
            handoff_id,
            storefront_refunds::status,
        )
        .await?)
}

#[utoipa::path(tag = "ops-commerce", params(EventQuery,
    ("authorization" = Option<String>, Header), ("x-ops-company-id" = Option<String>, Header)),
    responses((status = 200, body = StorefrontRefundCommandList)))]
#[get("/api/v1/ops-commerce/v1/refund-commands")]
async fn list_refund_commands(
    public: Public,
    request: HttpRequest,
    query: Query<EventQuery>,
) -> Reply {
    let caller = machine_request(&request);
    ok(public
        .run(query, move |state, query| {
            ops_commerce::machine(state, &caller, |tx, company| {
                storefront_refunds::commands(tx, company, query.limit.clamp(1, 500))
            })
        })
        .await?)
}

#[utoipa::path(tag = "ops-commerce", params(("request_id" = Uuid, Path),
    ("authorization" = Option<String>, Header), ("x-ops-company-id" = Option<String>, Header)),
    request_body = StorefrontRefundDispatchOutcome, responses((status = 200, body = StorefrontRefundResponse)))]
#[post("/api/v1/ops-commerce/v1/refund-commands/{request_id}/outcome")]
async fn record_refund_dispatch_outcome(
    public: Public,
    request: HttpRequest,
    request_id: Path<Uuid>,
    body: Json<StorefrontRefundDispatchOutcome>,
) -> Reply {
    let caller = machine_request(&request);
    ok(public
        .run((request_id, body), move |state, (id, body)| {
            ops_commerce::machine(state, &caller, |tx, company| {
                storefront_refunds::dispatch(tx, company, id, body.status, body.failure_code)
            })
        })
        .await?)
}

#[utoipa::path(tag = "ops-commerce", params(
    ("authorization" = Option<String>, Header), ("x-ops-company-id" = Option<String>, Header)),
    request_body = StorefrontRefundProviderEvent, responses((status = 200, body = StorefrontRefundProviderEventResponse)))]
#[post("/api/v1/ops-commerce/v1/refund-events")]
async fn record_refund_event(
    public: Public,
    request: HttpRequest,
    body: Json<StorefrontRefundProviderEvent>,
) -> Reply {
    let caller = machine_request(&request);
    ok(public
        .run(body, move |state, body| {
            storefront_refunds::record_event(state, &caller, body.into())
        })
        .await?)
}
