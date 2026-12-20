use crate::domain::text_enum::TextEnum;
use actix_web::{get, patch, post};
use chrono::NaiveDate;
use serde_json::json;
use utoipa::openapi::{OpenApi, Ref, RefOr};
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Json, OptionalJson, PageQuery, Path, Query},
    input::{Fault, ge},
    reply::{Reply, created, ok},
    session::Staff,
};
use crate::{
    application::deliveries::{self, Transition},
    domain::{
        deliveries::{
            DeliveryDraft, DeliveryFilter, DeliveryListItem, DeliveryResponse, DeliverySource,
            DeliverySourceType, DeliveryStatus,
        },
        page::Page,
        permissions::Require,
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_deliveries)
        .service(create_delivery)
        .service(get_delivery)
        .service(pack_delivery)
        .service(load_delivery)
        .service(patch_delivery_tracking)
        .service(complete_delivery)
        .service(cancel_delivery);
}

/// FastAPI describes the omitted-body default as an empty object, without a null branch.
/// The ordinary extractor still lets HTTP clients send JSON null as an absent body.
pub(super) fn document_optional_bodies(document: &mut OpenApi) {
    for (path, model) in [
        ("/api/v1/deliveries/{delivery_id}/pack", "DeliveryPack"),
        (
            "/api/v1/deliveries/{delivery_id}/complete",
            "DeliveryComplete",
        ),
    ] {
        let body = document
            .paths
            .paths
            .get_mut(path)
            .and_then(|path| path.post.as_mut())
            .and_then(|operation| operation.request_body.as_mut());
        if let Some(RefOr::T(body)) = body
            && let Some(RefOr::T(content)) = body.content.get_mut("application/json")
        {
            let mut reference = Ref::from_schema_name(model);
            reference.default = Some(json!({}));
            content.schema = Some(reference.into());
        }
    }
}

input! {
    pub struct DeliveryCreate {
        pub source_type: DeliverySourceType;
        pub invoice_id: Option<Uuid> = None;
        pub layby_id: Option<Uuid> = None;
        pub sales_order_id: Option<Uuid> = None;
        pub location_id: Uuid;
        pub notes: Option<String> = None;
        pub carton_count: Option<i64> = None, [ge(0)];
    } check delivery_source
}

fn delivery_source(body: &DeliveryCreate) -> Result<(), Fault> {
    let source = body.source_type;
    let valid = match (body.invoice_id, body.layby_id, body.sales_order_id) {
        (Some(_), None, None) => source == DeliverySourceType::Invoice,
        (None, Some(_), None) => source == DeliverySourceType::Layby,
        (None, None, Some(_)) => source == DeliverySourceType::SalesOrder,
        _ => false,
    };
    if !valid {
        return Err(Fault::value_error(format!(
            "{} source requires {}_id only",
            source.as_str(),
            source.as_str()
        )));
    }
    Ok(())
}

impl DeliveryCreate {
    fn into_draft(self) -> DeliveryDraft {
        let source = match self.source_type {
            DeliverySourceType::Invoice => {
                DeliverySource::Invoice(self.invoice_id.expect("validated invoice source"))
            }
            DeliverySourceType::Layby => {
                DeliverySource::Layby(self.layby_id.expect("validated layby source"))
            }
            DeliverySourceType::SalesOrder => {
                DeliverySource::SalesOrder(self.sales_order_id.expect("validated order source"))
            }
        };
        // The legacy create endpoint validates carton_count and saves it only on pack.
        DeliveryDraft {
            source,
            location_id: self.location_id,
            notes: self.notes,
        }
    }
}

input! {
    pub struct DeliveryPack {
        pub carton_count: Option<i32> = None, [ge(0)];
    }
}

input! {
    pub struct DeliveryTrackingUpdate {
        pub tracking_number: Option<String> = None;
        pub carrier: Option<String> = None;
    }
}

input! {
    pub struct DeliveryComplete {
        pub delivery_date: Option<NaiveDate> = None;
        pub tracking_number: Option<String> = None;
        pub carrier: Option<String> = None;
    }
}

input! {
    pub struct DeliveryListQuery {
        pub status: Option<DeliveryStatus> = None;
        pub line_sku_id: Option<Uuid> = None;
        pub line_description: Option<String> = None;
    }
}

type DeliveryPage = Page<DeliveryListItem>;

