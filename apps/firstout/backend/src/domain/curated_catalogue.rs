//! Reviewed catalogue data and the rules shared by preview and apply.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
};

use rust_decimal::Decimal;
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    error::{Error, Result},
    skus::Sku,
};

pub const MAX_CATALOGUE_SKUS: usize = 100;
pub const MAX_ARCHIVE_BYTES: usize = 40 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Catalogue,
    Sku,
    Photos,
}

#[derive(Debug)]
pub struct ReviewedPhoto {
    pub filename: String,
    pub sha256: String,
}

#[derive(Debug, Default)]
pub struct ReviewedDetails {
    pub width_cm: Option<Option<Decimal>>,
    pub depth_cm: Option<Option<Decimal>>,
    pub height_cm: Option<Option<Decimal>>,
    pub diameter_cm: Option<Option<Decimal>>,
    pub notes: Option<Option<String>>,
    pub piece_count: Option<Option<i32>>,
}

#[derive(Debug)]
pub struct ReviewedSku {
    pub sku_id: Uuid,
    pub our_ref: String,
    pub name: Option<String>,
    pub fabric: Option<String>,
    pub details: ReviewedDetails,
    pub gallery: Option<Vec<ReviewedPhoto>>,
    pub retain_current_photo_as_setting: bool,
    pub setting_photo: Option<ReviewedPhoto>,
    pub detail_photo: Option<ReviewedPhoto>,
    pub second_detail_photo: Option<ReviewedPhoto>,
}

impl ReviewedSku {
    pub fn supplemental_photos(&self) -> impl Iterator<Item = (&'static str, &ReviewedPhoto)> {
        [
            ("setting", &self.setting_photo),
            ("detail", &self.detail_photo),
            ("second_detail", &self.second_detail_photo),
        ]
        .into_iter()
        .filter_map(|(role, photo)| photo.as_ref().map(|photo| (role, photo)))
    }

    pub fn photos(&self) -> impl Iterator<Item = &ReviewedPhoto> {
        self.gallery
            .iter()
            .flatten()
            .chain(self.supplemental_photos().map(|(_, photo)| photo))
    }

    pub fn require_distinct_setting(&self, digest: &str) -> Result<()> {
        if self
            .gallery
            .iter()
            .flatten()
            .any(|photo| photo.sha256 == digest)
        {
            return Err(Error::validation(
                "The retained setting photo must be distinct from the studio photos",
            ));
        }
        Ok(())
    }

    pub fn setting_source<'a>(&self, sku: &'a Sku) -> Result<Option<&'a str>> {
        if !self.retain_current_photo_as_setting {
            return Ok(None);
        }
        present(&sku.setting_photo_storage_key)
            .or_else(|| present(&sku.photo_storage_key))
            .map(Some)
            .ok_or_else(|| Error::validation("The SKU has no current photo to retain as a setting"))
    }

    pub fn write_details(&self, sku: &mut Sku, gallery: Vec<String>) -> Result<()> {
        let name = self
            .name
            .as_ref()
            .ok_or_else(|| Error::internal("Reviewed gallery has no name"))?;
        sku.name.clone_from(name);
        if sku.colour_name.is_none()
            && sku.main_material_id.is_none()
            && let Some(fabric) = &self.fabric
        {
            sku.fabric.clone_from(fabric);
        }
        let details = &self.details;
        if let Some(value) = details.width_cm {
            sku.width_cm = value;
        }
        if let Some(value) = details.depth_cm {
            sku.depth_cm = value;
        }
        if let Some(value) = details.height_cm {
            sku.height_cm = value;
        }
        if let Some(value) = details.diameter_cm {
            sku.diameter_cm = value;
        }
        if let Some(value) = &details.notes {
            sku.notes.clone_from(value);
        }
        if let Some(value) = details.piece_count {
            sku.piece_count = value;
        }
        sku.gallery_photo_keys = Some(gallery);
        Ok(())
    }
}

#[derive(Debug)]
pub struct ReviewedVariant {
    pub sku_id: Uuid,
    pub options: BTreeMap<String, String>,
}

#[derive(Debug)]
pub struct ReviewedGroup {
    pub title: String,
    pub variants: Vec<ReviewedVariant>,
}

impl ReviewedGroup {
    pub fn folded_title(&self) -> String {
        super::python_text::casefold(&self.title)
    }

