//! Supplier document review, confirmation and guided catalogue creation.

use actix_web::post;
use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde_json::Value;
use utoipa::ToSchema;
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Form, FormFields, Json, Uploads},
    input::{FromInput, Patch, Reader, ge, gt, max_length, min_length},
    reply::{Reply, ok},
    session::Staff,
    skus::TidyText,
};
use crate::{
    application::document_intake,
    domain::{
        document_intake::{
            ConfirmCharge, ConfirmLine, ConfirmProforma, IntakeSkuResponse, NewSupplierDetails,
            ProformaConfirmResponse, ProformaReview, SkuSuggestion, SuggestionInput, Upload,
        },
        error::{Error, Result},
        permissions::Require,
        sku_changes::NewSku,
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(extract_proforma)
        .service(confirm_proforma)
        .service(suggest_sku)
        .service(create_intake_sku);
}

input! {
    #[derive(Debug)]
    pub struct NewSupplierIn {
        pub name: String, [min_length(1), max_length(255)];
        pub vat_number: Option<String> = None, [max_length(64)];
        pub address: Option<String> = None;
        pub default_currency: Option<String> = None, [max_length(3)];
    }
}

input! {
    #[derive(Debug)]
    pub struct ChargeIn {
        pub description: String, [min_length(1), max_length(255)];
        pub amount: Decimal, [ge(0)];
    }
}

input! {
    #[derive(Debug)]
    pub struct ConfirmLineIn {
        pub supplier_code: Option<String> = None, [max_length(128)];
        pub description: String, [min_length(1), max_length(512)];
        pub qty: i64, [ge(1)];
        pub unit_price: Decimal, [gt(0)];
        pub discount_percent: Option<Decimal> = None;
        pub vat_rate: Option<Decimal> = None;
        pub sku_id: Option<Uuid> = None;
        pub skip: bool = false;
    }
}

input! {
    #[derive(Debug)]
    pub struct ProformaConfirmIn {
        pub supplier_id: Option<Uuid> = None;
        pub create_supplier: Option<NewSupplierIn> = None;
        pub document_number: String, [min_length(1), max_length(64)];
        pub document_date: NaiveDate;
        pub currency: String, [min_length(3), max_length(3)];
        pub payment_terms: Option<String> = None;
        pub deposit: Option<String> = None;
        pub vat_total: Option<Decimal> = None;
        pub total: Option<Decimal> = None;
        pub charges: Vec<ChargeIn> = Vec::new() => factory;
        pub lines: Vec<ConfirmLineIn>, [min_length(1)];
        pub submit_for_approval: bool = false;
    }
}

impl From<ProformaConfirmIn> for ConfirmProforma {
    fn from(body: ProformaConfirmIn) -> Self {
        Self {
            supplier_id: body.supplier_id,
            create_supplier: body.create_supplier.map(|supplier| NewSupplierDetails {
                name: supplier.name,
                vat_number: supplier.vat_number,
                address: supplier.address,
                default_currency: supplier.default_currency,
            }),
            document_number: body.document_number,
            document_date: body.document_date,
            currency: body.currency,
            payment_terms: body.payment_terms,
            deposit: body.deposit,
            vat_total: body.vat_total,
            total: body.total,
            charges: body
                .charges
                .into_iter()
                .map(|charge| ConfirmCharge {
                    description: charge.description,
                    amount: charge.amount,
                })
                .collect(),
            lines: body
                .lines
                .into_iter()
                .map(|line| ConfirmLine {
                    supplier_code: line.supplier_code,
                    description: line.description,
                    qty: line.qty,
                    unit_price: line.unit_price,
                    discount_percent: line.discount_percent,
                    vat_rate: line.vat_rate,
                    sku_id: line.sku_id,
                    skip: line.skip,
                })
                .collect(),
            submit_for_approval: body.submit_for_approval,
        }
    }
}

input! {
    #[derive(Debug)]
    pub struct SkuSuggestIn {
        pub description: String, [min_length(1)];
        pub supplier_code: Option<String> = None;
        pub unit_price: Option<Decimal> = None;
        pub currency: Option<String> = None;
        pub vat_rate: Option<Decimal> = None;
        pub hint: Option<String> = None;
        pub supplier_id: Option<Uuid> = None;
    }
}

input! {
    #[derive(Debug)]
    pub struct IntakeSkuCreate {
        pub our_ref: String, [min_length(1), max_length(64)];
        pub our_barcode: String, [min_length(1), max_length(64)];
        pub name: String, [min_length(1)];
        pub design: String, [min_length(1)];
        pub fabric: Patch<String>, [min_length(1), max_length(255)];
        pub supplier_ref: Option<String> = None, [max_length(64)];
        pub category: Patch<String>, [max_length(64)];
        pub category_id: Patch<Uuid>;
        pub subcategory_id: Patch<Uuid>;
        pub colour_name: Patch<TidyText>, [max_length(64)];
        pub main_material_id: Patch<Uuid>;
        pub carton_count: i32 = 1, [ge(1)];
        pub supplier_id: Uuid;
        pub supplier_sku: Option<String> = None, [max_length(128)];
        pub latest_price: Option<Decimal> = None, [gt(0)];
    }
}

impl IntakeSkuCreate {
    fn new_sku(&self) -> NewSku {
        let mut sku = NewSku::new(&self.our_ref, &self.name, &self.design);
        sku.our_barcode = Some(self.our_barcode.clone());
        sku.supplier_ref.clone_from(&self.supplier_ref);
        sku.carton_count = self.carton_count;
        sku.catalogue.fabric = self.fabric.clone().into_option();
        sku.catalogue.category = self.category.clone().into_option();
        sku.catalogue.category_id = self.category_id.into_option();
        sku.catalogue.subcategory_id = self.subcategory_id.into_option();
        sku.catalogue.colour_name = self.colour_name.clone().cleaned();
        sku.catalogue.main_material_id = self.main_material_id.into_option();
        sku
    }
}

input! {
    #[derive(Debug)]
    pub struct ExtractForm {}
}

impl FormFields for ExtractForm {
    const REQUIRED_FILES: &'static [&'static str] = &["file"];
}

