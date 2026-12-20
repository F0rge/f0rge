//! Sales colleagues. Their commission report is under `/reports` (lane i-reports).

use actix_web::{delete, get, patch, post};
use rust_decimal::Decimal;
use serde::Serialize;
use utoipa::ToSchema;
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Json, Path, Query},
    input::{Patch, digits, ge, le, max_length, min_length, strip},
    reply::{Reply, created, no_content, ok},
    session::Staff,
};
use crate::{
    application::sales_staff,
    domain::{
        permissions::Require,
        sales_staff::{NewSalesColleague, SalesColleague, SalesColleagueChange},
        text,
        time::Timestamp,
    },
    input, text_enum,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_sales_staff)
        .service(list_sales_staff_options)
        .service(create_sales_staff)
        .service(update_sales_staff)
        .service(delete_sales_staff);
}

text_enum! {
    pub enum SalesStaffStatus: Literal { Active = "active", Inactive = "inactive", All = "all" }
}

input! {
    #[derive(Debug)]
    pub struct SalesStaffQuery {
        pub status: SalesStaffStatus = SalesStaffStatus::All;
    }
}

input! {
    #[derive(Debug)]
    pub struct SalesStaffCreate {
        pub name: String, [strip(), min_length(1), max_length(120)];
        pub short_name: Option<String> = None, [max_length(32)];
        pub commission_rate: Decimal = Decimal::ZERO, [digits(5, 2), ge(0), le(100)];
        pub is_active: bool = true;
    }
    strict
}

input! {
    /// Only the fields sent are changed. `is_active: false` deactivates.
    #[derive(Debug)]
    pub struct SalesStaffUpdate {
        pub name: Patch<String>, [strip(), min_length(1), max_length(120)];
        pub short_name: Patch<String>, [max_length(32)];
        pub commission_rate: Patch<Decimal>, [digits(5, 2), ge(0), le(100)];
        pub is_active: Patch<bool>;
    }
    strict
}

/// Blank is none.
fn short_name(value: Option<String>) -> Option<String> {
    value
        .map(|name| text::strip(&name).to_owned())
        .filter(|name| !name.is_empty())
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SalesStaffResponse {
    pub id: Uuid,
    pub name: String,
    pub short_name: Option<String>,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub commission_rate: Decimal,
    pub is_active: bool,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl From<SalesColleague> for SalesStaffResponse {
    fn from(colleague: SalesColleague) -> Self {
        Self {
            id: colleague.id,
            name: colleague.name,
            short_name: colleague.short_name,
            commission_rate: colleague.commission_rate,
            is_active: colleague.is_active,
            created_at: colleague.created_at,
            updated_at: colleague.updated_at,
        }
    }
}

/// What the till and invoice screens need: no commission rate.
#[derive(Debug, Serialize, ToSchema)]
pub struct SalesStaffOption {
    pub id: Uuid,
    pub name: String,
    pub short_name: Option<String>,
}

impl From<SalesColleague> for SalesStaffOption {
    fn from(colleague: SalesColleague) -> Self {
        Self {
            id: colleague.id,
            name: colleague.name,
            short_name: colleague.short_name,
        }
    }
}

#[utoipa::path(tag = "sales-staff", params(SalesStaffQuery), responses((status = 200, body = Vec<SalesStaffResponse>)))]
#[get("/api/v1/sales-staff")]
async fn list_sales_staff(staff: Staff, query: Query<SalesStaffQuery>) -> Reply {
    let found = staff
        .run(Require::OWNER, query, |tx, query| {
            let active = match query.status {
                SalesStaffStatus::Active => Some(true),
                SalesStaffStatus::Inactive => Some(false),
                SalesStaffStatus::All => None,
            };
            sales_staff::list(tx, active)
        })
        .await?;
    ok(found
        .into_iter()
        .map(SalesStaffResponse::from)
        .collect::<Vec<_>>())
}

#[utoipa::path(tag = "sales-staff", responses((status = 200, body = Vec<SalesStaffOption>)))]
#[get("/api/v1/sales-staff/options")]
async fn list_sales_staff_options(staff: Staff) -> Reply {
    let found = staff
        .run(Require::SALES_STAFF_OPTIONS, (), |tx, ()| {
            sales_staff::list(tx, Some(true))
        })
        .await?;
    ok(found
        .into_iter()
        .map(SalesStaffOption::from)
        .collect::<Vec<_>>())
}

#[utoipa::path(tag = "sales-staff", responses((status = 201, body = SalesStaffResponse)))]
#[post("/api/v1/sales-staff")]
async fn create_sales_staff(staff: Staff, body: Json<SalesStaffCreate>) -> Reply {
    let colleague = staff
        .run(Require::OWNER, body, |tx, body| {
            let new = NewSalesColleague {
                name: body.name,
                short_name: short_name(body.short_name),
                commission_rate: body.commission_rate,
                is_active: body.is_active,
            };
            sales_staff::create(tx, &new)
        })
        .await?;
    created(SalesStaffResponse::from(colleague))
}

#[utoipa::path(tag = "sales-staff", responses((status = 200, body = SalesStaffResponse)))]
#[patch("/api/v1/sales-staff/{staff_id}")]
async fn update_sales_staff(staff: Staff, id: Path<Uuid>, body: Json<SalesStaffUpdate>) -> Reply {
    let colleague = staff
        .run(Require::OWNER, (id, body), |tx, (id, body)| {
            let change = SalesColleagueChange {
                name: body.name.into_option(),
                short_name: body.short_name.into_option().map(short_name),
                commission_rate: body.commission_rate.into_option(),
                is_active: body.is_active.into_option(),
            };
            sales_staff::update(tx, id, change)
        })
        .await?;
    ok(SalesStaffResponse::from(colleague))
}

#[utoipa::path(tag = "sales-staff", responses((status = 204)))]
#[delete("/api/v1/sales-staff/{staff_id}")]
async fn delete_sales_staff(staff: Staff, id: Path<Uuid>) -> Reply {
    staff.run(Require::OWNER, id, sales_staff::delete).await?;
    no_content()
}