#[utoipa::path(tag = "deliveries", params(PageQuery, DeliveryListQuery), responses((status = 200, body = DeliveryPage)))]
#[get("/api/v1/deliveries")]
async fn list_deliveries(
    staff: Staff,
    page: Query<PageQuery>,
    query: Query<DeliveryListQuery>,
) -> Reply {
    ok(staff
        .run(Require::STAFF, (page, query), |tx, (page, query)| {
            deliveries::list(
                tx,
                &page.into(),
                &DeliveryFilter {
                    status: query.status,
                    line_sku_id: query.line_sku_id,
                    line_description: query.line_description,
                },
            )
        })
        .await?)
}

#[utoipa::path(tag = "deliveries", responses((status = 201, body = DeliveryResponse)))]
#[post("/api/v1/deliveries")]
async fn create_delivery(staff: Staff, input: Json<DeliveryCreate>) -> Reply {
    created(
        staff
            .run(Require::DELIVERIES_MUTATE, input, |tx, body| {
                deliveries::create(tx, body.into_draft(), tx.user_id()?)
            })
            .await?,
    )
}

#[utoipa::path(tag = "deliveries", responses((status = 200, body = DeliveryResponse)))]
#[get("/api/v1/deliveries/{delivery_id}")]
async fn get_delivery(staff: Staff, delivery_id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::STAFF, delivery_id, deliveries::get)
        .await?)
}

#[utoipa::path(tag = "deliveries", request_body = Option<DeliveryPack>, responses((status = 200, body = DeliveryResponse)))]
#[post("/api/v1/deliveries/{delivery_id}/pack")]
async fn pack_delivery(
    staff: Staff,
    delivery_id: Path<Uuid>,
    input: OptionalJson<DeliveryPack>,
) -> Reply {
    ok(staff
        .run(
            Require::DELIVERIES_MUTATE,
            (delivery_id, input),
            |tx, (id, body)| {
                deliveries::transition(
                    tx,
                    id,
                    Transition::Pack(body.and_then(|body| body.carton_count)),
                )
            },
        )
        .await?)
}

#[utoipa::path(tag = "deliveries", responses((status = 200, body = DeliveryResponse)))]
#[post("/api/v1/deliveries/{delivery_id}/load")]
async fn load_delivery(staff: Staff, delivery_id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::DELIVERIES_MUTATE, delivery_id, |tx, id| {
            deliveries::transition(tx, id, Transition::Load)
        })
        .await?)
}

#[utoipa::path(tag = "deliveries", responses((status = 200, body = DeliveryResponse)))]
#[patch("/api/v1/deliveries/{delivery_id}/tracking")]
async fn patch_delivery_tracking(
    staff: Staff,
    delivery_id: Path<Uuid>,
    input: Json<DeliveryTrackingUpdate>,
) -> Reply {
    ok(staff
        .run(
            Require::DELIVERIES_MUTATE,
            (delivery_id, input),
            |tx, (id, body)| {
                deliveries::update_tracking(tx, id, body.tracking_number, body.carrier)
            },
        )
        .await?)
}

#[utoipa::path(tag = "deliveries", request_body = Option<DeliveryComplete>, responses((status = 200, body = DeliveryResponse)))]
#[post("/api/v1/deliveries/{delivery_id}/complete")]
async fn complete_delivery(
    staff: Staff,
    delivery_id: Path<Uuid>,
    input: OptionalJson<DeliveryComplete>,
) -> Reply {
    ok(staff
        .run(
            Require::DELIVERIES_MUTATE,
            (delivery_id, input),
            |tx, (id, body)| {
                let (date, tracking, carrier) = body
                    .map(|body| (body.delivery_date, body.tracking_number, body.carrier))
                    .unwrap_or_default();
                deliveries::transition(
                    tx,
                    id,
                    Transition::Complete {
                        date,
                        tracking,
                        carrier,
                    },
                )
            },
        )
        .await?)
}

#[utoipa::path(tag = "deliveries", responses((status = 200, body = DeliveryResponse)))]
#[post("/api/v1/deliveries/{delivery_id}/cancel")]
async fn cancel_delivery(staff: Staff, delivery_id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::DELIVERIES_MUTATE, delivery_id, |tx, id| {
            deliveries::transition(tx, id, Transition::Cancel)
        })
        .await?)
}