    pub fn options(&self) -> BTreeMap<&str, Vec<&str>> {
        let mut options = BTreeMap::<_, Vec<_>>::new();
        for variant in &self.variants {
            for (axis, value) in &variant.options {
                let values = options.entry(axis.as_str()).or_default();
                if !values.contains(&value.as_str()) {
                    values.push(value);
                }
            }
        }
        options
    }
}

#[derive(Debug)]
pub struct CuratedCatalogueManifest {
    pub skus: Vec<ReviewedSku>,
    pub groups: Vec<ReviewedGroup>,
}

#[derive(Debug)]
pub struct ReviewedCatalogue {
    pub manifest: CuratedCatalogueManifest,
    pub images: Vec<(String, Vec<u8>)>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CuratedCatalogueResult {
    pub applied: bool,
    #[schema(value_type = i64)]
    pub selected_skus: usize,
    #[schema(value_type = i64)]
    pub gallery_images: usize,
    #[schema(value_type = i64)]
    pub groups: usize,
    pub held_without_price: Vec<String>,
}

impl ReviewedCatalogue {
    pub fn image(&self, name: &str) -> Option<&[u8]> {
        self.images
            .iter()
            .find(|(filename, _)| filename == name)
            .map(|(_, bytes)| bytes.as_slice())
    }

    pub fn receipt(
        &self,
        skus: &HashMap<Uuid, Sku>,
        applied: bool,
        retained: usize,
    ) -> CuratedCatalogueResult {
        let mut held_without_price: Vec<_> = self
            .manifest
            .skus
            .iter()
            .filter(|row| {
                skus.get(&row.sku_id)
                    .and_then(|sku| sku.retail_ex_vat)
                    .unwrap_or_default()
                    <= Decimal::ZERO
            })
            .map(|row| row.our_ref.clone())
            .collect();
        held_without_price.sort();
        CuratedCatalogueResult {
            applied,
            selected_skus: self.manifest.skus.len(),
            gallery_images: self.images.len() + retained,
            groups: self.manifest.groups.len(),
            held_without_price,
        }
    }
}

pub fn present(key: &Option<String>) -> Option<&str> {
    key.as_deref().filter(|key| !key.is_empty())
}

pub fn digest_from_key(key: &str) -> &str {
    Path::new(key)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default()
}

pub fn has_gallery(sku: &Sku) -> bool {
    sku.gallery_photo_keys
        .as_ref()
        .is_some_and(|keys| !keys.is_empty())
}

pub fn legacy_primary(sku: &Sku) -> Option<&str> {
    (!has_gallery(sku))
        .then(|| present(&sku.photo_storage_key))
        .flatten()
}

pub fn validate_supplemental(
    row: &ReviewedSku,
    sku: &Sku,
    captured: Option<&(String, String)>,
) -> Result<()> {
    let code = &row.our_ref;
    if row.second_detail_photo.is_some() {
        if !sku.storefront_catalogue_selected || sku.storefront_hidden || !has_gallery(sku) {
            return Err(Error::validation(format!(
                "Second detail photos require a curated storefront gallery: {code}"
            )));
        }
        if row.detail_photo.is_none() && present(&sku.detail_photo_storage_key).is_none() {
            return Err(Error::validation(format!(
                "Second detail photos require a first detail photo: {code}"
            )));
        }
    }
    if legacy_primary(sku) != captured.map(|(key, _)| key.as_str()) {
        return Err(Error::conflict(format!(
            "SKU primary photo changed during import: {code}"
        )));
    }
    let mut retained: HashSet<_> = sku
        .gallery_photo_keys
        .iter()
        .flatten()
        .map(|key| digest_from_key(key))
        .collect();
    if let Some((_, digest)) = captured {
        retained.insert(digest);
    }
    for (incoming, existing) in [
        (&row.setting_photo, &sku.setting_photo_storage_key),
        (&row.detail_photo, &sku.detail_photo_storage_key),
        (
            &row.second_detail_photo,
            &sku.second_detail_photo_storage_key,
        ),
    ] {
        if incoming.is_none()
            && let Some(key) = present(existing)
        {
            retained.insert(digest_from_key(key));
        }
    }
    if row
        .supplemental_photos()
        .any(|(_, photo)| !retained.insert(&photo.sha256))
    {
        return Err(Error::validation(format!(
            "Gallery photos must be distinct: {code}"
        )));
    }
    Ok(())
}
