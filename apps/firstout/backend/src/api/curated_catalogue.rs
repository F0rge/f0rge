use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashSet},
    pin::Pin,
    rc::Rc,
};

use actix_web::{FromRequest, HttpRequest, mime, post, web};
use futures_util::{Stream, StreamExt, stream};
use rust_decimal::Decimal;
use serde_json::{Map, Value};
use utoipa::ToSchema;
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    input::{
        Fault, FromInput, Patch, Reader, StrictInt, digits, ge, gt, le, max_length, min_length,
        strip,
    },
    reply::{Reply, ok},
    session::Staff,
};
use crate::{
    application::curated_catalogue,
    domain::{
        catalogue_imports::decimal_input,
        curated_catalogue::{
            self as reviewed, CuratedCatalogueResult, MAX_ARCHIVE_BYTES, MAX_CATALOGUE_SKUS,
            ReviewedDetails, Scope,
        },
        error::{Error, Result},
        permissions::Require,
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(import_curated_catalogue);
}

struct CuratedCatalogueUpload;

impl ToSchema for CuratedCatalogueUpload {}

impl utoipa::PartialSchema for CuratedCatalogueUpload {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::Schema> {
        use serde_json::json;
        use utoipa::openapi::{
            ObjectBuilder,
            schema::{KnownFormat, SchemaFormat, Type},
        };

        ObjectBuilder::new()
            .property(
                "archive",
                ObjectBuilder::new()
                    .schema_type(Type::String)
                    .format(Some(SchemaFormat::KnownFormat(KnownFormat::Binary))),
            )
            .required("archive")
            .property(
                "dry_run",
                ObjectBuilder::new()
                    .schema_type(Type::Boolean)
                    .default(Some(json!(true))),
            )
            .property(
                "scope",
                ObjectBuilder::new()
                    .schema_type(Type::String)
                    .enum_values(Some(["catalogue", "sku", "photos"]))
                    .default(Some(json!("catalogue"))),
            )
            .into()
    }
}

#[utoipa::path(
    tag = "skus",
    request_body(content = inline(CuratedCatalogueUpload), content_type = "multipart/form-data"),
    responses((status = 200, body = CuratedCatalogueResult))
)]
#[post("/api/v1/skus/curated-catalogue")]
async fn import_curated_catalogue(
    request: HttpRequest,
    payload: web::Payload,
    staff: Staff,
) -> Reply {
    // Finish the permission transaction before the first read from the upload.
    staff.run(Require::OWNER, (), |_, ()| Ok(())).await?;
    let (bytes, dry_run, scope) = read_upload(&request, payload).await?;

    // Check the current session and permission again after the network wait.
    // The use case still checks the current owner before decoding and under the apply lock.
    let staff = Staff::extract(&request).await?;
    ok(staff
        .run(Require::OWNER, (), move |tx, ()| {
            curated_catalogue::import_archive(tx, &bytes, dry_run, scope, parse_manifest)
        })
        .await?)
}

