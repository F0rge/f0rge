//! Filing, finding and downloading supplier proformas.

use actix_web::{HttpRequest, get, patch, post};
use chrono::NaiveDate;
use utoipa::ToSchema;
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Form, FormFields, Json, Path, Query},
    party_archive::PartyArchiveUpdate,
    reply::{Reply, created, ok},
    session::Staff,
    stored_files::{BinaryDownload, stored_document},
};
use crate::{
    application::proformas,
    domain::{
        permissions::Require,
        proformas::{NewProforma, ProformaOption, ProformaResponse},
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_proformas)
        .service(create_proforma)
        .service(list_proforma_options)
        .service(archive_proforma)
        .service(get_proforma_file)
        .service(get_proforma);
}

input! {
    #[derive(Debug)]
    pub struct ProformaQuery {
        pub archived: bool = false;
    }
}

input! {
    #[derive(Debug)]
    pub struct ProformaOptionsQuery {
        pub supplier_id: Option<Uuid> = None;
    }
}

input! {
    #[derive(Debug)]
    pub struct ProformaForm {
        pub supplier_id: Uuid;
        pub invoice_number: String;
        pub invoice_date: NaiveDate;
        pub currency: Option<String> = None;
    }
}

impl FormFields for ProformaForm {
    const REQUIRED_FILES: &'static [&'static str] = &["file"];
    const ISSUE_ORDER: &'static [&'static str] = &[
        "supplier_id",
        "invoice_number",
        "invoice_date",
        "currency",
        "file",
    ];
}

#[derive(ToSchema)]
#[allow(dead_code)] // Read by the OpenAPI document.
#[schema(as = Body_create_proforma_api_v1_proformas_post)]
struct ProformaUpload {
    supplier_id: Uuid,
    invoice_number: String,
    invoice_date: NaiveDate,
    currency: Option<String>,
    #[schema(value_type = String, format = Binary)]
    file: Vec<u8>,
}

#[utoipa::path(tag = "proformas", params(ProformaQuery), responses((status = 200, body = Vec<ProformaResponse>)))]
#[get("/api/v1/proformas")]
async fn list_proformas(staff: Staff, query: Query<ProformaQuery>) -> Reply {
    ok(staff
        .run(Require::STAFF, query, |tx, query| {
            proformas::list(tx, query.archived)
        })
        .await?)
}

#[utoipa::path(tag = "proformas", params(ProformaOptionsQuery), responses((status = 200, body = Vec<ProformaOption>)))]
#[get("/api/v1/proformas/options")]
async fn list_proforma_options(staff: Staff, query: Query<ProformaOptionsQuery>) -> Reply {
    ok(staff
        .run(Require::STAFF, query, |tx, query| {
            proformas::options(tx, query.supplier_id)
        })
        .await?)
}

#[utoipa::path(tag = "proformas", responses((status = 200, body = ProformaResponse)))]
#[patch("/api/v1/proformas/{proforma_id}/archive")]
async fn archive_proforma(
    staff: Staff,
    proforma_id: Path<Uuid>,
    body: Json<PartyArchiveUpdate>,
) -> Reply {
    ok(staff
        .run(
            Require::CATALOGUE_MUTATE,
            (proforma_id, body),
            |tx, (id, body)| proformas::set_archived(tx, id, body.is_archived),
        )
        .await?)
}

#[utoipa::path(tag = "proformas", request_body(content = ProformaUpload, content_type = "multipart/form-data"), responses((status = 201, body = ProformaResponse)))]
#[post("/api/v1/proformas")]
async fn create_proforma(staff: Staff, form: Form<ProformaForm>) -> Reply {
    created(
        staff
            .run(
                Require::CATALOGUE_MUTATE,
                form,
                |tx, (form, mut uploads)| {
                    let data = uploads.take("file").map_or_else(Vec::new, |file| file.data);
                    proformas::create(
                        tx,
                        NewProforma {
                            supplier_id: form.supplier_id,
                            invoice_number: &form.invoice_number,
                            invoice_date: form.invoice_date,
                            currency: form.currency.as_deref().unwrap_or_default(),
                        },
                        &data,
                    )
                },
            )
            .await?,
    )
}

#[utoipa::path(tag = "proformas", responses((status = 200, body = ProformaResponse)))]
#[get("/api/v1/proformas/{proforma_id}")]
async fn get_proforma(staff: Staff, proforma_id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::STAFF, proforma_id, proformas::get)
        .await?)
}

#[utoipa::path(tag = "proformas", responses((status = 200, content(
    (inline(BinaryDownload) = "application/pdf"),
    (inline(BinaryDownload) = "image/jpeg"),
    (inline(BinaryDownload) = "image/png"),
), headers(("Content-Disposition" = String)))))]
#[get("/api/v1/proformas/{proforma_id}/file")]
async fn get_proforma_file(staff: Staff, req: HttpRequest, proforma_id: Path<Uuid>) -> Reply {
    let (tenant, proforma) = staff
        .run(Require::STAFF, proforma_id, |tx, id| {
            Ok((tx.team_id()?, proformas::get(tx, id)?))
        })
        .await?;
    stored_document(
        &req,
        tenant,
        Some(proforma.pdf_storage_key),
        &format!("{}.pdf", proforma.invoice_number),
        "Proforma file not found",
    )
    .await
}
