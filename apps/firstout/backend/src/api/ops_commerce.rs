use actix_web::{HttpRequest, HttpResponse, get, post, put};
use chrono::{DateTime, TimeDelta, Utc};
use serde::Serialize;
use serde_json::Value;
use utoipa::{ToSchema, openapi::schema};
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{At, Json, Path, Query},
    input::{DateInput, Fault, FromInput, Reader, SchemaRef, ge, le, max_length, min_length},
    reply::{Reply, created, ok},
    session::{Public, app_state, header},
    stored_files::BinaryDownload,
    storefront_orders::{
        StorefrontOrderPromise, StorefrontOrderStatusRequest, StorefrontPaidOrder,
    },
};
use crate::{
    application::{ops_commerce, storefront_fulfillment, storefront_orders},
    domain::{
        ops_commerce::{OpsProductsResponse, ProductOptions},
        skus::LAST_PHOTO_SLOT,
        storefront_fulfillment::{FulfillmentEvent, FulfillmentStatus, FulfillmentType},
        storefront_orders::{StorefrontHandoffResponse, StorefrontOrderStatusResponse},
        time::Timestamp,
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_products)
        .service(product_photo)
        .service(checkout_safety)
        .service(order_statuses)
        .service(accept_paid_order)
        .service(replace_stock_requests)
        .service(list_fulfillment_events)
        .service(acknowledge_fulfillment_events);
}

pub(super) fn machine_request(req: &HttpRequest) -> ops_commerce::MachineRequest {
    // Match Request.url.hostname, using the received Host authority without proxy headers.
    let host = header(req, "host")
        .and_then(|value| value.parse::<actix_web::http::uri::Authority>().ok())
        .map(|authority| authority.host().to_ascii_lowercase())
        .or_else(|| req.uri().host().map(str::to_ascii_lowercase))
        .unwrap_or_default();
    ops_commerce::MachineRequest {
        authorization: header(req, "authorization"),
        company_header: header(req, "x-ops-company-id"),
        host,
    }
}

input! {
    pub struct ProductsQuery {
        pub catalogue_version: i64 = 1, [ge(1), le(2)];
        pub include_setting_photo: bool = false;
        pub include_detail_photo: bool = false;
        pub include_second_detail_photo: bool = false;
        pub include_swatch: bool = false;
        pub include_sell_rules: bool = false;
        pub include_shop_subcategory: bool = false;
    }
}

impl From<ProductsQuery> for ProductOptions {
    fn from(query: ProductsQuery) -> Self {
        Self {
            catalogue_version: query.catalogue_version,
            include_setting_photo: query.include_setting_photo,
            include_detail_photo: query.include_detail_photo,
            include_second_detail_photo: query.include_second_detail_photo,
            include_swatch: query.include_swatch,
            include_sell_rules: query.include_sell_rules,
            include_shop_subcategory: query.include_shop_subcategory,
        }
    }
}

input! {
    pub struct PhotoQuery {
        pub slot: i64 = 1, [ge(1), le(LAST_PHOTO_SLOT)];
    }
}

input! {
    pub struct EventQuery {
        pub limit: i64 = 100;
    }
}

/// Home turns it into a shop day, so a date it cannot convert must not be stored.
#[derive(Debug)]
pub struct StockRequestTime(DateTime<Utc>);

const YEAR_2020: i64 = 1_577_836_800;

impl FromInput for StockRequestTime {
    type Inner = Self;

    fn schema_ref() -> SchemaRef {
        DateInput::schema_ref()
    }

    fn read(
        value: &Value,
        reader: &mut Reader,
        rule: &dyn Fn(Self) -> Result<Self, Fault>,
    ) -> Option<Self> {
        let at = DateInput::read(value, reader, &Ok)?.to_utc();
        // The shop's clock may run a little ahead.
        let latest = reader.now + TimeDelta::hours(1);
        let plausible = if at.timestamp() < YEAR_2020 || at > latest {
            Err(Fault::value_error("oldest_at must be between 2020 and now"))
        } else {
            rule(Self(at))
        };
        plausible.map_err(|fault| reader.refuse(value, fault)).ok()
    }
}

input! {
    #[derive(Debug)]
    pub struct StorefrontStockRequest {
        pub source_sku_id: Uuid;
        pub waiting: i64, [ge(1), le(1_000_000)];
        pub oldest_at: StockRequestTime;
    }
    strict
}

input! {
    pub struct StorefrontStockRequestsUpdate {
        pub items: Vec<StorefrontStockRequest>, [max_length(5000), each_product_once];
    }
    strict
}

