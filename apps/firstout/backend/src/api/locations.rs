//! Shops and warehouses, and the bins inside them.

use actix_web::{get, patch, post};
use serde::Serialize;
use utoipa::ToSchema;
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Json, Path},
    input::{ge, le, max_length, min_length},
    reply::{Reply, created, ok},
    session::Staff,
};
use crate::{
    application::{location_bins, locations},
    domain::{
        location_bins::{BinChange, LocationBin},
        locations::{Location, LocationChange, LocationType},
        permissions::Require,
        time::Timestamp,
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_locations)
        .service(create_location)
        .service(update_location)
        .service(list_location_bins)
        .service(create_location_bin)
        .service(generate_location_bin_grid)
        .service(update_location_bin);
}

input! {
    #[derive(Debug)]
    pub struct LocationCreate {
        pub name: String, [min_length(1)];
        pub r#type: LocationType;
    }
}

input! {
    #[derive(Debug)]
    pub struct LocationUpdate {
        pub name: Option<String> = None, [min_length(1)];
        pub is_archived: Option<bool> = None;
    }
}

input! {
    #[derive(Debug)]
    pub struct BinCreate {
        pub row_code: String, [min_length(1), max_length(8)];
        pub bay: i32, [ge(1)];
        pub level: i32, [ge(1)];
    }
}

input! {
    #[derive(Debug)]
    pub struct BinGridCreate {
        pub rows: Vec<String>, [min_length(1)];
        pub bays: i32, [ge(1), le(99)];
        pub levels: i32, [ge(1), le(99)];
    }
}

input! {
    #[derive(Debug)]
    pub struct BinUpdate {
        pub is_archived: Option<bool> = None;
        pub is_default: Option<bool> = None;
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct LocationResponse {
    pub id: Uuid,
    pub name: String,
    pub r#type: LocationType,
    pub is_archived: bool,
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

#[utoipa::path(tag = "locations", responses((status = 200, body = Vec<LocationBin>)))]
#[get("/api/v1/locations/{location_id}/bins")]
async fn list_location_bins(staff: Staff, location_id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::STAFF, location_id, location_bins::list)
        .await?)
}

#[utoipa::path(tag = "locations", responses((status = 201, body = LocationBin)))]
#[post("/api/v1/locations/{location_id}/bins")]
async fn create_location_bin(
    staff: Staff,
    location_id: Path<Uuid>,
    body: Json<BinCreate>,
) -> Reply {
    created(
        staff
            .run(
                Require::LOCATION_MUTATE,
                (location_id, body),
                |tx, (location_id, new)| {
                    location_bins::create(tx, location_id, &new.row_code, new.bay, new.level)
                },
            )
            .await?,
    )
}

#[utoipa::path(tag = "locations", responses((status = 200, body = Vec<LocationBin>)))]
#[post("/api/v1/locations/{location_id}/bins/grid")]
async fn generate_location_bin_grid(
    staff: Staff,
    location_id: Path<Uuid>,
    body: Json<BinGridCreate>,
) -> Reply {
    ok(staff
        .run(
            Require::LOCATION_MUTATE,
            (location_id, body),
            |tx, (location_id, grid)| {
                location_bins::generate_grid(tx, location_id, &grid.rows, grid.bays, grid.levels)
            },
        )
        .await?)
}

#[utoipa::path(tag = "locations", responses((status = 200, body = LocationBin)))]
#[patch("/api/v1/locations/{location_id}/bins/{bin_id}")]
async fn update_location_bin(
    staff: Staff,
    path: Path<(Uuid, Uuid)>,
    body: Json<BinUpdate>,
) -> Reply {
    ok(staff
        .run(
            Require::LOCATION_MUTATE,
            (path, body),
            |tx, ((location_id, bin_id), body)| {
                let change = BinChange {
                    is_archived: body.is_archived,
                    is_default: body.is_default,
                };
                location_bins::update(tx, location_id, bin_id, change)
            },
        )
        .await?)
}
