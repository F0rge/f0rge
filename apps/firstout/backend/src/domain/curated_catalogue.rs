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
        case_fold(&self.title)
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
    pub selected_skus: usize,
    pub gallery_images: usize,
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

/// Python's Unicode case-fold differs from lowercase for these characters.
/// Generate the differences with `chr(i).casefold() != chr(i).lower()`.
fn case_fold(text: &str) -> String {
    let mut folded = String::new();
    for ch in text.chars() {
        match ch {
            '\u{b5}' => folded.push('\u{3bc}'),
            '\u{df}' | '\u{1e9e}' => folded.push_str("\u{73}\u{73}"),
            '\u{149}' => folded.push_str("\u{2bc}\u{6e}"),
            '\u{17f}' => folded.push('\u{73}'),
            '\u{1f0}' => folded.push_str("\u{6a}\u{30c}"),
            '\u{345}' | '\u{1fbe}' => folded.push('\u{3b9}'),
            '\u{390}' | '\u{1fd3}' => folded.push_str("\u{3b9}\u{308}\u{301}"),
            '\u{3b0}' | '\u{1fe3}' => folded.push_str("\u{3c5}\u{308}\u{301}"),
            '\u{3c2}' => folded.push('\u{3c3}'),
            '\u{3d0}' => folded.push('\u{3b2}'),
            '\u{3d1}' => folded.push('\u{3b8}'),
            '\u{3d5}' => folded.push('\u{3c6}'),
            '\u{3d6}' => folded.push('\u{3c0}'),
            '\u{3f0}' => folded.push('\u{3ba}'),
            '\u{3f1}' => folded.push('\u{3c1}'),
            '\u{3f5}' => folded.push('\u{3b5}'),
            '\u{587}' => folded.push_str("\u{565}\u{582}"),
            '\u{13a0}'..='\u{13f5}' => folded.push(ch),
            '\u{ab70}'..='\u{abbf}' => {
                folded.push(char::from_u32(u32::from(ch) - 0x97d0).unwrap_or(ch))
            }
            '\u{13f8}'..='\u{13fd}' => folded.push(char::from_u32(u32::from(ch) - 8).unwrap_or(ch)),
            '\u{1c80}' => folded.push('\u{432}'),
            '\u{1c81}' => folded.push('\u{434}'),
            '\u{1c82}' => folded.push('\u{43e}'),
            '\u{1c83}' => folded.push('\u{441}'),
            '\u{1c84}' | '\u{1c85}' => folded.push('\u{442}'),
            '\u{1c86}' => folded.push('\u{44a}'),
            '\u{1c87}' => folded.push('\u{463}'),
            '\u{1c88}' => folded.push('\u{a64b}'),
            '\u{1e96}' => folded.push_str("\u{68}\u{331}"),
            '\u{1e97}' => folded.push_str("\u{74}\u{308}"),
            '\u{1e98}' => folded.push_str("\u{77}\u{30a}"),
            '\u{1e99}' => folded.push_str("\u{79}\u{30a}"),
            '\u{1e9a}' => folded.push_str("\u{61}\u{2be}"),
            '\u{1e9b}' => folded.push('\u{1e61}'),
            '\u{1f50}' => folded.push_str("\u{3c5}\u{313}"),
            '\u{1f52}' => folded.push_str("\u{3c5}\u{313}\u{300}"),
            '\u{1f54}' => folded.push_str("\u{3c5}\u{313}\u{301}"),
            '\u{1f56}' => folded.push_str("\u{3c5}\u{313}\u{342}"),
            '\u{1f80}' | '\u{1f88}' => folded.push_str("\u{1f00}\u{3b9}"),
            '\u{1f81}' | '\u{1f89}' => folded.push_str("\u{1f01}\u{3b9}"),
            '\u{1f82}' | '\u{1f8a}' => folded.push_str("\u{1f02}\u{3b9}"),
            '\u{1f83}' | '\u{1f8b}' => folded.push_str("\u{1f03}\u{3b9}"),
            '\u{1f84}' | '\u{1f8c}' => folded.push_str("\u{1f04}\u{3b9}"),
            '\u{1f85}' | '\u{1f8d}' => folded.push_str("\u{1f05}\u{3b9}"),
            '\u{1f86}' | '\u{1f8e}' => folded.push_str("\u{1f06}\u{3b9}"),
            '\u{1f87}' | '\u{1f8f}' => folded.push_str("\u{1f07}\u{3b9}"),
            '\u{1f90}' | '\u{1f98}' => folded.push_str("\u{1f20}\u{3b9}"),
            '\u{1f91}' | '\u{1f99}' => folded.push_str("\u{1f21}\u{3b9}"),
            '\u{1f92}' | '\u{1f9a}' => folded.push_str("\u{1f22}\u{3b9}"),
            '\u{1f93}' | '\u{1f9b}' => folded.push_str("\u{1f23}\u{3b9}"),
            '\u{1f94}' | '\u{1f9c}' => folded.push_str("\u{1f24}\u{3b9}"),
            '\u{1f95}' | '\u{1f9d}' => folded.push_str("\u{1f25}\u{3b9}"),
            '\u{1f96}' | '\u{1f9e}' => folded.push_str("\u{1f26}\u{3b9}"),
            '\u{1f97}' | '\u{1f9f}' => folded.push_str("\u{1f27}\u{3b9}"),
            '\u{1fa0}' | '\u{1fa8}' => folded.push_str("\u{1f60}\u{3b9}"),
            '\u{1fa1}' | '\u{1fa9}' => folded.push_str("\u{1f61}\u{3b9}"),
            '\u{1fa2}' | '\u{1faa}' => folded.push_str("\u{1f62}\u{3b9}"),
            '\u{1fa3}' | '\u{1fab}' => folded.push_str("\u{1f63}\u{3b9}"),
            '\u{1fa4}' | '\u{1fac}' => folded.push_str("\u{1f64}\u{3b9}"),
            '\u{1fa5}' | '\u{1fad}' => folded.push_str("\u{1f65}\u{3b9}"),
            '\u{1fa6}' | '\u{1fae}' => folded.push_str("\u{1f66}\u{3b9}"),
            '\u{1fa7}' | '\u{1faf}' => folded.push_str("\u{1f67}\u{3b9}"),
            '\u{1fb2}' => folded.push_str("\u{1f70}\u{3b9}"),
            '\u{1fb3}' | '\u{1fbc}' => folded.push_str("\u{3b1}\u{3b9}"),
            '\u{1fb4}' => folded.push_str("\u{3ac}\u{3b9}"),
            '\u{1fb6}' => folded.push_str("\u{3b1}\u{342}"),
            '\u{1fb7}' => folded.push_str("\u{3b1}\u{342}\u{3b9}"),
            '\u{1fc2}' => folded.push_str("\u{1f74}\u{3b9}"),
            '\u{1fc3}' | '\u{1fcc}' => folded.push_str("\u{3b7}\u{3b9}"),
            '\u{1fc4}' => folded.push_str("\u{3ae}\u{3b9}"),
            '\u{1fc6}' => folded.push_str("\u{3b7}\u{342}"),
            '\u{1fc7}' => folded.push_str("\u{3b7}\u{342}\u{3b9}"),
            '\u{1fd2}' => folded.push_str("\u{3b9}\u{308}\u{300}"),
            '\u{1fd6}' => folded.push_str("\u{3b9}\u{342}"),
            '\u{1fd7}' => folded.push_str("\u{3b9}\u{308}\u{342}"),
            '\u{1fe2}' => folded.push_str("\u{3c5}\u{308}\u{300}"),
            '\u{1fe4}' => folded.push_str("\u{3c1}\u{313}"),
            '\u{1fe6}' => folded.push_str("\u{3c5}\u{342}"),
            '\u{1fe7}' => folded.push_str("\u{3c5}\u{308}\u{342}"),
            '\u{1ff2}' => folded.push_str("\u{1f7c}\u{3b9}"),
            '\u{1ff3}' | '\u{1ffc}' => folded.push_str("\u{3c9}\u{3b9}"),
            '\u{1ff4}' => folded.push_str("\u{3ce}\u{3b9}"),
            '\u{1ff6}' => folded.push_str("\u{3c9}\u{342}"),
            '\u{1ff7}' => folded.push_str("\u{3c9}\u{342}\u{3b9}"),
            '\u{fb00}' => folded.push_str("\u{66}\u{66}"),
            '\u{fb01}' => folded.push_str("\u{66}\u{69}"),
            '\u{fb02}' => folded.push_str("\u{66}\u{6c}"),
            '\u{fb03}' => folded.push_str("\u{66}\u{66}\u{69}"),
            '\u{fb04}' => folded.push_str("\u{66}\u{66}\u{6c}"),
            '\u{fb05}' | '\u{fb06}' => folded.push_str("\u{73}\u{74}"),
            '\u{fb13}' => folded.push_str("\u{574}\u{576}"),
            '\u{fb14}' => folded.push_str("\u{574}\u{565}"),
            '\u{fb15}' => folded.push_str("\u{574}\u{56b}"),
            '\u{fb16}' => folded.push_str("\u{57e}\u{576}"),
            '\u{fb17}' => folded.push_str("\u{574}\u{56d}"),
            _ => folded.extend(ch.to_lowercase()),
        }
    }
    folded
}