fn each_product_once(
    items: Vec<StorefrontStockRequest>,
) -> Result<Vec<StorefrontStockRequest>, Fault> {
    if !ops_commerce::distinct_skus(items.iter().map(|item| item.source_sku_id)) {
        return Err(Fault::value_error("Each product can be reported once"));
    }
    Ok(items)
}

#[derive(Serialize, ToSchema)]
pub struct StorefrontStockRequestsResponse {
    products: usize,
}

#[derive(Serialize, ToSchema)]
pub struct StorefrontCheckoutSafetyResponse {
    checkout_allowed: bool,
    reason: Option<String>,
    #[schema(schema_with = always_true)]
    paid_recovery_retained: bool,
}

fn always_true() -> schema::Object {
    schema::ObjectBuilder::new()
        .schema_type(schema::Type::Boolean)
        .enum_values(Some([true]))
        .build()
}

input! {
    pub struct StorefrontFulfillmentEventAck {
        pub event_ids: Vec<Uuid>, [min_length(1), max_length(500)];
    }
    strict
}

#[derive(Serialize, ToSchema)]
pub struct StorefrontFulfillmentEventAckResponse {
    acknowledged: i64,
}

#[derive(Serialize, ToSchema)]
#[serde(deny_unknown_fields)] // Only for the schema: Python's model is strict.
pub struct StorefrontFulfillmentEvent {
    event_id: Uuid,
    company_id: Uuid,
    #[schema(min_length = 1, max_length = 255)]
    external_order_id: String,
    #[schema(exclusive_minimum = 0)]
    revision: i32,
    fulfillment_type: FulfillmentType,
    status: FulfillmentStatus,
    #[schema(value_type = Option<StorefrontOrderPromise>)]
    fulfillment_promise: Option<Value>,
    occurred_at: Timestamp,
}

impl From<FulfillmentEvent> for StorefrontFulfillmentEvent {
    fn from(event: FulfillmentEvent) -> Self {
        Self {
            event_id: event.id,
            company_id: event.company_id,
            external_order_id: event.external_order_id,
            revision: event.revision,
            fulfillment_type: event.fulfillment_type,
            status: event.status,
            fulfillment_promise: event.fulfillment_promise,
            occurred_at: event.occurred_at,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct StorefrontFulfillmentEventList {
    items: Vec<StorefrontFulfillmentEvent>,
}

#[utoipa::path(tag = "ops-commerce", params(ProductsQuery,
    ("authorization" = Option<String>, Header), ("x-ops-company-id" = Option<String>, Header)),
    responses((status = 200, body = OpsProductsResponse)))]
#[get("/api/v1/ops-commerce/v1/products")]
async fn list_products(public: Public, request: HttpRequest, query: Query<ProductsQuery>) -> Reply {
    let caller = machine_request(&request);
    ok(public
        .run(query, move |state, query| {
            ops_commerce::machine(state, &caller, |tx, company| {
                ops_commerce::products(tx, company, query.into())
            })
        })
        .await?)
}

#[utoipa::path(tag = "ops-commerce", params(("source_sku_id" = Uuid, Path), PhotoQuery,
    ("authorization" = Option<String>, Header), ("x-ops-company-id" = Option<String>, Header)),
    responses((status = 200, body = inline(BinaryDownload), content_type = "image/jpeg")))]
#[get("/api/v1/ops-commerce/v1/products/{source_sku_id}/photo")]
async fn product_photo(
    public: Public,
    request: HttpRequest,
    source_sku_id: Path<Uuid>,
    query: Query<PhotoQuery>,
) -> Reply {
    let caller = machine_request(&request);
    let bytes = public
        .run((source_sku_id, query), move |state, (sku, query)| {
            ops_commerce::machine(state, &caller, |tx, company| {
                ops_commerce::product_photo(tx, company, sku, query.slot)
            })
        })
        .await?;
    Ok(HttpResponse::Ok()
        .content_type("image/jpeg")
        .insert_header(("Cache-Control", "no-store"))
        .body(bytes))
}

#[utoipa::path(tag = "ops-commerce", params(
    ("authorization" = Option<String>, Header), ("x-ops-company-id" = Option<String>, Header)),
    responses((status = 200, body = StorefrontCheckoutSafetyResponse)))]
#[get("/api/v1/ops-commerce/v1/checkout-safety")]
async fn checkout_safety(public: Public, request: HttpRequest) -> Reply {
    let caller = machine_request(&request);
    public
        .run((), move |state, ()| {
            ops_commerce::machine(state, &caller, |_, _| Ok(()))
        })
        .await?;
    ok(StorefrontCheckoutSafetyResponse {
        checkout_allowed: true,
        reason: None,
        paid_recovery_retained: true,
    })
}