async fn read_upload(
    request: &HttpRequest,
    payload: web::Payload,
) -> Result<(Vec<u8>, bool, Scope)> {
    use actix_web::{error::PayloadError, http::header::CONTENT_TYPE};

    let content_type = request
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    if content_type.split(';').next().map(str::trim) != Some("multipart/form-data") {
        return Err(Error::validation("A catalogue ZIP upload is required"));
    }
    let missing = || Error::validation("Provide an archive file and a true or false dry_run value");
    let broken = || Error::validation("There was an error parsing the body");
    let mime = content_type.parse::<mime::Mime>().map_err(|_| broken())?;
    let boundary = mime
        .get_param(mime::BOUNDARY)
        .filter(|value| !value.as_str().is_empty())
        .ok_or_else(|| Error::validation("Missing boundary in multipart."))?;

    // Keep the remaining stream accessible after Actix reaches the closing delimiter.
    // The wire budget includes consumed buffering, part headers and the epilogue.
    let raw = Rc::new(RefCell::new(payload));
    let bytes_seen = Rc::new(Cell::new(0usize));
    let stream = || {
        let raw = Rc::clone(&raw);
        let bytes_seen = Rc::clone(&bytes_seen);
        stream::poll_fn(move |cx| Pin::new(&mut *raw.borrow_mut()).poll_next(cx)).map(
            move |chunk| {
                let chunk = chunk?;
                let size = bytes_seen.get().saturating_add(chunk.len());
                bytes_seen.set(size);
                if size > MAX_ARCHIVE_BYTES + 1024 * 1024 {
                    return Err(PayloadError::Overflow);
                }
                Ok(chunk)
            },
        )
    };
    let stream_error = |error| match error {
        PayloadError::Overflow => Error::validation("The catalogue upload exceeds 41 MiB"),
        _ => broken(),
    };
    let multipart_error = |error| match error {
        actix_multipart::MultipartError::Payload(cause) => stream_error(cause),
        _ => broken(),
    };

    let mut body = stream();
    // Actix's multipart parser expects an opening boundary. Starlette also accepts
    // an empty form whose first boundary is the closing delimiter.
    let closing = format!("--{}--", boundary.as_str());
    let mut prefix = Vec::new();
    let mut buffered = Vec::new();
    while prefix.len() < closing.len() && closing.as_bytes().starts_with(&prefix) {
        let Some(chunk) = body.next().await else {
            if prefix.is_empty() {
                return Err(missing());
            }
            break;
        };
        let chunk = chunk.map_err(stream_error)?;
        let take = (closing.len() - prefix.len()).min(chunk.len());
        prefix.extend_from_slice(&chunk[..take]);
        buffered.push(chunk);
    }
    if prefix == closing.as_bytes() {
        while let Some(chunk) = body.next().await {
            chunk.map_err(stream_error)?;
        }
        return Err(missing());
    }

    let mut upload = actix_multipart::Multipart::new(
        request.headers(),
        stream::iter(buffered.into_iter().map(Ok)).chain(body),
    );
    let mut fields = Map::new();
    let mut archive = None;
    let (mut file_count, mut field_count) = (0, 0);
    while let Some(field) = upload.next().await {
        let mut field = field.map_err(multipart_error)?;
        let name = field.name().unwrap_or_default().to_owned();
        let is_file = field
            .content_disposition()
            .is_some_and(|field| field.get_filename().is_some());
        if is_file {
            file_count += 1;
            if file_count > 1 {
                return Err(Error::validation(
                    "Too many files. Maximum number of files is 1.",
                ));
            }
        } else {
            field_count += 1;
            if field_count > 2 {
                return Err(Error::validation(
                    "Too many fields. Maximum number of fields is 2.",
                ));
            }
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = field.next().await {
            let chunk = chunk.map_err(multipart_error)?;
            if !is_file && bytes.len() + chunk.len() > 1024 {
                return Err(Error::validation("Part exceeded maximum size of 1KB."));
            }
            bytes.extend_from_slice(&chunk);
        }
        if name == "archive" {
            archive = is_file.then_some(bytes);
        } else {
            let value = if is_file {
                Value::Null
            } else {
                String::from_utf8_lossy(&bytes).into_owned().into()
            };
            fields.insert(name, value);
        }
    }
    drop(upload);
    let mut remainder = stream();
    while let Some(chunk) = remainder.next().await {
        chunk.map_err(stream_error)?;
    }
    let dry_run = match fields.get("dry_run").map(Value::as_str) {
        None | Some(Some("true")) => Some(true),
        Some(Some("false")) => Some(false),
        _ => None,
    };
    let (Some(archive), Some(dry_run)) = (archive, dry_run) else {
        return Err(missing());
    };
    let scope = match fields.get("scope").map(Value::as_str) {
        None | Some(Some("catalogue")) => Scope::Catalogue,
        Some(Some("sku")) => Scope::Sku,
        Some(Some("photos")) => Scope::Photos,
        _ => {
            return Err(Error::validation(
                "Specify catalogue, sku, or photos as the import scope",
            ));
        }
    };
    Ok((archive, dry_run, scope))
}

fn filename(name: String) -> std::result::Result<String, Fault> {
    let valid = name.strip_suffix(".jpg").is_some_and(|stem| {
        (1..=101).contains(&stem.len())
            && stem.as_bytes()[0].is_ascii_alphanumeric()
            && stem
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
    });
    if valid {
        Ok(name)
    } else {
        Err(Fault::new(
            "string_pattern_mismatch",
            "String should match pattern '^[A-Za-z0-9][A-Za-z0-9_.-]{0,100}\\.jpg$'",
        ))
    }
}

fn sha256(text: String) -> std::result::Result<String, Fault> {
    if text.len() == 64
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        Ok(text)
    } else {
        Err(Fault::new(
            "string_pattern_mismatch",
            "String should match pattern '^[a-f0-9]{64}$'",
        ))
    }
}

