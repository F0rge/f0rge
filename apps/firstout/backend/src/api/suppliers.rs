//! Suppliers.

use actix_web::{get, patch, post};
use serde::Serialize;
use utoipa::ToSchema;
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Json, Path, Query},
    input::{Patch, matches_pattern, max_length, min_length},
    party_archive::{ArchiveQuery, PartyArchiveUpdate},
    reply::{Reply, created, ok},
    session::Staff,
};
use crate::{
    application::suppliers,
    domain::{
        party_archive::PartyArchiveCounts,
        permissions::Require,
        suppliers::{NewSupplier, Supplier, SupplierChange, SupplierSummary},
        time::Timestamp,
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_suppliers)
        .service(list_supplier_options)
        .service(supplier_archive_counts)
        .service(get_supplier)
        .service(archive_supplier)
        .service(update_supplier)
        .service(create_supplier);
}

input! {
    #[derive(Debug)]
    pub struct SupplierListQuery {
        pub archived: bool = false;
    }
}

input! {
    #[derive(Debug)]
    pub struct SupplierCreate {
        pub name: String, [min_length(1)];
        pub default_currency: Option<String> = None, [max_length(3)];
        pub vat_number: Option<String> = None, [max_length(64)];
        pub address: Option<String> = None;
    }
}

fn three_letters(text: &str) -> bool {
    text.len() == 3 && text.bytes().all(|byte| byte.is_ascii_alphabetic())
}

input! {
    #[derive(Debug)]
    pub struct SupplierUpdate {
        pub name: Patch<String>, [min_length(1)];
        pub default_currency: Patch<String>, [matches_pattern("^[A-Za-z]{3}$", three_letters)];
        pub vat_number: Patch<String>, [max_length(64)];
        pub address: Patch<String>;
    }
    strict
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SupplierResponse {
    pub id: Uuid,
    pub name: String,
    pub is_archived: bool,
    pub default_currency: String,
    pub vat_number: Option<String>,
    pub address: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl From<Supplier> for SupplierResponse {
    fn from(supplier: Supplier) -> Self {
        Self {
            id: supplier.id,
            name: supplier.name,
            is_archived: supplier.is_archived,
            default_currency: supplier.default_currency,
            vat_number: supplier.vat_number,
            address: supplier.address,
            created_at: supplier.created_at,
            updated_at: supplier.updated_at,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SupplierOption {
    pub id: Uuid,
    pub name: String,
    pub default_currency: String,
    pub is_archived: bool,
}

impl From<SupplierSummary> for SupplierOption {
    fn from(supplier: SupplierSummary) -> Self {
        Self {
            id: supplier.id,
            name: supplier.name,
            default_currency: supplier.default_currency,
            is_archived: supplier.is_archived,
        }
    }
}

#[utoipa::path(tag = "suppliers", params(SupplierListQuery), responses((status = 200, body = Vec<SupplierResponse>)))]
#[get("/api/v1/suppliers")]
async fn list_suppliers(staff: Staff, query: Query<SupplierListQuery>) -> Reply {
    let found = staff
        .run(Require::STAFF, query, |tx, query| {
            suppliers::list(tx, query.archived)
        })
        .await?;
    ok(found
        .into_iter()
        .map(SupplierResponse::from)
        .collect::<Vec<_>>())
}

#[utoipa::path(tag = "suppliers", params(ArchiveQuery), responses((status = 200, body = Vec<SupplierOption>)))]
#[get("/api/v1/suppliers/options")]
async fn list_supplier_options(staff: Staff, query: Query<ArchiveQuery>) -> Reply {
    let found = staff
        .run(Require::STAFF, query, |tx, query| {
            suppliers::list_options(tx, query.archived.is_archived())
        })
        .await?;
    ok(found
        .into_iter()
        .map(SupplierOption::from)
        .collect::<Vec<_>>())
}

#[utoipa::path(tag = "suppliers", responses((status = 200, body = PartyArchiveCounts)))]
#[get("/api/v1/suppliers/archive-counts")]
async fn supplier_archive_counts(staff: Staff) -> Reply {
    ok(staff
        .run(Require::STAFF, (), |tx, ()| suppliers::archive_counts(tx))
        .await?)
}

#[utoipa::path(tag = "suppliers", responses((status = 200, body = SupplierResponse)))]
#[get("/api/v1/suppliers/{supplier_id}")]
async fn get_supplier(staff: Staff, id: Path<Uuid>) -> Reply {
    let supplier = staff.run(Require::STAFF, id, suppliers::get).await?;
    ok(SupplierResponse::from(supplier))
}

#[utoipa::path(tag = "suppliers", responses((status = 200, body = SupplierResponse)))]
#[patch("/api/v1/suppliers/{supplier_id}/archive")]
async fn archive_supplier(staff: Staff, id: Path<Uuid>, body: Json<PartyArchiveUpdate>) -> Reply {
    let supplier = staff
        .run(Require::CATALOGUE_MUTATE, (id, body), |tx, (id, body)| {
            suppliers::set_archived(tx, id, body.is_archived)
        })
        .await?;
    ok(SupplierResponse::from(supplier))
}

#[utoipa::path(tag = "suppliers", responses((status = 200, body = SupplierResponse)))]
#[patch("/api/v1/suppliers/{supplier_id}")]
async fn update_supplier(staff: Staff, id: Path<Uuid>, body: Json<SupplierUpdate>) -> Reply {
    let supplier = staff
        .run(Require::CATALOGUE_MUTATE, (id, body), |tx, (id, body)| {
            let change = SupplierChange {
                name: body.name.into_option(),
                default_currency: body.default_currency.into_option(),
                vat_number: body.vat_number.into_option(),
                address: body.address.into_option(),
            };
            suppliers::update(tx, id, change)
        })
        .await?;
    ok(SupplierResponse::from(supplier))
}

#[utoipa::path(tag = "suppliers", responses((status = 201, body = SupplierResponse)))]
#[post("/api/v1/suppliers")]
async fn create_supplier(staff: Staff, body: Json<SupplierCreate>) -> Reply {
    let supplier = staff
        .run(Require::CATALOGUE_MUTATE, body, |tx, body| {
            let new = NewSupplier {
                name: body.name,
                default_currency: body.default_currency,
                vat_number: body.vat_number,
                address: body.address,
            };
            suppliers::create(tx, &new)
        })
        .await?;
    created(SupplierResponse::from(supplier))
}