#[utoipa::path(tag = "ops-commerce", params(
    ("authorization" = Option<String>, Header), ("x-ops-company-id" = Option<String>, Header)),
    request_body = StorefrontOrderStatusRequest, responses((status = 200, body = StorefrontOrderStatusResponse)))]
#[post("/api/v1/ops-commerce/v1/orders/status")]
async fn order_statuses(
    public: Public,
    request: HttpRequest,
    body: Json<StorefrontOrderStatusRequest>,
) -> Reply {
    let caller = machine_request(&request);
    ok(public
        .run(body, move |state, body| {
            ops_commerce::machine(state, &caller, |tx, company| {
                storefront_orders::statuses(tx, company, body.external_order_ids)
            })
        })
        .await?)
}

#[utoipa::path(tag = "ops-commerce", params(
    ("authorization" = Option<String>, Header), ("x-ops-company-id" = Option<String>, Header)),
    request_body = StorefrontPaidOrder, responses((status = 200, body = StorefrontHandoffResponse)))]
#[post("/api/v1/ops-commerce/v1/orders")]
async fn accept_paid_order(
    public: Public,
    request: HttpRequest,
    body: Json<StorefrontPaidOrder>,
) -> Reply {
    let caller = machine_request(&request);
    let (result, acceptance) = public
        .run(body, move |state, body| {
            storefront_orders::accept(state, &caller, body.payload()?)
        })
        .await?;
    match acceptance {
        storefront_orders::Acceptance::New => created(result),
        storefront_orders::Acceptance::Replay => ok(result),
        storefront_orders::Acceptance::Incomplete => Ok(HttpResponse::Accepted().json(result)),
    }
}

#[utoipa::path(tag = "ops-commerce", params(
    ("authorization" = Option<String>, Header), ("x-ops-company-id" = Option<String>, Header)),
    request_body = StorefrontStockRequestsUpdate, responses((status = 200, body = StorefrontStockRequestsResponse)))]
#[put("/api/v1/ops-commerce/v1/stock-requests")]
async fn replace_stock_requests(
    public: Public,
    request: HttpRequest,
    body: Json<StorefrontStockRequestsUpdate>,
) -> Reply {
    let caller = machine_request(&request);
    let body = At {
        now: app_state(&request)?.ports().clock.now(),
        input: body,
    };
    let products = public
        .run(body, move |state, body| {
            let items: Vec<_> = body
                .items
                .into_iter()
                .map(|item| ops_commerce::StockRequest {
                    sku: item.source_sku_id,
                    waiting: item.waiting,
                    oldest: item.oldest_at.0,
                })
                .collect();
            ops_commerce::replace_stock_requests(state, &caller, &items)
        })
        .await?;
    ok(StorefrontStockRequestsResponse { products })
}

#[utoipa::path(tag = "ops-commerce", params(EventQuery,
    ("authorization" = Option<String>, Header), ("x-ops-company-id" = Option<String>, Header)),
    responses((status = 200, body = StorefrontFulfillmentEventList)))]
#[get("/api/v1/ops-commerce/v1/fulfillment-events")]
async fn list_fulfillment_events(
    public: Public,
    request: HttpRequest,
    query: Query<EventQuery>,
) -> Reply {
    let caller = machine_request(&request);
    let events = public
        .run(query, move |state, query| {
            ops_commerce::machine(state, &caller, |tx, company| {
                storefront_fulfillment::pending_for_company(tx, company, query.limit.clamp(1, 500))
            })
        })
        .await?;
    ok(StorefrontFulfillmentEventList {
        items: events.into_iter().map(Into::into).collect(),
    })
}

#[utoipa::path(tag = "ops-commerce", params(
    ("authorization" = Option<String>, Header), ("x-ops-company-id" = Option<String>, Header)),
    request_body = StorefrontFulfillmentEventAck, responses((status = 200, body = StorefrontFulfillmentEventAckResponse)))]
#[post("/api/v1/ops-commerce/v1/fulfillment-events/ack")]
async fn acknowledge_fulfillment_events(
    public: Public,
    request: HttpRequest,
    body: Json<StorefrontFulfillmentEventAck>,
) -> Reply {
    let caller = machine_request(&request);
    let acknowledged = public
        .run(body, move |state, body| {
            ops_commerce::machine(state, &caller, |tx, company| {
                storefront_fulfillment::acknowledge(tx, company, &body.event_ids)
            })
        })
        .await?;
    ok(StorefrontFulfillmentEventAckResponse { acknowledged })
}
