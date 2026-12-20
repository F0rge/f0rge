//! Customers with their balances, and staff's side of the trade portal.

use actix_web::{delete, get, patch, post};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::Serialize;
use serde_json::{Value, json};
use utoipa::ToSchema;
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Json, Path, Query},
    input::{Patch, ge, le, min_length},
    party_archive::{ArchiveQuery, PartyArchiveUpdate},
    portal_models::{PortalInvitationCreate, PortalMeResponse, PortalUserCreate},
    reply::{Reply, created, no_content, ok},
    session::Staff,
};
use crate::{
    application::{customers, draft_reprice, portal_identity},
    domain::{
        customer_match::{DuplicateKeys, DuplicateMatch, MatchedField},
        customers::{
            CustomerAccount, CustomerChange, CustomerSummary, CustomerType, DraftDocumentCounts,
            NewCustomer, PriceClassification,
        },
        error::{Error, Result},
        money::{HALF_EVEN, quantize},
        party_archive::PartyArchiveCounts,
        permissions::Require,
        portal::PortalInvitation,
        time::Timestamp,
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_customers)
        .service(list_customer_options)
        .service(customer_archive_counts)
        .service(list_customer_duplicates)
        .service(create_customer)
        .service(get_customer)
        .service(update_customer)
        .service(archive_customer)
        .service(reprice_customer_drafts)
        .service(create_customer_portal_user)
        .service(invite_customer_portal)
        .service(list_customer_portal_invitations)
        .service(revoke_customer_portal_invitation)
        .service(list_customer_portal_access)
        .service(revoke_customer_portal_access);
}

input! {
    #[derive(Debug)]
    pub struct CustomerListQuery {
        pub overdue: Option<bool> = None;
        pub active_layby: Option<bool> = None;
        pub on_hold: Option<bool> = None;
        pub q: Option<String> = None;
        pub archived: bool = false;
    }
}

input! {
    #[derive(Debug)]
    pub struct CustomerDuplicateQuery {
        pub name: Option<String> = None;
        pub email: Option<String> = None;
        pub phone: Option<String> = None;
    }
}

input! {
    #[derive(Debug)]
    pub struct CustomerCrmCreate {
        pub name: String, [min_length(1)];
        pub email: Option<String> = None;
        pub phone: Option<String> = None;
        pub vat_number: Option<String> = None;
        pub billing_address: Option<String> = None;
        pub customer_type: CustomerType = CustomerType::Retail;
        pub price_classification: Option<PriceClassification> = None;
        pub price_tier: String = "standard".into();
        pub payment_terms_days: Option<i32> = None, [ge(0), le(365)];
        pub price_list_id: Option<Uuid> = None;
    }
}

impl From<CustomerCrmCreate> for NewCustomer {
    fn from(body: CustomerCrmCreate) -> Self {
        Self {
            name: body.name,
            email: body.email,
            phone: body.phone,
            vat_number: body.vat_number,
            billing_address: body.billing_address,
            price_classification: body
                .price_classification
                .unwrap_or_else(|| body.customer_type.into()),
            price_tier: body.price_tier,
            payment_terms_days: body.payment_terms_days,
            price_list_id: body.price_list_id,
        }
    }
}

input! {
    #[derive(Debug)]
    pub struct CustomerCrmUpdate {
        pub name: Patch<String>, [min_length(1)];
        pub email: Patch<String>;
        pub phone: Patch<String>;
        pub vat_number: Patch<String>;
        pub billing_address: Patch<String>;
        pub customer_type: Patch<CustomerType>;
        pub price_classification: Patch<PriceClassification>;
        pub price_tier: Patch<String>;
        pub credit_limit: Patch<Decimal>;
        pub on_hold: Patch<bool>;
        pub on_hold_reason: Patch<String>;
        pub payment_terms_days: Patch<i32>, [ge(0), le(365)];
        pub price_list_id: Patch<Uuid>;
    }
}

