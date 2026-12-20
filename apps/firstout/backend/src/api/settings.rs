//! Company settings, the logo, and how customer documents print.

use actix_web::{FromRequest, HttpRequest, get, patch, post, put};
use rust_decimal::Decimal;
use serde::Serialize;
use utoipa::ToSchema;
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{FormFields, Json},
    input::{Fault, Patch, StrictInt, ge, le, matches_pattern, max_length, min_length},
    quotes::BinaryPdf,
    reply::{Reply, ok, pdf},
    session::{Staff, app_state, blocking},
    stored_files::{
        BinaryDownload, StoredImage, admit_photo_read, photo_decoder, photo_form,
        stored_image_admitted,
    },
};
use crate::{
    application::settings::{self, Company},
    domain::{
        document_template::{
            Density, DocumentColumns, DocumentFont, DocumentKind, DocumentSection,
            DocumentTemplate, DocumentWording, DocumentWordingSet, LOGO_HEIGHTS, LogoPosition,
            MAX_FOOTER, MAX_NUMBER_LABEL, MAX_TERMS, MAX_TITLE, SectionKey, TableHeader,
            each_section_once, is_colour, not_blank, with_missing_sections,
        },
        error::Error,
        permissions::Require,
        stored_files::UPLOAD_LONGEST_EDGE,
        team_settings::{SequenceChange, SettingsChange},
        vat::vat_percent,
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(get_settings)
        .service(update_settings)
        .service(upload_logo)
        .service(get_logo)
        .service(get_document_template)
        .service(update_document_template)
        .service(preview_document_template);
}

input! {
    #[derive(Debug)]
    pub struct DocumentSequenceUpdateItem {
        pub doc_type: String;
        pub prefix: Option<String> = None;
        pub padding: Option<i32> = None, [ge(1), le(12)];
    }
}

input! {
    #[derive(Debug)]
    pub struct SettingsUpdate {
        pub financial_year_start_month: Patch<i32>, [ge(1), le(12)];
        pub label_width_mm: Patch<i32>, [ge(20), le(300)];
        pub label_height_mm: Patch<i32>, [ge(10), le(300)];
        pub label_show_name: Patch<bool>;
        pub label_show_reference: Patch<bool>;
        pub label_show_barcode: Patch<bool>;
        pub label_show_logo: Patch<bool>;
        pub vat_rate: Patch<Decimal>, [ge(0), le(1)];
        pub home_currency: Patch<String>, [min_length(3), max_length(3)];
        pub always_prefer_warehouse: Patch<bool>;
        pub pick_priority: Patch<Vec<Uuid>>;
        pub legal_name: Patch<String>, [min_length(1)];
        pub trading_name: Patch<String>;
        pub address: Patch<String>;
        pub vat_number: Patch<String>;
        pub cipc_number: Patch<String>;
        pub bank_name: Patch<String>;
        pub bank_account: Patch<String>;
        pub bank_branch_code: Patch<String>;
        pub payment_terms_days: Patch<i32>, [ge(0), le(365)];
        pub default_receive_location_id: Patch<Uuid>;
        pub default_till_location_id: Patch<Uuid>;
        pub max_till_discount_percent: Patch<Decimal>, [ge(0), le(100)];
        pub po_approval_threshold_zar: Patch<Decimal>, [ge(0)];
        pub session_ttl_hours: Patch<i32>, [ge(1), le(720)];
        pub till_hold_hours: Patch<StrictInt>, [ge(1), le(24)];
        pub document_sequences: Patch<Vec<DocumentSequenceUpdateItem>>;
    }
}

impl From<SettingsUpdate> for SettingsChange {
    fn from(body: SettingsUpdate) -> Self {
        let sequence = |item: DocumentSequenceUpdateItem| SequenceChange {
            doc_type: item.doc_type,
            prefix: item.prefix,
            padding: item.padding,
        };
        let sequences =
            |items: Vec<DocumentSequenceUpdateItem>| items.into_iter().map(sequence).collect();
        Self {
            financial_year_start_month: body.financial_year_start_month.into_option(),
            label_width_mm: body.label_width_mm.into_option(),
            label_height_mm: body.label_height_mm.into_option(),
            label_show_name: body.label_show_name.into_option(),
            label_show_reference: body.label_show_reference.into_option(),
            label_show_barcode: body.label_show_barcode.into_option(),
            label_show_logo: body.label_show_logo.into_option(),
            vat_rate: body.vat_rate.into_option(),
            home_currency: body.home_currency.into_option(),
            always_prefer_warehouse: body.always_prefer_warehouse.into_option(),
            pick_priority: body.pick_priority.into_option(),
            legal_name: body.legal_name.into_option(),
            trading_name: body.trading_name.into_option(),
            address: body.address.into_option(),
            vat_number: body.vat_number.into_option(),
            cipc_number: body.cipc_number.into_option(),
            bank_name: body.bank_name.into_option(),
            bank_account: body.bank_account.into_option(),
            bank_branch_code: body.bank_branch_code.into_option(),
            payment_terms_days: body.payment_terms_days.into_option(),
            default_receive_location_id: body.default_receive_location_id.into_option(),
            default_till_location_id: body.default_till_location_id.into_option(),
            max_till_discount_percent: body.max_till_discount_percent.into_option(),
            po_approval_threshold_zar: body.po_approval_threshold_zar.into_option(),
            session_ttl_hours: body.session_ttl_hours.into_option(),
            // From 1 to 24.
            till_hold_hours: (body.till_hold_hours.into_option())
                .map(|hours| hours.and_then(|hours| i32::try_from(hours.0).ok())),
            document_sequences: (body.document_sequences.into_option())
                .map(|items| items.map(sequences)),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DocumentSequenceResponse {
    pub doc_type: String,
    pub prefix: String,
    pub padding: i32,
    pub next_value: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SettingsResponse {
    pub financial_year_start_month: i32,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub vat_rate: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub vat_percent: Decimal,
    pub home_currency: String,
    pub defaults_locked: bool,
    pub warning: Option<String>,
    pub always_prefer_warehouse: bool,
    pub pick_priority: Vec<Uuid>,
    pub legal_name: String,
    pub trading_name: Option<String>,
    pub address: String,
    pub vat_number: String,
    pub cipc_number: Option<String>,
    pub bank_name: Option<String>,
    pub bank_account: Option<String>,
    pub bank_branch_code: Option<String>,
    pub payment_terms_days: i32,
    pub default_receive_location_id: Option<Uuid>,
    pub default_till_location_id: Option<Uuid>,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub max_till_discount_percent: Option<Decimal>,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub po_approval_threshold_zar: Option<Decimal>,
    pub session_ttl_hours: i32,
    pub till_hold_hours: i32,
    pub label_width_mm: i32,
    pub label_height_mm: i32,
    pub label_show_name: bool,
    pub label_show_reference: bool,
    pub label_show_barcode: bool,
    pub label_show_logo: bool,
    pub has_logo: bool,
    pub document_sequences: Vec<DocumentSequenceResponse>,
}

const CHANGED_DEFAULTS: &str = "Firstout V1 defaults are VAT 15% and home currency ZAR. \
                                Changing these does not file with SARS.";

impl TryFrom<Company> for SettingsResponse {
    type Error = Error;

    fn try_from((settings, sequences): Company) -> Result<Self, Error> {
        let defaults_locked = settings.has_default_books();
        Ok(Self {
            vat_percent: vat_percent(settings.vat_rate),
            defaults_locked,
            warning: (!defaults_locked).then(|| CHANGED_DEFAULTS.into()),
            pick_priority: settings.pick_priority_ids()?,
            has_logo: settings.logo_storage_key.is_some_and(|key| !key.is_empty()),
            financial_year_start_month: settings.financial_year_start_month,
            vat_rate: settings.vat_rate,
            home_currency: settings.home_currency,
            always_prefer_warehouse: settings.always_prefer_warehouse,
            legal_name: settings.legal_name,
            trading_name: settings.trading_name,
            address: settings.address,
            vat_number: settings.vat_number,
            cipc_number: settings.cipc_number,
            bank_name: settings.bank_name,
            bank_account: settings.bank_account,
            bank_branch_code: settings.bank_branch_code,
            payment_terms_days: settings.payment_terms_days,
            default_receive_location_id: settings.default_receive_location_id,
            default_till_location_id: settings.default_till_location_id,
            max_till_discount_percent: settings.max_till_discount_percent,
            po_approval_threshold_zar: settings.po_approval_threshold_zar,
            session_ttl_hours: settings.session_ttl_hours,
            till_hold_hours: settings.till_hold_hours,
            label_width_mm: settings.label_width_mm,
            label_height_mm: settings.label_height_mm,
            label_show_name: settings.label_show_name,
            label_show_reference: settings.label_show_reference,
            label_show_barcode: settings.label_show_barcode,
            label_show_logo: settings.label_show_logo,
            document_sequences: sequences
                .into_iter()
                .map(|sequence| DocumentSequenceResponse {
                    doc_type: sequence.doc_type.to_string(),
                    prefix: sequence.prefix,
                    padding: sequence.padding,
                    next_value: sequence.next_value,
                })
                .collect(),
        })
    }
}

#[utoipa::path(tag = "settings", responses((status = 200, body = SettingsResponse)))]
#[get("/api/v1/settings")]
async fn get_settings(staff: Staff) -> Reply {
    let company = staff
        .run(Require::STAFF, (), |tx, ()| settings::get(tx))
        .await?;
    ok(SettingsResponse::try_from(company)?)
}

#[utoipa::path(tag = "settings", responses((status = 200, body = SettingsResponse)))]
#[patch("/api/v1/settings")]
async fn update_settings(staff: Staff, body: Json<SettingsUpdate>) -> Reply {
    let company = staff
        .run(Require::SETTINGS, body, |tx, body| {
            settings::update(tx, &body.into())
        })
        .await?;
    ok(SettingsResponse::try_from(company)?)
}

// The logo.

input! {
    #[derive(Debug)]
    pub struct LogoForm {}
}

impl FormFields for LogoForm {
    const REQUIRED_FILES: &'static [&'static str] = &["logo"];
}

/// The form as the OpenAPI document shows it.
#[derive(ToSchema)]
#[allow(dead_code)] // Read by the document only.
struct LogoBody {
    #[schema(value_type = String, format = Binary)]
    logo: Vec<u8>,
}

#[utoipa::path(
    tag = "settings",
    request_body(content = LogoBody, content_type = "multipart/form-data"),
    responses((status = 200, body = SettingsResponse))
)]
#[post("/api/v1/settings/logo")]
async fn upload_logo(
    staff: Staff,
    request: HttpRequest,
    payload: actix_web::web::Payload,
) -> Reply {
    let (upload, form) = photo_form::<LogoForm>(&request, payload, Require::SETTINGS).await?;
    let (data, upload, original_rate, tenant) = staff
        .run(Require::SETTINGS, form, move |tx, (_, mut files)| {
            let (content_type, data) = files.take("logo").map_or_else(Default::default, |file| {
                (file.content_type.unwrap_or_default(), file.data)
            });
            let original_rate = settings::check_logo_upload(tx, &content_type, &data)?;
            Ok((data, upload, original_rate, tx.team_id()?))
        })
        .await?;
    let decoder = photo_decoder(&request).await?;
    let (jpeg, upload) = blocking(move || {
        let jpeg = decoder
            .resize_with_reserve(&data, UPLOAD_LONGEST_EDGE, data.capacity() - data.len())
            .map_err(Error::internal)?;
        Ok((jpeg, upload))
    })
    .await?;
    let before = Staff::extract(&request).await?;
    let after = Staff::extract(&request).await?;
    let state = app_state(&request)?;
    let company = blocking(move || {
        let _admitted = upload;
        let lock = |tx: &mut crate::application::Tx<'_>| {
            if tx.team_id()? != tenant {
                return Err(Error::unauthorized("Invalid membership"));
            }
            settings::lock_logo_write(tx)
        };
        before.write_photo(Require::SETTINGS, lock, |_, _| Ok(()))?;
        let storage = &*state.ports().storage;
        let key = settings::stage_logo(storage, tenant, &jpeg)?;
        drop(jpeg);
        let mut installed = false;
        let result = after.write_photo(Require::SETTINGS, lock, |tx, _| {
            let company = settings::replace_logo(tx, &key, original_rate)?;
            installed = true;
            Ok(company)
        });
        match result {
            Ok((company, replaced)) => {
                if let Some(old) = replaced.filter(|old| *old != key) {
                    settings::delete_logo(storage, tenant, &old);
                }
                Ok(company)
            }
            Err(error) => {
                // A failed commit acknowledgement can leave the row pointing at the new
                // logo. Check under the same team lock before deleting a possibly live file.
                let unused = !installed
                    || state
                        .tx(Some(tenant), |tx| {
                            settings::lock_logo_write(tx)?;
                            Ok(settings::logo_key(tx)?.as_deref() != Some(key.as_str()))
                        })
                        .unwrap_or(false);
                if unused {
                    settings::delete_logo(storage, tenant, &key);
                } else {
                    tracing::warn!("retaining staged logo after uncertain settings write");
                }
                Err(error)
            }
        }
    })
    .await?;
    ok(SettingsResponse::try_from(company)?)
}

#[utoipa::path(tag = "settings", responses((status = 200, body = inline(BinaryDownload), content_type = "image/jpeg")))]
#[get("/api/v1/settings/logo")]
async fn get_logo(staff: Staff, req: HttpRequest) -> Reply {
    let admitted = admit_photo_read(&req)?;
    let (tenant, storage_key, admitted) = staff
        .run(Require::STAFF, (), move |tx, ()| {
            Ok((tx.team_id()?, settings::logo_key(tx)?, admitted))
        })
        .await?;
    let logo = StoredImage {
        tenant,
        storage_key,
        not_found: "Logo not found",
        size: None,
        immutable: false,
    };
    stored_image_admitted(&req, logo, admitted).await
}

// The document template.

input! {
    #[derive(Debug)]
    pub struct DocumentSectionInput {
        pub key: SectionKey;
        pub visible: bool = true;
    }
    strict
}

input! {
    #[derive(Debug)]
    pub struct DocumentColumnsInput {
        pub sku_ref: bool = true;
        pub discount: bool = true;
        pub line_vat: bool = true;
    }
    strict
}

input! {
    #[derive(Debug)]
    pub struct DocumentWordingInput {
        pub title: String, [min_length(1), max_length(MAX_TITLE), filled];
        pub number_label: String, [min_length(1), max_length(MAX_NUMBER_LABEL), filled];
        pub terms: String = String::new(), [max_length(MAX_TERMS)];
    }
    strict
}

input! {
    #[derive(Debug)]
    pub struct DocumentWordingSetInput {
        pub invoice: DocumentWordingInput = DocumentWordingSet::default().invoice.into();
        pub quote: DocumentWordingInput = DocumentWordingSet::default().quote.into();
        pub credit_note: DocumentWordingInput = DocumentWordingSet::default().credit_note.into();
        pub receipt: DocumentWordingInput = DocumentWordingSet::default().receipt.into();
    }
    strict
}

input! {
    #[derive(Debug)]
    pub struct DocumentTemplateInput {
        pub logo_position: LogoPosition = LogoPosition::Right;
        pub logo_height: i32 = 72,
            [ge(i64::from(*LOGO_HEIGHTS.start())), le(i64::from(*LOGO_HEIGHTS.end()))];
        pub accent_colour: String = DocumentTemplate::default().accent_colour,
            [matches_pattern("^#[0-9a-fA-F]{6}$", is_colour), |text: String| Ok(text.to_lowercase())];
        pub font: DocumentFont = DocumentFont::Sans;
        pub density: Density = Density::Comfortable;
        pub table_header: TableHeader = TableHeader::Band;
        pub sections: Vec<DocumentSectionInput> = Vec::new() => factory, [once_each];
        pub columns: DocumentColumnsInput = DocumentColumns::default().into();
        pub wording: DocumentWordingSetInput = DocumentWordingSet::default().into();
        pub footer: String = DocumentTemplate::default().footer, [max_length(MAX_FOOTER)];
        pub show_trading_name: bool = false;
        pub paid_stamp: bool = true;
    }
    strict
}

input! {
    #[derive(Debug)]
    pub struct DocumentTemplatePreview {
        pub template: DocumentTemplateInput;
        pub kind: DocumentKind = DocumentKind::Invoice;
        pub sample_id: Option<Uuid> = None;
    }
    strict
}

fn filled(text: String) -> Result<String, Fault> {
    not_blank(&text).ok_or_else(|| Fault::value_error("must not be blank"))
}

fn once_each(sections: Vec<DocumentSectionInput>) -> Result<Vec<DocumentSectionInput>, Fault> {
    let keys: Vec<SectionKey> = sections.iter().map(|section| section.key).collect();
    if each_section_once(&keys) {
        Ok(sections)
    } else {
        Err(Fault::value_error("each section may appear only once"))
    }
}

impl From<DocumentWording> for DocumentWordingInput {
    fn from(wording: DocumentWording) -> Self {
        Self {
            title: wording.title,
            number_label: wording.number_label,
            terms: wording.terms,
        }
    }
}

impl From<DocumentWordingInput> for DocumentWording {
    fn from(wording: DocumentWordingInput) -> Self {
        Self {
            title: wording.title,
            number_label: wording.number_label,
            terms: wording.terms,
        }
    }
}

impl From<DocumentWordingSet> for DocumentWordingSetInput {
    fn from(wording: DocumentWordingSet) -> Self {
        Self {
            invoice: wording.invoice.into(),
            quote: wording.quote.into(),
            credit_note: wording.credit_note.into(),
            receipt: wording.receipt.into(),
        }
    }
}

impl From<DocumentColumns> for DocumentColumnsInput {
    fn from(columns: DocumentColumns) -> Self {
        Self {
            sku_ref: columns.sku_ref,
            discount: columns.discount,
            line_vat: columns.line_vat,
        }
    }
}

impl From<DocumentTemplateInput> for DocumentTemplate {
    fn from(body: DocumentTemplateInput) -> Self {
        let sections = body.sections.into_iter().map(|section| DocumentSection {
            key: section.key,
            visible: section.visible,
        });
        Self {
            logo_position: body.logo_position,
            logo_height: body.logo_height,
            accent_colour: body.accent_colour,
            font: body.font,
            density: body.density,
            table_header: body.table_header,
            sections: with_missing_sections(sections.collect()),
            columns: DocumentColumns {
                sku_ref: body.columns.sku_ref,
                discount: body.columns.discount,
                line_vat: body.columns.line_vat,
            },
            wording: DocumentWordingSet {
                invoice: body.wording.invoice.into(),
                quote: body.wording.quote.into(),
                credit_note: body.wording.credit_note.into(),
                receipt: body.wording.receipt.into(),
            },
            footer: body.footer,
            show_trading_name: body.show_trading_name,
            paid_stamp: body.paid_stamp,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DocumentTemplateResponse {
    pub template: DocumentTemplate,
    pub defaults: DocumentTemplate,
    pub is_default: bool,
}

impl From<(DocumentTemplate, bool)> for DocumentTemplateResponse {
    fn from((template, is_default): (DocumentTemplate, bool)) -> Self {
        Self {
            template,
            defaults: DocumentTemplate::default(),
            is_default,
        }
    }
}

#[utoipa::path(tag = "settings", responses((status = 200, body = DocumentTemplateResponse)))]
#[get("/api/v1/settings/document-template")]
async fn get_document_template(staff: Staff) -> Reply {
    let saved = staff
        .run(Require::STAFF, (), |tx, ()| settings::document_template(tx))
        .await?;
    ok(DocumentTemplateResponse::from(saved))
}

#[utoipa::path(tag = "settings", responses((status = 200, body = DocumentTemplateResponse)))]
#[put("/api/v1/settings/document-template")]
async fn update_document_template(staff: Staff, body: Json<DocumentTemplateInput>) -> Reply {
    let saved = staff
        .run(Require::SETTINGS, body, |tx, body| {
            settings::save_document_template(tx, &body.into())?;
            settings::document_template(tx)
        })
        .await?;
    ok(DocumentTemplateResponse::from(saved))
}

#[utoipa::path(tag = "settings", responses((status = 200, body = inline(BinaryPdf), content_type = "application/pdf")))]
#[post("/api/v1/settings/document-template/preview")]
async fn preview_document_template(staff: Staff, body: Json<DocumentTemplatePreview>) -> Reply {
    let file = staff
        .run(Require::SETTINGS, body, |tx, body| {
            settings::preview_document(tx, &body.template.into(), body.kind, body.sample_id)
        })
        .await?;
    pdf(file)
}
