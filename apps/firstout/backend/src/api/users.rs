//! Staff administration and a colleague's own profile.

use actix_web::{get, patch, post};
use serde::Serialize;
use utoipa::ToSchema;
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    auth::TeamBrief,
    extract::{Json, Path},
    input::{Email, Patch, max_length, min_length},
    reply::{Reply, ok},
    session::Staff,
};
use crate::{
    application::users::{self, ProfileChange, StaffChange},
    domain::{error::Error, permissions::Require, users::StaffRecord},
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_users)
        .service(create_user)
        .service(update_user)
        .service(update_profile);
}

input! {
    #[derive(Debug, ToSchema)]
    pub struct UserCreate {
        pub email: Email;
        pub password: String, [min_length(8)];
        pub role: String, [min_length(1), max_length(32)];
        pub display_name: Option<String> = None;
        pub default_location_id: Option<Uuid> = None;
    }
}

input! {
    #[derive(Debug, ToSchema)]
    pub struct UserUpdate {
        #[schema(value_type = Option<String>)]
        pub display_name: Patch<String>;
        pub role: Option<String> = None, [min_length(1), max_length(32)];
        pub is_disabled: Option<bool> = None;
        #[schema(value_type = Option<Uuid>)]
        pub default_location_id: Patch<Uuid>;
    }
    strict
}

input! {
    #[derive(Debug, ToSchema)]
    pub struct ProfileUpdate {
        pub display_name: Option<String> = None;
        #[schema(value_type = Option<Uuid>)]
        pub default_location_id: Patch<Uuid>;
    }
    strict
}

#[derive(Debug, Serialize, ToSchema)]
pub struct UserResponse {
    pub id: Uuid,
    pub email: String,
    #[schema(required)]
    pub display_name: Option<String>,
    pub role: String,
    pub is_disabled: bool,
    pub team_id: Uuid,
    pub team: TeamBrief,
    pub default_location_id: Option<Uuid>,
    #[schema(required = false)]
    pub can_edit_display_name: bool,
}

impl From<StaffRecord> for UserResponse {
    fn from(staff: StaffRecord) -> Self {
        Self {
            id: staff.id,
            email: staff.email,
            display_name: staff.display_name,
            role: staff.role,
            is_disabled: staff.is_disabled,
            team_id: staff.team_id,
            team: TeamBrief {
                id: staff.team_id,
                name: staff.team_name,
            },
            default_location_id: staff.default_location_id,
            can_edit_display_name: staff.can_edit_display_name,
        }
    }
}

#[utoipa::path(tag = "users", responses((status = 200, body = Vec<UserResponse>)))]
#[get("/api/v1/users")]
async fn list_users(staff: Staff) -> Reply {
    let found = staff
        .run(Require::OWNER, (), |tx, ()| users::list(tx))
        .await?;
    ok(found
        .into_iter()
        .map(UserResponse::from)
        .collect::<Vec<_>>())
}

#[utoipa::path(tag = "users", responses((status = 201, body = UserResponse)))]
#[post("/api/v1/users")]
async fn create_user(staff: Staff, body: Json<UserCreate>) -> Reply {
    staff
        .run(Require::OWNER, body, |_, _| {
            Err::<(), Error>(users::invitation_required())
        })
        .await?;
    Err(users::invitation_required())
}

#[utoipa::path(tag = "users", responses((status = 200, body = UserResponse)))]
#[patch("/api/v1/users/{user_id}")]
async fn update_user(staff: Staff, id: Path<Uuid>, body: Json<UserUpdate>) -> Reply {
    let user = staff
        .run(Require::OWNER, (id, body), |tx, (id, body)| {
            let change = StaffChange {
                display_name: body.display_name.into_option(),
                role: body.role,
                is_disabled: body.is_disabled,
                default_location_id: body.default_location_id.into_option(),
            };
            users::update(tx, id, &change)
        })
        .await?;
    ok(UserResponse::from(user))
}

#[utoipa::path(tag = "profile", responses((status = 200, body = UserResponse)))]
#[patch("/api/v1/profile")]
async fn update_profile(staff: Staff, body: Json<ProfileUpdate>) -> Reply {
    let user = staff
        .run(Require::STAFF, body, |tx, body| {
            let change = ProfileChange {
                display_name: body.display_name,
                default_location_id: body.default_location_id.into_option(),
            };
            users::update_profile(tx, &change)
        })
        .await?;
    ok(UserResponse::from(user))
}
