use actix_web::{HttpRequest, HttpResponse, get, http::header::SET_COOKIE, post};
use chrono::Utc;
use utoipa_actix_web::service_config::ServiceConfig;

use super::{
    customers::access_json,
    extract::{Json, validate},
    portal_models::{
        PortalCatalogueItem, PortalInvitationAccept, PortalLoginRequest, PortalMeResponse,
        PortalOrderCreate,
    },
    reply::{Reply, created, ok},
    session::{Account, Portal, Public, bearer_token},
};
use crate::{
    application::{customer_portal, portal_identity},
    domain::{
        customer_portal::{CataloguePrice, PortalCustomer},
        error::{Error, Result},
        sales_orders::{OrderLineInput, SalesOrderResponse},
    },
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(portal_login)
        .service(portal_logout)
        .service(portal_organisations)
        .service(accept_portal_invitation)
        .service(portal_me)
        .service(portal_catalogue)
        .service(portal_place_order)
        .service(portal_list_orders);
}

#[utoipa::path(tag = "customer-portal", responses((status = 200, body = serde_json::Value)))]
#[post("/api/v1/portal/login")]
async fn portal_login(body: Json<PortalLoginRequest>) -> Reply {
    validate(body)?;
    Err(Error::validation(
        "Sign in with Clerk; local portal password login has been retired",
    ))
}

#[utoipa::path(tag = "customer-portal", responses((status = 204)), extensions(("x-firstout-no-validation" = json!(true))))]
#[post("/api/v1/portal/logout")]
async fn portal_logout(public: Public) -> Reply {
    let secure = public
        .run((), |state, ()| Ok(state.config().cookie_secure))
        .await?;
    let expires = Utc::now().format("%a, %d %b %Y %H:%M:%S GMT");
    let secure = if secure { "; Secure" } else { "" };
    Ok(HttpResponse::NoContent().insert_header((SET_COOKIE, format!(
        "firstout_customer_session=\"\"; expires={expires}; Max-Age=0; Path=/; SameSite=lax{secure}"
    ))).finish())
}

fn require_bearer(request: &HttpRequest) -> Result<()> {
    bearer_token(request)
        .map(|_| ())
        .ok_or_else(|| Error::unauthorized("A Clerk customer sign-in is required"))
}

#[utoipa::path(tag = "customer-portal", responses((status = 200, body = Vec<std::collections::HashMap<String, serde_json::Value>>)))]
#[get("/api/v1/portal/organisations")]
async fn portal_organisations(request: HttpRequest, account: Account) -> Reply {
    require_bearer(&request)?;
    ok(account
        .run((), |state, session, ()| {
            let choices = portal_identity::organisations(state, session)?;
            Ok(choices
                .iter()
                .map(|named| access_json(named, state.config().app_url().trim_end_matches('/')))
                .collect::<Vec<_>>())
        })
        .await?)
}

#[utoipa::path(tag = "customer-portal", responses((status = 201, body = std::collections::HashMap<String, serde_json::Value>)))]
#[post("/api/v1/portal/invitations/accept")]
async fn accept_portal_invitation(
    request: HttpRequest,
    account: Account,
    body: Json<PortalInvitationAccept>,
) -> Reply {
    require_bearer(&request)?;
    created(
        account
            .run(body, |state, session, body| {
                let email =
                    portal_identity::verified_email(state.ports().identity.as_ref(), session)?;
                let access = state.tx(None, |tx| {
                    portal_identity::accept(tx, session, &body.token, &email)
                })?;
                Ok(access_json(
                    &access,
                    state.config().app_url().trim_end_matches('/'),
                ))
            })
            .await?,
    )
}

#[utoipa::path(tag = "customer-portal", params(("X-Firstout-Portal-Access" = Option<uuid::Uuid>, Header)), responses((status = 200, body = PortalMeResponse)))]
#[get("/api/v1/portal/me")]
async fn portal_me(portal: Portal) -> Reply {
    let me = portal.run((), |tx, ()| customer_portal::me(tx)).await?;
    ok(PortalMeResponse::from(me))
}

#[utoipa::path(tag = "customer-portal", params(("X-Firstout-Portal-Access" = Option<uuid::Uuid>, Header)), responses((status = 200, body = Vec<PortalCatalogueItem>)))]
#[get("/api/v1/portal/catalogue")]
async fn portal_catalogue(portal: Portal) -> Reply {
    let rows = portal
        .run((), |tx, ()| customer_portal::catalogue(tx))
        .await?;
    ok(rows
        .into_iter()
        .map(PortalCatalogueItem::from)
        .collect::<Vec<_>>())
}

#[utoipa::path(tag = "customer-portal", params(("X-Firstout-Portal-Access" = Option<uuid::Uuid>, Header)), responses((status = 201, body = SalesOrderResponse)))]
#[post("/api/v1/portal/orders")]
async fn portal_place_order(portal: Portal, body: Json<PortalOrderCreate>) -> Reply {
    created(
        portal
            .run(body, |tx, body| {
                let lines: Vec<_> = body
                    .lines
                    .into_iter()
                    .map(|line| OrderLineInput {
                        sku_id: line.sku_id,
                        qty: line.qty,
                        notes: line.notes,
                    })
                    .collect();
                let order = customer_portal::stage_order(tx, &lines, body.notes)?;
                tx.checkpoint()?;
                customer_portal::read_placed_order(tx, order)
            })
            .await?,
    )
}

#[utoipa::path(tag = "customer-portal", params(("X-Firstout-Portal-Access" = Option<uuid::Uuid>, Header)), responses((status = 200, body = Vec<SalesOrderResponse>)))]
#[get("/api/v1/portal/orders")]
async fn portal_list_orders(portal: Portal) -> Reply {
    ok(portal
        .run((), |tx, ()| customer_portal::list_orders(tx))
        .await?)
}

impl From<PortalCustomer> for PortalMeResponse {
    fn from(me: PortalCustomer) -> Self {
        Self {
            id: me.id,
            email: me.email,
            customer_id: me.customer_id,
            customer_name: me.customer_name,
            price_tier: me.price_tier,
            access_id: Some(me.access_id),
            organisation_id: Some(me.organisation_id),
        }
    }
}

impl From<CataloguePrice> for PortalCatalogueItem {
    fn from(row: CataloguePrice) -> Self {
        Self {
            id: row.id,
            our_ref: row.our_ref,
            name: row.name,
            unit_ex_vat: row.unit_ex_vat,
            unit_inc_vat: row.unit_inc_vat,
            sell_multiple: row.sell_multiple,
            min_sell_qty: row.min_sell_qty,
        }
    }
}