fn literal_version(value: Value) -> std::result::Result<Value, Fault> {
    if value.as_f64() == Some(1.0) || value == Value::Bool(true) {
        Ok(value)
    } else {
        Err(Fault::new("literal_error", "Input should be 1"))
    }
}

#[derive(Debug, Default)]
enum RetainSetting {
    #[default]
    Absent,
    Sent(bool),
}

impl FromInput for RetainSetting {
    type Inner = Self;

    fn absent() -> Option<Self> {
        Some(Self::Absent)
    }

    fn schema_ref() -> super::input::SchemaRef {
        bool::schema_ref()
    }

    fn read(
        value: &Value,
        reader: &mut Reader,
        rule: &dyn Fn(Self) -> std::result::Result<Self, Fault>,
    ) -> Option<Self> {
        let parsed = value
            .as_bool()
            .map(Self::Sent)
            .ok_or_else(|| Fault::new("bool_type", "Input should be a valid boolean"))
            .and_then(rule);
        manifest_field(reader, value, parsed)
    }
}

fn manifest_field<T>(
    reader: &mut Reader,
    value: &Value,
    result: std::result::Result<T, Fault>,
) -> Option<T> {
    match result {
        Ok(value) => Some(value),
        Err(fault) => {
            reader.refuse(value, fault);
            None
        }
    }
}

#[derive(Debug)]
struct ManifestDecimal(Decimal);

impl FromInput for ManifestDecimal {
    type Inner = Decimal;

    fn schema_ref() -> super::input::SchemaRef {
        Decimal::schema_ref()
    }

    fn read(
        value: &Value,
        reader: &mut Reader,
        rule: &dyn Fn(Decimal) -> std::result::Result<Decimal, Fault>,
    ) -> Option<Self> {
        if let Some(text) = value.as_str() {
            let Some(cleaned) = decimal_input(text) else {
                reader.refuse(
                    value,
                    Fault::new("decimal_parsing", "Input should be a valid decimal"),
                );
                return None;
            };
            Decimal::read(&Value::String(cleaned), reader, rule).map(Self)
        } else {
            Decimal::read(value, reader, rule).map(Self)
        }
    }
}

input! {
    #[derive(Debug)]
    struct ReviewedPhoto {
        pub filename: String, [filename];
        pub sha256: String, [sha256];
    }
    strict
}

impl From<ReviewedPhoto> for reviewed::ReviewedPhoto {
    fn from(photo: ReviewedPhoto) -> Self {
        Self {
            filename: photo.filename,
            sha256: photo.sha256,
        }
    }
}

#[derive(Debug)]
struct StudioGallery([ReviewedPhoto; 3]);

impl FromInput for StudioGallery {
    type Inner = Self;

    fn schema_ref() -> super::input::SchemaRef {
        Vec::<ReviewedPhoto>::schema_ref()
    }

    fn read(
        value: &Value,
        reader: &mut Reader,
        rule: &dyn Fn(Self) -> std::result::Result<Self, Fault>,
    ) -> Option<Self> {
        let photos = manifest_field(
            reader,
            value,
            value
                .as_array()
                .ok_or_else(|| Fault::new("tuple_type", "Input should be a valid array")),
        )?;
        if photos.len() > 3 {
            return manifest_field(
                reader,
                value,
                Err(Fault::new(
                    "too_long",
                    format!(
                        "Tuple should have at most 3 items after validation, not {}",
                        photos.len()
                    ),
                )),
            );
        }
        let mut items = Vec::new();
        for index in 0..3 {
            let item = reader.within(index, |reader| match photos.get(index) {
                Some(photo) => ReviewedPhoto::read(photo, reader, &Ok),
                None => manifest_field(reader, value, Err(Fault::new("missing", "Field required"))),
            });
            if let Some(item) = item {
                items.push(item);
            }
        }
        let items: [ReviewedPhoto; 3] = items.try_into().ok()?;
        manifest_field(reader, value, rule(Self(items)))
    }
}

