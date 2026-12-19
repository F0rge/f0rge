use actix_web::post;
use utoipa::ToSchema;
use utoipa_actix_web::service_config::ServiceConfig;

use super::{
    extract::{Form, FormFields, Uploads},
    reply::{Reply, ok},
    session::Staff,
};
use crate::{
    application::catalogue_imports,
    domain::{
        catalogue_imports::{
            CatalogueImportCommitResponse, CatalogueImportPreviewResponse, ImportUpload,
        },
        error::{Error, Issue, Result},
        permissions::Require,
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(preview_catalogue_import)
        .service(commit_catalogue_import);
}

input! {
    #[derive(Debug)]
    struct CatalogueImportForm {
        pub soh: Option<String> = None;
        pub inventory_map: Option<String> = None;
        pub soh_map: Option<String> = None;
    }
}

impl FormFields for CatalogueImportForm {
    const REQUIRED_FILES: &'static [&'static str] = &["inventory"];
}

fn upload_schema() -> utoipa::openapi::RefOr<utoipa::openapi::Schema> {
    use utoipa::openapi::{
        ObjectBuilder,
        extensions::ExtensionsBuilder,
        schema::{AnyOfBuilder, Type},
    };

    let file = ObjectBuilder::new()
        .schema_type(Type::String)
        .content_media_type("application/octet-stream")
        .build();
    let nullable_file = AnyOfBuilder::new()
        .item(file.clone())
        .item(ObjectBuilder::new().schema_type(Type::Null));
    let nullable_text = <Option<String> as super::input::FromInput>::schema_ref();
    let marker = ExtensionsBuilder::new()
        .add(super::input::REQUEST_MODEL, true)
        .build();

    ObjectBuilder::new()
        .property("inventory", file)
        .required("inventory")
        .property("soh", nullable_file)
        .property("inventory_map", nullable_text.clone())
        .property("soh_map", nullable_text)
        .extensions(Some(marker))
        .into()
}

macro_rules! named_upload {
    ($name:ident, $contract:literal) => {
        struct $name;

        impl utoipa::PartialSchema for $name {
            fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::Schema> {
                upload_schema()
            }
        }

        impl ToSchema for $name {
            fn name() -> std::borrow::Cow<'static, str> {
                $contract.into()
            }
        }
    };
}

named_upload!(
    PreviewImportBody,
    "Body_preview_catalogue_import_api_v1_imports_preview_post"
);
named_upload!(
    CommitImportBody,
    "Body_commit_catalogue_import_api_v1_imports_commit_post"
);

fn upload(form: CatalogueImportForm, mut files: Uploads) -> Result<ImportUpload> {
    let inventory = files
        .take_all("inventory")
        .pop()
        .map(|file| file.data)
        .unwrap_or_default();
    let soh = files.take_all("soh").pop().map(|file| file.data);
    if soh.is_none()
        && let Some(text) = form.soh
    {
        return Err(Error::Invalid(vec![Issue {
            kind: "value_error".into(),
            loc: vec!["body".into(), "soh".into()],
            msg: "Value error, Expected UploadFile, received: <class 'str'>".into(),
            input: text.into(),
            ctx: Some(serde_json::json!({"error": {}})),
        }]));
    }
    Ok(ImportUpload {
        inventory,
        soh,
        inventory_map: form.inventory_map,
        soh_map: form.soh_map,
    })
}

#[utoipa::path(
    tag = "imports",
    request_body(content = PreviewImportBody, content_type = "multipart/form-data"),
    responses((status = 200, body = CatalogueImportPreviewResponse))
)]
#[post("/api/v1/imports/preview")]
async fn preview_catalogue_import(staff: Staff, form: Form<CatalogueImportForm>) -> Reply {
    ok(staff
        .run(Require::CATALOGUE_MUTATE, form, |tx, (form, files)| {
            catalogue_imports::preview(tx, &upload(form, files)?)
        })
        .await?)
}

#[utoipa::path(
    tag = "imports",
    request_body(content = CommitImportBody, content_type = "multipart/form-data"),
    responses((status = 200, body = CatalogueImportCommitResponse))
)]
#[post("/api/v1/imports/commit")]
async fn commit_catalogue_import(staff: Staff, form: Form<CatalogueImportForm>) -> Reply {
    ok(staff
        .run(Require::CATALOGUE_MUTATE, form, |tx, (form, files)| {
            catalogue_imports::commit(tx, &upload(form, files)?)
        })
        .await?)
}
