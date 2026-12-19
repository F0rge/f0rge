//! Shops and warehouses. Lane i-stock adds the bin routes.

use actix_web::{get, patch, post};
use serde::Serialize;
use utoipa::ToSchema;
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Json, Path},
    input::min_length,
    reply::{Reply, created, ok},
    session::Staff,
};
use crate::{
    application::locations,
    domain::{
        locations::{Location, LocationChange, LocationType},
        permissions::Require,
        time::Timestamp,
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_locations)
        .service(create_location)
        .service(update_location);
}

input! {
    #[derive(Debug, ToSchema)]
    pub struct LocationCreate {
        pub name: String, [min_length(1)];
        pub r#type: LocationType;
    }
}

input! {
    #[derive(Debug, ToSchema)]
    pub struct LocationUpdate {
        pub name: Option<String> = None, [min_length(1)];
        pub is_archived: Option<bool> = None;
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct LocationResponse {
    pub id: Uuid,
    pub name: String,
    pub r#type: LocationType,
    pub is_archived: bool,
    #[schema(required)]
    pub archived_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl From<Location> for LocationResponse {
    fn from(location: Location) -> Self {
        Self {
            id: location.id,
            name: location.name,
            r#type: location.kind,
            is_archived: location.is_archived,
            archived_at: location.archived_at,
            created_at: location.created_at,
            updated_at: location.updated_at,
        }
    }
}

#[utoipa::path(tag = "locations", responses((status = 200, body = Vec<LocationResponse>)))]
#[get("/api/v1/locations")]
async fn list_locations(staff: Staff) -> Reply {
    let found = staff
        .run(Require::STAFF, (), |tx, ()| locations::list(tx))
        .await?;
    ok(found
        .into_iter()
        .map(LocationResponse::from)
        .collect::<Vec<_>>())
}

#[utoipa::path(tag = "locations", responses((status = 201, body = LocationResponse)))]
#[post("/api/v1/locations")]
async fn create_location(staff: Staff, body: Json<LocationCreate>) -> Reply {
    let location = staff
        .run(Require::LOCATION_MUTATE, body, |tx, new| {
            locations::create(tx, &new.name, new.r#type)
        })
        .await?;
    created(LocationResponse::from(location))
}

#[utoipa::path(tag = "locations", responses((status = 200, body = LocationResponse)))]
#[patch("/api/v1/locations/{location_id}")]
async fn update_location(staff: Staff, id: Path<Uuid>, body: Json<LocationUpdate>) -> Reply {
    let location = staff
        .run(Require::LOCATION_MUTATE, (id, body), |tx, (id, body)| {
            let change = LocationChange {
                name: body.name,
                is_archived: body.is_archived,
            };
            locations::update(tx, id, &change)
        })
        .await?;
    ok(LocationResponse::from(location))
}