impl From<CustomerCrmUpdate> for CustomerChange {
    fn from(body: CustomerCrmUpdate) -> Self {
        Self {
            name: body.name.into_option(),
            email: body.email.into_option(),
            phone: body.phone.into_option(),
            vat_number: body.vat_number.into_option(),
            billing_address: body.billing_address.into_option(),
            customer_type: body.customer_type.into_option(),
            price_classification: body.price_classification.into_option(),
            price_tier: body.price_tier.into_option(),
            credit_limit: body.credit_limit.into_option(),
            on_hold: body.on_hold.into_option(),
            on_hold_reason: body.on_hold_reason.into_option(),
            payment_terms_days: body.payment_terms_days.into_option(),
            price_list_id: body.price_list_id.into_option(),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CustomerCrmResponse {
    pub id: Uuid,
    pub name: String,
    pub is_archived: bool,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub vat_number: Option<String>,
    pub billing_address: Option<String>,
    #[schema(inline)]
    pub customer_type: CustomerType,
    #[schema(inline)]
    pub price_classification: PriceClassification,
    pub price_tier: String,
    /// Drafts to reprice, after an edit that changed the classification; else zero.
    pub draft_quote_count: i64,
    pub draft_sales_order_count: i64,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub credit_limit: Option<Decimal>,
    pub on_hold: bool,
    pub on_hold_reason: Option<String>,
    pub payment_terms_days: Option<i32>,
    pub price_list_id: Option<Uuid>,
    pub open_invoices_count: i64,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub open_invoices_zar: Decimal,
    pub overdue_invoices_count: i64,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub overdue_invoices_zar: Decimal,
    pub last_purchase_date: Option<NaiveDate>,
    pub active_laybys_count: i64,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub active_laybys_zar: Decimal,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl From<CustomerAccount> for CustomerCrmResponse {
    fn from(account: CustomerAccount) -> Self {
        let CustomerAccount {
            customer,
            invoices,
            laybys,
            drafts,
        } = account;
        let cents = |amount| quantize(amount, 2, HALF_EVEN);
        Self {
            id: customer.id,
            name: customer.name,
            is_archived: customer.is_archived,
            email: customer.email,
            phone: customer.phone,
            vat_number: customer.vat_number,
            billing_address: customer.billing_address,
            customer_type: customer.customer_type,
            price_classification: customer.price_classification,
            price_tier: customer.price_tier,
            draft_quote_count: drafts.quotes,
            draft_sales_order_count: drafts.sales_orders,
            credit_limit: customer.credit_limit.map(cents),
            on_hold: customer.on_hold,
            on_hold_reason: customer.on_hold_reason,
            payment_terms_days: customer.payment_terms_days,
            price_list_id: customer.price_list_id,
            open_invoices_count: invoices.open_count,
            open_invoices_zar: cents(invoices.open_zar),
            overdue_invoices_count: invoices.overdue_count,
            overdue_invoices_zar: cents(invoices.overdue_zar),
            last_purchase_date: invoices.last_purchase_date,
            active_laybys_count: laybys.active_count,
            active_laybys_zar: cents(laybys.active_zar),
            created_at: customer.created_at,
            updated_at: customer.updated_at,
        }
    }
}

/// What customer pickers show and price with. `GET /customers/{id}` has the balances.
#[derive(Debug, Serialize, ToSchema)]
pub struct CustomerOption {
    pub id: Uuid,
    pub name: String,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub is_archived: bool,
    #[schema(inline)]
    pub customer_type: CustomerType,
    #[schema(inline)]
    pub price_classification: PriceClassification,
    pub price_list_id: Option<Uuid>,
    pub payment_terms_days: Option<i32>,
    pub on_hold: bool,
}

impl From<CustomerSummary> for CustomerOption {
    fn from(customer: CustomerSummary) -> Self {
        Self {
            id: customer.id,
            name: customer.name,
            email: customer.email,
            phone: customer.phone,
            is_archived: customer.is_archived,
            customer_type: customer.customer_type,
            price_classification: customer.price_classification,
            price_list_id: customer.price_list_id,
            payment_terms_days: customer.payment_terms_days,
            on_hold: customer.on_hold,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CustomerDuplicateMatch {
    pub id: Uuid,
    pub name: String,
    pub is_archived: bool,
    pub email: Option<String>,
    pub phone: Option<String>,
    #[schema(inline)]
    pub matched_fields: Vec<MatchedField>,
}

impl From<DuplicateMatch> for CustomerDuplicateMatch {
    fn from(found: DuplicateMatch) -> Self {
        Self {
            id: found.id,
            name: found.name,
            is_archived: found.is_archived,
            email: found.email,
            phone: found.phone,
            matched_fields: found.matched_fields,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DraftRepriceResponse {
    pub quotes: i64,
    pub sales_orders: i64,
}

impl From<DraftDocumentCounts> for DraftRepriceResponse {
    fn from(counts: DraftDocumentCounts) -> Self {
        Self {
            quotes: counts.quotes,
            sales_orders: counts.sales_orders,
        }
    }
}

#[utoipa::path(tag = "customers", params(CustomerListQuery), responses((status = 200, body = Vec<CustomerCrmResponse>)))]
#[get("/api/v1/customers")]
async fn list_customers(staff: Staff, query: Query<CustomerListQuery>) -> Reply {
    let found = staff
        .run(Require::STAFF, query, |tx, query| {
            let filter = customers::CustomerFilter {
                overdue: query.overdue,
                active_layby: query.active_layby,
                on_hold: query.on_hold,
                search: query.q,
                archived: query.archived,
            };
            customers::list(tx, &filter)
        })
        .await?;
    ok(found
        .into_iter()
        .map(CustomerCrmResponse::from)
        .collect::<Vec<_>>())
}

#[utoipa::path(tag = "customers", params(ArchiveQuery), responses((status = 200, body = Vec<CustomerOption>)))]
#[get("/api/v1/customers/options")]
async fn list_customer_options(staff: Staff, query: Query<ArchiveQuery>) -> Reply {
    let found = staff
        .run(Require::STAFF, query, |tx, query| {
            customers::list_options(tx, query.archived.is_archived())
        })
        .await?;
    ok(found
        .into_iter()
        .map(CustomerOption::from)
        .collect::<Vec<_>>())
}

#[utoipa::path(tag = "customers", responses((status = 200, body = PartyArchiveCounts)))]
#[get("/api/v1/customers/archive-counts")]
async fn customer_archive_counts(staff: Staff) -> Reply {
    ok(staff
        .run(Require::STAFF, (), |tx, ()| customers::archive_counts(tx))
        .await?)
}

#[utoipa::path(tag = "customers", params(CustomerDuplicateQuery), responses((status = 200, body = Vec<CustomerDuplicateMatch>)))]
#[get("/api/v1/customers/duplicates")]
async fn list_customer_duplicates(staff: Staff, query: Query<CustomerDuplicateQuery>) -> Reply {
    let found = staff
        .run(Require::STAFF, query, |tx, query| {
            let keys = DuplicateKeys::new(
                query.name.as_deref(),
                query.email.as_deref(),
                query.phone.as_deref(),
            );
            customers::find_duplicates(tx, &keys)
        })
        .await?;
    ok(found
        .into_iter()
        .map(CustomerDuplicateMatch::from)
        .collect::<Vec<_>>())
}

#[utoipa::path(tag = "customers", responses((status = 201, body = CustomerCrmResponse)))]
#[post("/api/v1/customers")]
async fn create_customer(staff: Staff, body: Json<CustomerCrmCreate>) -> Reply {
    let account = staff
        .run(Require::CUSTOMERS_MUTATE, body, |tx, body| {
            customers::create(tx, &body.into())
        })
        .await?;
    created(CustomerCrmResponse::from(account))
}

#[utoipa::path(tag = "customers", responses((status = 200, body = CustomerCrmResponse)))]
#[get("/api/v1/customers/{customer_id}")]
async fn get_customer(staff: Staff, id: Path<Uuid>) -> Reply {
    let account = staff.run(Require::STAFF, id, customers::get).await?;
    ok(CustomerCrmResponse::from(account))
}

#[utoipa::path(tag = "customers", responses((status = 200, body = CustomerCrmResponse)))]
#[patch("/api/v1/customers/{customer_id}")]
async fn update_customer(staff: Staff, id: Path<Uuid>, body: Json<CustomerCrmUpdate>) -> Reply {
    let account = staff
        .run(Require::CUSTOMERS_PATCH, (id, body), |tx, (id, body)| {
            customers::update(tx, id, &body.into())
        })
        .await?;
    ok(CustomerCrmResponse::from(account))
}

#[utoipa::path(tag = "customers", responses((status = 200, body = CustomerCrmResponse)))]
#[patch("/api/v1/customers/{customer_id}/archive")]
async fn archive_customer(staff: Staff, id: Path<Uuid>, body: Json<PartyArchiveUpdate>) -> Reply {
    let account = staff
        .run(Require::CUSTOMERS_MUTATE, (id, body), |tx, (id, body)| {
            customers::set_archived(tx, id, body.is_archived)
        })
        .await?;
    ok(CustomerCrmResponse::from(account))
}

/// Reprice draft quotes and draft sales orders. Issued invoices stay as they are.
#[utoipa::path(tag = "customers", responses((status = 200, body = DraftRepriceResponse)))]
#[post("/api/v1/customers/{customer_id}/reprice-drafts")]
async fn reprice_customer_drafts(staff: Staff, id: Path<Uuid>) -> Reply {
    let counts = staff
        .run(Require::CUSTOMERS_PATCH, id, draft_reprice::reprice)
        .await?;
    ok(DraftRepriceResponse::from(counts))
}

#[utoipa::path(tag = "customers", responses((status = 201, body = PortalMeResponse)))]
#[post("/api/v1/customers/{customer_id}/portal-users")]
async fn create_customer_portal_user(
    staff: Staff,
    id: Path<Uuid>,
    body: Json<PortalUserCreate>,
) -> Reply {
    staff
        .run(Require::CUSTOMERS_MUTATE, (id, body), |_, _| {
            let retired = "Invite customers to sign in with Clerk; temporary passwords are retired";
            Err::<(), _>(Error::validation(retired))
        })
        .await?;
    no_content()
}

#[utoipa::path(tag = "customers", responses((status = 201, body = Value)))]
#[post("/api/v1/customers/{customer_id}/portal-invitations")]
async fn invite_customer_portal(
    staff: Staff,
    id: Path<Uuid>,
    body: Json<PortalInvitationCreate>,
) -> Reply {
    created(
        staff
            .run(
                Require::CUSTOMERS_MUTATE,
                (id, body),
                |tx, (id, body)| -> Result<Value> {
                    let (invitation, token) = portal_identity::invite(tx, id, &body.email.0)?;
                    let mut shown = invitation_json(&invitation, tx.now());
                    let app = tx.config().app_url();
                    shown["invitation_url"] =
                        format!("{app}/trade/accept-invitation#token={token}").into();
                    Ok(shown)
                },
            )
            .await?,
    )
}

#[utoipa::path(tag = "customers", responses((status = 200, body = Value)))]
#[get("/api/v1/customers/{customer_id}/portal-invitations")]
async fn list_customer_portal_invitations(staff: Staff, id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::CUSTOMERS_MUTATE, id, |tx, id| {
            let found = portal_identity::invitations(tx, id)?;
            let now = tx.now();
            Ok(found
                .iter()
                .map(|invitation| invitation_json(invitation, now))
                .collect::<Vec<_>>())
        })
        .await?)
}

#[utoipa::path(tag = "customers", responses((status = 204)))]
#[delete("/api/v1/customers/{customer_id}/portal-invitations/{invitation_id}")]
async fn revoke_customer_portal_invitation(staff: Staff, ids: Path<(Uuid, Uuid)>) -> Reply {
    staff
        .run(Require::CUSTOMERS_MUTATE, ids, |tx, (customer_id, id)| {
            portal_identity::revoke_invitation(tx, customer_id, id)
        })
        .await?;
    no_content()
}

#[utoipa::path(tag = "customers", responses((status = 200, body = Value)))]
#[get("/api/v1/customers/{customer_id}/portal-access")]
async fn list_customer_portal_access(staff: Staff, id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::CUSTOMERS_MUTATE, id, |tx, id| {
            let found = portal_identity::staff_access(tx, id)?;
            let app = tx.config().app_url();
            Ok(found
                .iter()
                .map(|access| access_json(access, app))
                .collect::<Vec<_>>())
        })
        .await?)
}

#[utoipa::path(tag = "customers", responses((status = 204)))]
#[delete("/api/v1/customers/{customer_id}/portal-access/{access_id}")]
async fn revoke_customer_portal_access(staff: Staff, ids: Path<(Uuid, Uuid)>) -> Reply {
    staff
        .run(Require::CUSTOMERS_MUTATE, ids, |tx, (customer_id, id)| {
            portal_identity::revoke_access(tx, customer_id, id)
        })
        .await?;
    no_content()
}

fn invitation_json(invitation: &PortalInvitation, now: Timestamp) -> Value {
    json!({
        "id": invitation.id,
        "email": invitation.email,
        "expires_at": invitation.expires_at,
        "status": invitation.status(now),
    })
}

/// An approved access, to staff and to the customer. `app_url` is `Config::app_url`.
pub(super) fn access_json(named: &portal_identity::NamedAccess, app_url: &str) -> Value {
    let access = &named.access;
    let status = if access.revoked_at.is_some() {
        "revoked"
    } else {
        "active"
    };
    json!({
        "id": access.id,
        "organisation_id": access.organisation_id,
        "organisation_name": named.organisation_name,
        "customer_id": access.customer_id,
        "customer_name": access.customer_name,
        "email": access.email,
        "status": status,
        "url": format!("{app_url}/trade/catalogue"),
    })
}
