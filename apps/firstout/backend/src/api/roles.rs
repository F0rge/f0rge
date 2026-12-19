//! Roles and the permissions they grant.

use actix_web::{delete, get, patch, post};
use serde::Serialize;
use utoipa::ToSchema;
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Json, Path},
    input::{max_length, min_length},
    reply::{Reply, created, no_content, ok},
    session::Staff,
};
use crate::{
    application::roles,
    domain::{permissions::Require, roles::Role},
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_roles)
        .service(create_role)
        .service(update_role)
        .service(delete_role);
}

input! {
    #[derive(Debug, ToSchema)]
    pub struct RoleCreate {
        pub name: String, [min_length(1), max_length(255)];
        pub permissions: Vec<String> = vec![];
    }
}

input! {
    #[derive(Debug, ToSchema)]
    pub struct RoleUpdate {
        pub name: Option<String> = None, [min_length(1), max_length(255)];
        pub permissions: Option<Vec<String>> = None;
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RoleResponse {
    pub id: Uuid,
    pub slug: String,
    pub name: String,
    pub is_system: bool,
    pub is_owner_preset: bool,
    pub permissions: Vec<String>,
}

impl From<Role> for RoleResponse {
    fn from(role: Role) -> Self {
        Self {
            id: role.id,
            slug: role.slug,
            name: role.name,
            is_system: role.is_system,
            is_owner_preset: role.is_owner_preset,
            permissions: role.permissions.into_iter().collect(),
        }
    }
}

#[utoipa::path(tag = "roles", responses((status = 200, body = Vec<RoleResponse>)))]
#[get("/api/v1/roles")]
async fn list_roles(staff: Staff) -> Reply {
    let found = staff
        .run(Require::OWNER, (), |tx, ()| roles::list(tx))
        .await?;
    ok(found
        .into_iter()
        .map(RoleResponse::from)
        .collect::<Vec<_>>())
}

#[utoipa::path(tag = "roles", responses((status = 201, body = RoleResponse)))]
#[post("/api/v1/roles")]
async fn create_role(staff: Staff, body: Json<RoleCreate>) -> Reply {
    let role = staff
        .run(Require::OWNER, body, |tx, new| {
            roles::create(tx, &new.name, &new.permissions)
        })
        .await?;
    created(RoleResponse::from(role))
}

#[utoipa::path(tag = "roles", responses((status = 200, body = RoleResponse)))]
#[patch("/api/v1/roles/{role_id}")]
async fn update_role(staff: Staff, id: Path<Uuid>, body: Json<RoleUpdate>) -> Reply {
    let role = staff
        .run(Require::OWNER, (id, body), |tx, (id, change)| {
            roles::update(
                tx,
                id,
                change.name.as_deref(),
                change.permissions.as_deref(),
            )
        })
        .await?;
    ok(RoleResponse::from(role))
}

#[utoipa::path(tag = "roles", responses((status = 204)))]
#[delete("/api/v1/roles/{role_id}")]
async fn delete_role(staff: Staff, id: Path<Uuid>) -> Reply {
    staff
        .run(Require::OWNER, id, roles::delete)
        .await?;
    no_content()
}
