//! Who am I, the active browser tab, and the retired local sign-in.

use actix_web::{HttpResponse, get, http::header::SET_COOKIE, post};
use chrono::Utc;
use serde::Serialize;
use utoipa::ToSchema;
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Json, validate},
    input::{Email, min_length},
    reply::{Reply, no_content, ok},
    session::{Public, Staff},
};
use crate::{
    application::{auth, staff_tab},
    domain::{error::Result, permissions::Require},
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(login)
        .service(logout)
        .service(forgot_password)
        .service(reset_password)
        .service(me)
        .service(claim_staff_tab)
        .service(check_staff_tab)
        .service(sign_out_staff_tab);
}

/// The cookie local sign-in used to set. Signing out still removes one left behind.
const RETIRED_COOKIE: &str = "firstout_session";

input! {
    #[derive(Debug, ToSchema)]
    pub struct LoginRequest {
        pub email: Email;
        pub password: String;
    }
}

input! {
    #[derive(Debug, ToSchema)]
    pub struct PasswordResetRequest {
        pub email: Email;
    }
}

input! {
    #[derive(Debug, ToSchema)]
    pub struct PasswordResetConfirmRequest {
        pub token: String, [min_length(1)];
        pub password: String, [min_length(8)];
        pub password_confirm: String, [min_length(8)];
    }
}

input! {
    #[derive(Debug, ToSchema)]
    pub struct StaffTabClaim {
        pub take_over: bool = false;
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct LoginResponse {
    pub email: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PasswordResetMessage {
    pub message: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TeamBrief {
    pub id: Uuid,
    pub name: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct MeResponse {
    pub id: Uuid,
    pub email: String,
    #[schema(required)]
    pub display_name: Option<String>,
    pub role: String,
    pub permissions: Vec<String>,
    pub team: TeamBrief,
    pub default_location_id: Option<Uuid>,
}

#[utoipa::path(tag = "auth", responses((status = 200, body = LoginResponse)))]
#[post("/api/v1/auth/login")]
async fn login(body: Json<LoginRequest>) -> Reply {
    validate(body)?;
    Err(auth::local_login_retired())
}

#[utoipa::path(tag = "auth", responses((status = 204)))]
#[post("/api/v1/auth/logout")]
async fn logout(public: Public) -> Reply {
    let secure = public
        .run((), |state, ()| Ok(state.config().cookie_secure))
        .await?;
    let expires = Utc::now().format("%a, %d %b %Y %H:%M:%S GMT");
    let secure = if secure { "; Secure" } else { "" };
    let cookie = format!(
        "{RETIRED_COOKIE}=\"\"; expires={expires}; Max-Age=0; Path=/; SameSite=lax{secure}"
    );
    Ok(HttpResponse::NoContent()
        .insert_header((SET_COOKIE, cookie))
        .finish())
}

#[utoipa::path(tag = "auth", responses((status = 200, body = PasswordResetMessage)))]
#[post("/api/v1/auth/forgot-password")]
async fn forgot_password(body: Json<PasswordResetRequest>) -> Reply {
    validate(body)?;
    Err(auth::local_reset_retired())
}

#[utoipa::path(tag = "auth", responses((status = 200, body = PasswordResetMessage)))]
#[post("/api/v1/auth/reset-password")]
async fn reset_password(body: Json<PasswordResetConfirmRequest>) -> Reply {
    validate(body)?;
    Err(auth::local_reset_retired())
}

#[utoipa::path(tag = "auth", responses((status = 200, body = MeResponse)))]
#[get("/api/v1/auth/me")]
async fn me(staff: Staff) -> Reply {
    let me = staff.run(Require::STAFF, (), |tx, ()| auth::me(tx)).await?;
    ok(MeResponse {
        id: me.user_id,
        email: me.email,
        display_name: me.display_name,
        role: me.role,
        permissions: me.permissions,
        team: TeamBrief {
            id: me.team_id,
            name: me.team_name,
        },
        default_location_id: me.default_location_id,
    })
}

#[utoipa::path(tag = "auth", responses((status = 204)))]
#[post("/api/v1/auth/staff-tab")]
async fn claim_staff_tab(staff: Staff, body: Json<StaffTabClaim>) -> Reply {
    staff
        .with_unclaimed_tab(body, |state, session, claim| {
            let (tab, clerk) = (
                session.require_credential()?,
                state.ports().identity.as_ref(),
            );
            state.tx(None, |tx| staff_tab::claim(tx, clerk, tab, claim.take_over))
        })
        .await?;
    no_content()
}

#[utoipa::path(tag = "auth", responses((status = 204)))]
#[get("/api/v1/auth/staff-tab")]
async fn check_staff_tab(staff: Staff) -> Reply {
    let check: Result<()> = staff
        .with_unclaimed_tab((), |_, session, ()| session.require_active_tab())
        .await;
    check?;
    no_content()
}

#[utoipa::path(tag = "auth", responses((status = 204)))]
#[post("/api/v1/auth/staff-tab/sign-out")]
async fn sign_out_staff_tab(staff: Staff) -> Reply {
    staff
        .with_unclaimed_tab((), |state, session, ()| {
            let (tab, clerk) = (
                session.require_credential()?,
                state.ports().identity.as_ref(),
            );
            state.tx(None, |tx| staff_tab::sign_out(tx, clerk, tab))
        })
        .await?;
    no_content()
}