input! {
    #[derive(Debug)]
    struct ReviewedSku {
        pub width_cm: Patch<ManifestDecimal>, [digits(8, 2), gt(0)];
        pub depth_cm: Patch<ManifestDecimal>, [digits(8, 2), gt(0)];
        pub height_cm: Patch<ManifestDecimal>, [digits(8, 2), gt(0)];
        pub diameter_cm: Patch<ManifestDecimal>, [digits(8, 2), gt(0)];
        pub notes: Patch<String>, [max_length(4000)];
        pub piece_count: Patch<StrictInt>, [ge(1), le(2_147_483_647)];
        pub sku_id: Uuid;
        pub our_ref: String, [strip(), min_length(1), max_length(64)];
        pub name: Patch<String>, [strip(), min_length(1), max_length(255)];
        pub fabric: Patch<String>, [strip(), min_length(1), max_length(255)];
        pub gallery: Patch<StudioGallery>;
        pub retain_current_photo_as_setting: RetainSetting;
        pub setting_photo: Patch<ReviewedPhoto>;
        pub detail_photo: Patch<ReviewedPhoto>;
        pub second_detail_photo: Patch<ReviewedPhoto>;
    }
    strict
    check preserve_or_replace_gallery
}

fn preserve_or_replace_gallery(row: &ReviewedSku) -> std::result::Result<(), Fault> {
    let supplemental = [
        matches!(row.setting_photo, Patch::Set(_)),
        matches!(row.detail_photo, Patch::Set(_)),
        matches!(row.second_detail_photo, Patch::Set(_)),
    ]
    .into_iter()
    .any(|sent| sent);
    let has_edits = !matches!(row.width_cm, Patch::Unset)
        || !matches!(row.depth_cm, Patch::Unset)
        || !matches!(row.height_cm, Patch::Unset)
        || !matches!(row.diameter_cm, Patch::Unset)
        || !matches!(row.notes, Patch::Unset)
        || !matches!(row.piece_count, Patch::Unset)
        || !matches!(row.name, Patch::Unset)
        || !matches!(row.fabric, Patch::Unset)
        || !matches!(row.gallery, Patch::Unset)
        || !matches!(row.retain_current_photo_as_setting, RetainSetting::Absent);
    if supplemental {
        if has_edits
            || matches!(row.setting_photo, Patch::Set(None))
            || matches!(row.detail_photo, Patch::Set(None))
            || matches!(row.second_detail_photo, Patch::Set(None))
        {
            return Err(Fault::value_error(
                "Supplemental photo rows allow only SKU identifiers and new photos",
            ));
        }
    } else if let Patch::Set(Some(gallery)) = &row.gallery {
        if !matches!(row.name, Patch::Set(Some(_))) {
            return Err(Fault::value_error(
                "Reviewed gallery rows require a SKU name",
            ));
        }
        if gallery
            .0
            .iter()
            .map(|photo| &photo.sha256)
            .collect::<HashSet<_>>()
            .len()
            != 3
        {
            return Err(Fault::value_error(
                "Gallery slots must contain three distinct photos",
            ));
        }
    } else if has_edits {
        return Err(Fault::value_error(
            "SKU edits require a reviewed three-photo gallery",
        ));
    }
    Ok(())
}

impl From<ReviewedSku> for reviewed::ReviewedSku {
    fn from(row: ReviewedSku) -> Self {
        Self {
            sku_id: row.sku_id,
            our_ref: row.our_ref,
            name: row.name.into_option().flatten(),
            fabric: row.fabric.into_option().flatten(),
            details: ReviewedDetails {
                width_cm: row
                    .width_cm
                    .into_option()
                    .map(|value| value.map(|amount| amount.0)),
                depth_cm: row
                    .depth_cm
                    .into_option()
                    .map(|value| value.map(|amount| amount.0)),
                height_cm: row
                    .height_cm
                    .into_option()
                    .map(|value| value.map(|amount| amount.0)),
                diameter_cm: row
                    .diameter_cm
                    .into_option()
                    .map(|value| value.map(|amount| amount.0)),
                notes: row.notes.into_option(),
                piece_count: row
                    .piece_count
                    .into_option()
                    .map(|value| value.map(|count| count.0 as i32)),
            },
            gallery: row
                .gallery
                .into_option()
                .flatten()
                .map(|gallery| gallery.0.into_iter().map(Into::into).collect()),
            retain_current_photo_as_setting: matches!(
                row.retain_current_photo_as_setting,
                RetainSetting::Sent(true)
            ),
            setting_photo: row.setting_photo.into_option().flatten().map(Into::into),
            detail_photo: row.detail_photo.into_option().flatten().map(Into::into),
            second_detail_photo: row
                .second_detail_photo
                .into_option()
                .flatten()
                .map(Into::into),
        }
    }
}

input! {
    #[derive(Debug)]
    struct ReviewedVariant {
        pub sku_id: Uuid;
        pub options: VariantOptions;
    }
    strict
}

