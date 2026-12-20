//! Opening a business, and the people in it.

use actix_web::{delete, get, post};
use serde::Serialize;
use serde_json::{Value, json};
use utoipa::ToSchema;
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Json, Path},
    input::{Email, Fault, max_length, min_length, strip},
    reply::{Reply, created, no_content, ok},
    session::{Account, Public, Staff},
};
use crate::{
    application::{organisations, tenant_signup},
    config::Config,
    domain::{
        identity::is_valid_slug,
        permissions::Require,
        tenant_signup::{
            Invitation, MAX_MEMBERS, Organisation, SignupIntent as Intent, StaffCount,
        },
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(status)
        .service(preview)
        .service(me)
        .service(create)
        .service(current)
        .service(staff_capacity)
        .service(invitations)
        .service(invite)
        .service(revoke);
}

input! {
    #[derive(Debug)]
    pub struct SignupIntent {
        pub name: String, [strip(), min_length(1), max_length(255)];
        pub slug: String, [strip(), min_length(1), max_length(63), slug];
        pub legal_name: Option<String> = None, [strip(), min_length(1), max_length(255)];
        pub address: String = String::new(), [strip(), max_length(2000)];
        pub vat_number: String = String::new(), [strip(), max_length(64)];
        pub location_name: String = "Main location".into(),
            [strip(), min_length(1), max_length(255)];
    }
    strict
}

fn slug(value: String) -> Result<String, Fault> {
    if is_valid_slug(&value) {
        Ok(value)
    } else {
        Err(Fault::value_error(
            "Use a non-reserved lowercase business URL",
        ))
    }
}

impl From<SignupIntent> for Intent {
    fn from(body: SignupIntent) -> Self {
        Self {
            name: body.name,
            slug: body.slug,
            legal_name: body.legal_name,
            address: body.address,
            vat_number: body.vat_number,
            location_name: body.location_name,
        }
    }
}

input! {
    #[derive(Debug)]
    pub struct OrganisationInvitationCreate {
        pub email: Email;
        pub role: String, [min_length(1), max_length(32)];
    }
    strict
}

#[derive(Debug, Serialize, ToSchema)]
pub struct StaffCapacity {
    pub active_count: i64,
    pub member_count: i64,
    pub pending_count: i64,
    pub max_members: i64,
}

impl From<StaffCount> for StaffCapacity {
    fn from(count: StaffCount) -> Self {
        Self {
            active_count: count.active,
            member_count: count.members,
            pending_count: count.pending,
            max_members: count.limit,
        }
    }
}

// Python answers these with a plain `dict`, so they have no schema.

fn organisation_json(organisation: &Organisation, config: &Config) -> Value {
    let team = &organisation.team;
    json!({
        "id": team.id,
        "name": team.name,
        "slug": team.slug,
        "clerk_org_id": team.clerk_org_id,
        "role": organisation.role,
        "url": tenant_signup::organisation_url(config),
    })
}

fn invitation_json(invitation: &Invitation) -> Value {
    json!({
        "id": invitation.id,
        "email": invitation.email,
        "role": invitation.role,
        "status": invitation.status,
        "delivery_confirmed": invitation.is_delivered(),
    })
}

#[utoipa::path(tag = "tenant-signup", responses((status = 200, body = std::collections::BTreeMap<String, Value>)), extensions(("x-firstout-no-validation" = json!(true))))]
#[get("/api/v1/tenant-signup/status")]
async fn status(public: Public) -> Reply {
    let status = public
        .run((), |state, ()| {
            let config = state.config();
            Ok(json!({
                "enabled": tenant_signup::is_open(config),
                "billing_disabled": config.billing_disabled,
                "billing_test_mode": config.billing_test_mode,
                "mode": "self-service",
                "max_members": MAX_MEMBERS,
            }))
        })
        .await?;
    ok(status)
}

#[utoipa::path(tag = "tenant-signup", responses((status = 200, body = std::collections::BTreeMap<String, Value>)))]
#[post("/api/v1/tenant-signup/preview")]
async fn preview(public: Public, body: Json<SignupIntent>) -> Reply {
    let preview = public
        .run(body, |state, body| {
            tenant_signup::require_open(state.config())?;
            Ok(json!({
                "name": body.name,
                "slug": body.slug,
                "billing": "disabled",
                "provisioned": false,
            }))
        })
        .await?;
    ok(preview)
}

#[utoipa::path(tag = "tenant-signup", responses((status = 200, body = std::collections::BTreeMap<String, Value>)))]
#[get("/api/v1/tenant-signup/me")]
async fn me(account: Account) -> Reply {
    let me = account
        .on_main_host()
        .run((), |state, session, ()| {
            let account = tenant_signup::account(state, session)?;
            let organisations = account.organisations.iter();
            let organisations: Vec<Value> = organisations
                .map(|organisation| organisation_json(organisation, state.config()))
                .collect();
            Ok(json!({
                "clerk_user_id": session.user_id,
                "email": account.email,
                "display_name": account.display_name,
                "organisations": organisations,
            }))
        })
        .await?;
    ok(me)
}

#[utoipa::path(tag = "tenant-signup", responses((status = 201, body = std::collections::BTreeMap<String, Value>)))]
#[post("/api/v1/tenant-signup")]
async fn create(account: Account, body: Json<SignupIntent>) -> Reply {
    let organisation = account
        .on_main_host()
        .run(body, |state, session, body| {
            let organisation = tenant_signup::create(state, session, &body.into())?;
            Ok(organisation_json(&organisation, state.config()))
        })
        .await?;
    created(organisation)
}

#[utoipa::path(tag = "organisations", responses((status = 200, body = std::collections::BTreeMap<String, Value>)))]
#[get("/api/v1/organisations/current")]
async fn current(staff: Staff) -> Reply {
    let current = staff
        .run(Require::STAFF, (), |tx, ()| {
            let (organisation, members, limit) = organisations::current(tx)?;
            let mut current = organisation_json(&organisation, tx.config());
            current["member_count"] = json!(members);
            current["max_members"] = json!(limit);
            Ok(current)
        })
        .await?;
    ok(current)
}

#[utoipa::path(tag = "organisations", responses((status = 200, body = StaffCapacity)))]
#[get("/api/v1/organisations/current/staff-capacity")]
async fn staff_capacity(staff: Staff) -> Reply {
    let count = staff
        .run(Require::STAFF, (), |tx, ()| {
            organisations::staff_capacity(tx)
        })
        .await?;
    ok(StaffCapacity::from(count))
}

#[utoipa::path(tag = "organisations", responses((status = 200, body = Vec<std::collections::BTreeMap<String, Value>>)))]
#[get("/api/v1/organisations/current/invitations")]
async fn invitations(staff: Staff) -> Reply {
    let invitations = staff
        .run(Require::STAFF, (), |tx, ()| organisations::invitations(tx))
        .await?;
    ok(invitations.iter().map(invitation_json).collect::<Vec<_>>())
}

#[utoipa::path(tag = "organisations", responses((status = 201, body = std::collections::BTreeMap<String, Value>)))]
#[post("/api/v1/organisations/current/invitations")]
async fn invite(staff: Staff, body: Json<OrganisationInvitationCreate>) -> Reply {
    let invitation = staff
        .run(Require::STAFF, body, |tx, body| {
            organisations::invite(tx, &body.email.0, &body.role)
        })
        .await?;
    created(invitation_json(&invitation))
}

#[utoipa::path(tag = "organisations", responses((status = 204)))]
#[delete("/api/v1/organisations/current/invitations/{invitation_id}")]
async fn revoke(staff: Staff, invitation_id: Path<Uuid>) -> Reply {
    staff
        .run(Require::STAFF, invitation_id, |tx, id| {
            organisations::revoke_invitation(tx, id)
        })
        .await?;
    no_content()
}