input! {
    #[derive(Debug)]
    pub struct ConfirmForm {
        pub payload: String;
    }
}

impl FormFields for ConfirmForm {
    const REQUIRED_FILES: &'static [&'static str] = &["file"];
    const ISSUE_ORDER: &'static [&'static str] = &["file", "payload"];
}

#[derive(ToSchema)]
#[allow(dead_code)] // Read by the OpenAPI document.
#[schema(as = Body_extract_proforma_api_v1_document_intake_proformas_extract_post)]
struct ExtractUploadBody {
    #[schema(value_type = String, format = Binary)]
    file: Vec<u8>,
}

#[derive(ToSchema)]
#[allow(dead_code)] // Read by the OpenAPI document.
#[schema(as = Body_confirm_proforma_api_v1_document_intake_proformas_confirm_post)]
struct ConfirmUploadBody {
    #[schema(value_type = String, format = Binary)]
    file: Vec<u8>,
    payload: String,
}

fn file(mut uploads: Uploads) -> Upload {
    uploads.take("file").map_or(
        Upload {
            filename: String::new(),
            content_type: None,
            data: Vec::new(),
        },
        |file| Upload {
            filename: file.filename,
            content_type: file.content_type,
            data: file.data,
        },
    )
}

fn payload(value: &str) -> Result<ConfirmProforma> {
    let bad_payload = || Error::validation("Check the supplier, date, and lines before saving.");
    let value: Value = serde_json::from_str(value).map_err(|_| bad_payload())?;
    let mut reader = Reader::default();
    let data = ProformaConfirmIn::read(&value, &mut reader, &Ok);
    reader
        .finish(data)
        .map(ConfirmProforma::from)
        .map_err(|_| bad_payload())
}

#[utoipa::path(tag = "document-intake", request_body(content = ExtractUploadBody, content_type = "multipart/form-data"), responses((status = 200, body = ProformaReview)))]
#[post("/api/v1/document-intake/proformas/extract")]
async fn extract_proforma(staff: Staff, form: Form<ExtractForm>) -> Reply {
    ok(staff
        .run_steps(Require::CATALOGUE_MUTATE, form, |steps, (_, uploads)| {
            let (document, usage) = document_intake::extract(steps.state(), &file(uploads))?;
            steps.tx(|tx| document_intake::review_extraction(tx, document, usage))
        })
        .await?)
}

#[utoipa::path(tag = "document-intake", request_body(content = ConfirmUploadBody, content_type = "multipart/form-data"), responses((status = 200, body = ProformaConfirmResponse)))]
#[post("/api/v1/document-intake/proformas/confirm")]
async fn confirm_proforma(staff: Staff, form: Form<ConfirmForm>) -> Reply {
    ok(staff
        .run(Require::CATALOGUE_MUTATE, form, |tx, (form, uploads)| {
            document_intake::confirm(tx, &file(uploads), &payload(&form.payload)?)
        })
        .await?)
}

#[utoipa::path(tag = "document-intake", responses((status = 200, body = SkuSuggestion)))]
#[post("/api/v1/document-intake/sku-suggestions")]
async fn suggest_sku(staff: Staff, body: Json<SkuSuggestIn>) -> Reply {
    ok(staff
        .run_steps(Require::CATALOGUE_MUTATE, body, |steps, body| {
            let input = SuggestionInput {
                description: body.description,
                supplier_code: body.supplier_code,
                unit_price: body.unit_price,
                vat_rate: body.vat_rate,
                hint: body.hint,
            };
            let hinted = document_intake::read_sku_hint(steps.state(), &input)?;
            steps.tx(|tx| document_intake::suggest(tx, &input, hinted))
        })
        .await?)
}

#[utoipa::path(tag = "document-intake", responses((status = 200, body = IntakeSkuResponse)))]
#[post("/api/v1/document-intake/skus")]
async fn create_intake_sku(staff: Staff, body: Json<IntakeSkuCreate>) -> Reply {
    ok(staff
        .run(Require::CATALOGUE_MUTATE, body, |tx, body| {
            document_intake::create_sku(
                tx,
                &body.new_sku(),
                body.supplier_id,
                body.supplier_sku.as_deref(),
                body.latest_price,
            )
        })
        .await?)
}