#[derive(Debug)]
struct VariantOptions(BTreeMap<String, String>);

impl FromInput for VariantOptions {
    type Inner = Self;

    fn schema_ref() -> super::input::SchemaRef {
        Map::<String, Value>::schema_ref()
    }

    fn read(
        value: &Value,
        reader: &mut Reader,
        rule: &dyn Fn(Self) -> std::result::Result<Self, Fault>,
    ) -> Option<Self> {
        let map = manifest_field(
            reader,
            value,
            value
                .as_object()
                .ok_or_else(|| Fault::new("dict_type", "Input should be an object")),
        )?;
        let approved = |text| max_length(255)(min_length(1)(strip()(text)?)?);
        let mut options = BTreeMap::new();
        for (key, value) in map {
            let pair = reader.within(key.as_str(), |reader| {
                let key = reader.within("[key]", |reader| {
                    String::read(&Value::String(key.clone()), reader, &approved)
                });
                let value = String::read(value, reader, &approved);
                Some((key?, value?))
            });
            if let Some((key, value)) = pair {
                options.insert(key, value);
            }
        }
        if !reader.is_clean() {
            return None;
        }
        let count = options.len();
        if !(1..=4).contains(&count) {
            let message = if count == 0 {
                "Dictionary should have at least 1 item after validation, not 0".into()
            } else {
                format!("Dictionary should have at most 4 items after validation, not {count}")
            };
            return manifest_field(reader, value, Err(Fault::new("dict_length", message)));
        }
        manifest_field(reader, value, rule(Self(options)))
    }
}

input! {
    #[derive(Debug)]
    struct ReviewedGroup {
        pub title: String, [strip(), min_length(1), max_length(255)];
        pub variants: Vec<ReviewedVariant>, [min_length(2), max_length(MAX_CATALOGUE_SKUS)];
    }
    strict
    check same_axes
}

fn same_axes(group: &ReviewedGroup) -> std::result::Result<(), Fault> {
    let variants: Vec<_> = group
        .variants
        .iter()
        .map(|variant| &variant.options.0)
        .collect();
    let Some(first) = variants.first() else {
        return Ok(());
    };
    if variants
        .iter()
        .any(|variant| variant.keys().ne(first.keys()))
    {
        return Err(Fault::value_error(
            "All variants in a group require the same option axes",
        ));
    }
    if variants.iter().collect::<HashSet<_>>().len() != variants.len() {
        return Err(Fault::value_error(
            "Each variant must have a distinct combination of options",
        ));
    }
    Ok(())
}

input! {
    #[derive(Debug)]
    struct CuratedCatalogueManifest {
        pub schema_version: Value, [literal_version];
        pub skus: Vec<ReviewedSku>, [min_length(1), max_length(MAX_CATALOGUE_SKUS)];
        pub groups: Vec<ReviewedGroup>, [max_length(MAX_CATALOGUE_SKUS / 2)];
    }
    strict
}

fn parse_manifest(bytes: &[u8]) -> Result<reviewed::CuratedCatalogueManifest> {
    let invalid = |field, message| {
        Error::validation(format!("Invalid catalogue manifest ({field}): {message}"))
    };
    let value = serde_json::from_slice(bytes)
        .map_err(|error| invalid(String::new(), format!("Invalid JSON: {error}")))?;
    let mut reader = Reader::default();
    let manifest = CuratedCatalogueManifest::read(&value, &mut reader, &Ok);
    let manifest = reader.finish(manifest).map_err(|error| {
        if let Error::Invalid(issues) = &error
            && let Some(issue) = issues.first()
        {
            let path: Vec<_> = issue
                .loc
                .iter()
                .map(|value| {
                    value
                        .as_str()
                        .map_or_else(|| value.to_string(), str::to_owned)
                })
                .collect();
            let message = match issue.kind.as_str() {
                "model_attributes_type" => "Input should be an object".into(),
                "list_type" => "Input should be a valid array".into(),
                _ => issue.msg.clone(),
            };
            return invalid(path.join("."), message);
        }
        error
    })?;
    let _ = manifest.schema_version;
    let skus: Vec<reviewed::ReviewedSku> = manifest.skus.into_iter().map(Into::into).collect();
    let groups: Vec<_> = manifest
        .groups
        .into_iter()
        .map(|group| reviewed::ReviewedGroup {
            title: group.title,
            variants: group
                .variants
                .into_iter()
                .map(|variant| reviewed::ReviewedVariant {
                    sku_id: variant.sku_id,
                    options: variant.options.0,
                })
                .collect(),
        })
        .collect();
    let bad = |message| invalid(String::new(), format!("Value error, {message}"));
    if skus
        .iter()
        .map(|row| row.sku_id)
        .collect::<HashSet<_>>()
        .len()
        != skus.len()
        || skus
            .iter()
            .map(|row| &row.our_ref)
            .collect::<HashSet<_>>()
            .len()
            != skus.len()
    {
        return Err(bad("The catalogue contains duplicate SKUs"));
    }
    if groups
        .iter()
        .map(reviewed::ReviewedGroup::folded_title)
        .collect::<HashSet<_>>()
        .len()
        != groups.len()
    {
        return Err(bad("The catalogue contains duplicate group titles"));
    }
    let edited: HashSet<_> = skus
        .iter()
        .filter(|row| row.gallery.is_some())
        .map(|row| row.sku_id)
        .collect();
    let mut grouped = HashSet::new();
    if groups
        .iter()
        .flat_map(|group| &group.variants)
        .any(|variant| !edited.contains(&variant.sku_id) || !grouped.insert(variant.sku_id))
    {
        return Err(bad(
            "Every group member must be one reviewed SKU in exactly one group",
        ));
    }
    Ok(reviewed::CuratedCatalogueManifest { skus, groups })
}

#[cfg(test)]
#[path = "../../tests/fixtures/curated_zip.rs"]
mod zip_fixture;

#[cfg(test)]
mod tests {
    use image::{ExtendedColorType, codecs::jpeg::JpegEncoder};
    use serde_json::json;

    use super::{
        parse_manifest,
        zip_fixture::{zip, zip_with_method},
    };
    use crate::infrastructure::curated_catalogue::{digest, read_catalogue_archive};

    fn jpeg(shade: u8) -> Vec<u8> {
        let mut bytes = Vec::new();
        JpegEncoder::new(&mut bytes)
            .encode(&[shade; 16 * 16], 16, 16, ExtendedColorType::L8)
            .unwrap();
        bytes
    }

    #[test]
    fn test_archive_checks_bytes_and_rejects_paths() {
        let photos = [37, 54, 71].map(jpeg);
        let bundle = |wrong_checksum, extra_path, compressed| {
            let names = ["first-1.jpg", "first-2.jpg", "first-3.jpg"];
            let mut manifest = json!({
                "schema_version": 1,
                "skus": [
                    {"sku_id": "00000000-0000-4000-8000-000000000001", "our_ref": "FIRST", "name": "First", "piece_count": 2,
                     "gallery": names.iter().zip(&photos).map(|(name, bytes)| json!({"filename": name, "sha256": digest(bytes)})).collect::<Vec<_>>()},
                    {"sku_id": "00000000-0000-4000-8000-000000000002", "our_ref": "RETAINED"}
                ],
                "groups": []
            });
            if wrong_checksum {
                manifest["skus"][0]["gallery"][0]["sha256"] = json!("0".repeat(64));
            }
            // ZIP order deliberately differs from manifest order.
            let mut entries: Vec<_> = names
                .into_iter()
                .zip(&photos)
                .rev()
                .map(|(name, bytes)| (name.into(), bytes.clone()))
                .collect();
            entries.push((
                "manifest.json".into(),
                serde_json::to_vec(&manifest).unwrap(),
            ));
            if extra_path {
                entries.push(("../unsafe.jpg".into(), photos[0].clone()));
            }
            if compressed {
                zip_with_method(&entries, true)
            } else {
                zip(&entries)
            }
        };

        for compressed in [false, true] {
            let archive =
                read_catalogue_archive(&bundle(false, false, compressed), parse_manifest).unwrap();
            let actual: Vec<_> = archive.images.iter().map(|(_, bytes)| bytes).collect();
            assert_eq!(actual, photos.iter().collect::<Vec<_>>());
            assert_eq!(archive.manifest.skus[0].details.piece_count, Some(Some(2)));
        }
        for (invalid, detail) in [
            (bundle(true, false, false), "checksum"),
            (bundle(false, true, false), "unsupported"),
        ] {
            let error = read_catalogue_archive(&invalid, parse_manifest).unwrap_err();
            assert!(error.is(crate::domain::error::Kind::Validation));
            assert!(error.to_string().contains(detail), "{error}");
        }
    }
}
