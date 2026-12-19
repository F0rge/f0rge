use std::collections::{HashMap, HashSet};

use uuid::Uuid;

use super::{Tx, permissions, sku_classification, skus};
use crate::{
    domain::{
        curated_catalogue::{
            CuratedCatalogueManifest, CuratedCatalogueResult, ReviewedCatalogue, ReviewedSku,
            Scope, digest_from_key, legacy_primary, present, validate_supplemental,
        },
        error::{Error, Found, Result},
        permissions::SLUG_OWNER,
        skus::Sku,
    },
    infrastructure::{
        curated_catalogue::{digest, read_catalogue_archive, validate_jpeg},
        db::{OnIntegrity, curated_catalogue as queries, skus as sku_rows},
        storage::already_exists,
    },
};

pub fn import_archive(
    tx: &mut Tx<'_>,
    bytes: &[u8],
    dry_run: bool,
    scope: Scope,
    parse_manifest: impl FnOnce(&[u8]) -> Result<CuratedCatalogueManifest>,
) -> Result<CuratedCatalogueResult> {
    require_owner(tx)?;
    let reviewed = read_catalogue_archive(bytes, parse_manifest)?;
    if scope == Scope::Photos {
        return update_supplemental(tx, &reviewed, dry_run);
    }
    if reviewed
        .manifest
        .skus
        .iter()
        .any(|row| row.supplemental_photos().next().is_some())
    {
        return Err(Error::validation(
            "Use the supplemental photos scope to upload these photos",
        ));
    }
    if scope == Scope::Sku {
        return update_selected_sku(tx, &reviewed, dry_run);
    }
    if reviewed
        .manifest
        .skus
        .iter()
        .any(|row| row.retain_current_photo_as_setting)
    {
        return Err(Error::validation(
            "Use the single SKU scope to retain the current setting photo",
        ));
    }
    update_catalogue(tx, &reviewed, dry_run)
}

fn require_owner(tx: &mut Tx<'_>) -> Result<()> {
    let user = tx.user_id()?;
    if permissions::require_staff_manager_role(tx, user)? != SLUG_OWNER {
        return Err(Error::forbidden(
            "Only an organisation owner can apply a curated catalogue",
        ));
    }
    Ok(())
}

fn catalogue_skus(
    tx: &mut Tx<'_>,
    manifest: &CuratedCatalogueManifest,
    scope: Scope,
) -> Result<HashMap<Uuid, Sku>> {
    let team = tx.team_id()?;
    let ids = selected_ids(manifest);
    let skus = queries::catalogue_skus(tx, team, &ids, scope == Scope::Catalogue)?;
    let categories =
        sku_classification::categories_by_id(tx, skus.values().map(|sku| sku.category_id))?;
    let section = |sku: &Sku| {
        sku.category_id
            .and_then(|id| categories.get(&id))
            .and_then(|category| category.shop_category.as_ref())
    };

    for row in &manifest.skus {
        let code = &row.our_ref;
        let sku = skus
            .get(&row.sku_id)
            .filter(|sku| sku.our_ref == *code)
            .ok_or_else(|| {
                Error::validation(format!("SKU identifier or code does not match: {code}"))
            })?;
        if sku.is_archived || !sku.is_sellable {
            return Err(Error::validation(format!(
                "SKU must be active and sellable: {code}"
            )));
        }
        if scope != Scope::Photos && section(sku).is_none() {
            return Err(Error::validation(format!(
                "SKU has no storefront category: {code}"
            )));
        }
        if let Some(key) = present(&sku.setting_photo_storage_key) {
            row.require_distinct_setting(digest_from_key(key))?;
        }
        let details = [
            &sku.detail_photo_storage_key,
            &sku.second_detail_photo_storage_key,
        ]
        .into_iter()
        .filter_map(present)
        .map(digest_from_key)
        .collect::<HashSet<_>>();
        if row
            .gallery
            .iter()
            .flatten()
            .any(|photo| details.contains(photo.sha256.as_str()))
        {
            return Err(Error::validation(
                "Detail and studio photos must be distinct",
            ));
        }
    }
    for group in &manifest.groups {
        let sections = group
            .variants
            .iter()
            .map(|variant| skus.get(&variant.sku_id).and_then(section))
            .collect::<HashSet<_>>();
        if sections.len() != 1 {
            return Err(Error::validation(
                "Variants in a product group must have the same shop category",
            ));
        }
    }
    Ok(skus)
}

fn selected_ids(manifest: &CuratedCatalogueManifest) -> Vec<Uuid> {
    manifest.skus.iter().map(|row| row.sku_id).collect()
}

fn gallery_keys(
    tx: &Tx<'_>,
    reviewed: &ReviewedCatalogue,
    row: &ReviewedSku,
) -> Result<Vec<String>> {
    row.gallery
        .iter()
        .flatten()
        .map(|photo| {
            let id = row.sku_id;
            let digest = &photo.sha256;
            let image = reviewed
                .image(&photo.filename)
                .ok_or_else(|| Error::internal("Reviewed photo is missing"))?;
            store_photo(
                tx,
                &format!("skus/{id}/curated/{digest}.jpg"),
                image,
                digest,
            )
        })
        .collect()
}

/// Staged photos are immutable. Failed or interrupted writes can be reused on retry.
fn store_photo(tx: &Tx<'_>, path: &str, data: &[u8], expected: &str) -> Result<String> {
    let team = tx.team_id()?;
    let storage = &tx.ports().storage;
    let key = match storage.save(team, path, data) {
        Ok(key) => key,
        Err(error) if already_exists(&error) => storage.reference(team, path)?,
        Err(error) => return Err(error),
    };
    let stored = storage
        .read(team, &key)?
        .ok_or_else(|| Error::internal("Staged gallery photo is unavailable"))?;
    if digest(&stored) != expected {
        return Err(Error::conflict(
            "Stored gallery image did not match the approved checksum",
        ));
    }
    Ok(key)
}

fn update_catalogue(
    tx: &mut Tx<'_>,
    reviewed: &ReviewedCatalogue,
    dry_run: bool,
) -> Result<CuratedCatalogueResult> {
    let manifest = &reviewed.manifest;
    let initial = catalogue_skus(tx, manifest, Scope::Catalogue)?;
    if dry_run {
        return Ok(reviewed.receipt(&initial, false, 0));
    }
    let galleries: HashMap<_, _> = manifest
        .skus
        .iter()
        .filter(|row| row.gallery.is_some())
        .map(|row| Ok((row.sku_id, gallery_keys(tx, reviewed, row)?)))
        .collect::<Result<_>>()?;

    tx.unit_of_work(|tx| {
        skus::lock(tx, &selected_ids(manifest))?;
        require_owner(tx)?;
        let current = catalogue_skus(tx, manifest, Scope::Catalogue)?;
        let team = tx.team_id()?;
        let now = tx.now();
        let selection: HashMap<_, _> = manifest.skus.iter().map(|row| (row.sku_id, row)).collect();
        for (id, before) in &current {
            let mut sku = before.clone();
            sku.storefront_catalogue_selected = selection.contains_key(id);
            if let Some(row) = selection.get(id) {
                sku.storefront_hidden = false;
                if let Some(gallery) = galleries.get(id) {
                    row.write_details(&mut sku, gallery.clone())?;
                }
            }
            if &sku != before {
                sku_rows::save(tx, before, &sku, now)?;
            }
        }
        reconcile_groups(tx, team, manifest)?;
        if !queries::mark_curated(tx, team, now)? {
            return Err(Error::not_found("Organisation not found"));
        }
        Ok(reviewed.receipt(&current, true, 0))
    })
    .on_integrity(|| {
        Error::conflict("The reviewed catalogue conflicts with existing SKU or variant data")
    })
}

fn update_supplemental(
    tx: &mut Tx<'_>,
    reviewed: &ReviewedCatalogue,
    dry_run: bool,
) -> Result<CuratedCatalogueResult> {
    let manifest = &reviewed.manifest;
    if !manifest.groups.is_empty()
        || manifest
            .skus
            .iter()
            .any(|row| row.supplemental_photos().next().is_none())
    {
        return Err(Error::validation(
            "Supplemental photos require at least one photo per SKU and no variant groups",
        ));
    }
    let initial = catalogue_skus(tx, manifest, Scope::Photos)?;
    let team = tx.team_id()?;
    let mut primaries = HashMap::new();
    for sku in initial.values() {
        if let Some(key) = legacy_primary(sku) {
            let body = tx.ports().storage.read(team, key)?.ok_or_else(|| {
                Error::validation(format!("SKU primary photo is unavailable: {}", sku.our_ref))
            })?;
            primaries.insert(sku.id, (key.to_owned(), digest(&body)));
        }
    }
    let validate = |skus: &HashMap<Uuid, Sku>| {
        for row in &manifest.skus {
            validate_supplemental(
                row,
                skus.get(&row.sku_id).found("SKU not found")?,
                primaries.get(&row.sku_id),
            )?;
        }
        Ok::<(), Error>(())
    };
    validate(&initial)?;
    if dry_run {
        return Ok(reviewed.receipt(&initial, false, 0));
    }
    let mut staged = HashMap::new();
    for row in &manifest.skus {
        let mut keys = HashMap::new();
        for (role, photo) in row.supplemental_photos() {
            let data = reviewed
                .image(&photo.filename)
                .ok_or_else(|| Error::internal("Reviewed photo is missing"))?;
            let relative = format!("skus/{}/{role}/{}.jpg", row.sku_id, photo.sha256);
            keys.insert(role, store_photo(tx, &relative, data, &photo.sha256)?);
        }
        staged.insert(row.sku_id, keys);
    }

    // The primary can change while storage is busy or this request waits on the team.
    skus::lock(tx, &selected_ids(manifest))?;
    require_owner(tx)?;
    let current = catalogue_skus(tx, manifest, Scope::Photos)?;
    validate(&current)?;
    let now = tx.now();
    for (id, mut keys) in staged {
        let before = current.get(&id).found("SKU not found")?;
        let mut sku = before.clone();
        if let Some(key) = keys.remove("setting") {
            sku.setting_photo_storage_key = Some(key);
        }
        if let Some(key) = keys.remove("detail") {
            sku.detail_photo_storage_key = Some(key);
        }
        if let Some(key) = keys.remove("second_detail") {
            sku.second_detail_photo_storage_key = Some(key);
        }
        if &sku != before {
            sku_rows::save(tx, before, &sku, now)?;
        }
    }
    Ok(reviewed.receipt(&current, true, 0))
}

fn selected_sku(tx: &mut Tx<'_>, manifest: &CuratedCatalogueManifest, id: Uuid) -> Result<Sku> {
    let mut selected = catalogue_skus(tx, manifest, Scope::Sku)?;
    let sku = selected.remove(&id).found("SKU not found")?;
    if !sku.storefront_catalogue_selected || sku.storefront_hidden {
        return Err(Error::validation(
            "A single SKU update requires an existing curated storefront SKU",
        ));
    }
    Ok(sku)
}

fn retained_photos(sku: &Sku, setting: Option<&str>) -> usize {
    usize::from(
        setting
            .or_else(|| present(&sku.setting_photo_storage_key))
            .is_some(),
    ) + usize::from(present(&sku.detail_photo_storage_key).is_some())
        + usize::from(present(&sku.second_detail_photo_storage_key).is_some())
}

fn update_selected_sku(
    tx: &mut Tx<'_>,
    reviewed: &ReviewedCatalogue,
    dry_run: bool,
) -> Result<CuratedCatalogueResult> {
    let manifest = &reviewed.manifest;
    let row = match manifest.skus.as_slice() {
        [row] if manifest.groups.is_empty() && row.gallery.is_some() => row,
        _ => {
            return Err(Error::validation(
                "A single SKU update needs one three-photo gallery and no groups",
            ));
        }
    };
    let sku = selected_sku(tx, manifest, row.sku_id)?;
    let source = row.setting_source(&sku)?;
    if let Some(key) = source {
        read_setting_photo(tx, row, &sku, key)?;
    }
    if dry_run {
        let count = retained_photos(&sku, source);
        return Ok(reviewed.receipt(&HashMap::from([(sku.id, sku)]), false, count));
    }
    let gallery = gallery_keys(tx, reviewed, row)?;
    skus::lock(tx, &[row.sku_id])?;
    require_owner(tx)?;
    let before = selected_sku(tx, manifest, row.sku_id)?;
    let mut sku = before.clone();
    if let Some(key) = row.setting_source(&before)? {
        let (data, hash) = read_setting_photo(tx, row, &before, key)?;
        let setting = if present(&before.setting_photo_storage_key) == Some(key) {
            key.to_owned()
        } else {
            store_photo(
                tx,
                &format!("skus/{}/setting/{hash}.jpg", row.sku_id),
                &data,
                &hash,
            )?
        };
        sku.setting_photo_storage_key = Some(setting);
    }
    row.write_details(&mut sku, gallery)?;
    if sku != before {
        let now = tx.now();
        sku_rows::save(tx, &before, &sku, now)?;
    }
    let count = retained_photos(&sku, None);
    Ok(reviewed.receipt(&HashMap::from([(sku.id, sku)]), true, count))
}

fn read_setting_photo(
    tx: &Tx<'_>,
    row: &ReviewedSku,
    sku: &Sku,
    key: &str,
) -> Result<(Vec<u8>, String)> {
    let unavailable =
        || Error::validation("The current photo must be available as a readable JPEG");
    let data = tx
        .ports()
        .storage
        .read(tx.team_id()?, key)?
        .ok_or_else(unavailable)?;
    if data.len() > 5 * 1024 * 1024 {
        return Err(Error::validation(
            "The current setting photo is larger than 5 MiB",
        ));
    }
    validate_jpeg(&data).map_err(|error| {
        if error.to_string() == "The catalogue archive or its image data is unreadable" {
            unavailable()
        } else {
            error
        }
    })?;
    let hash = digest(&data);
    if present(&sku.setting_photo_storage_key) == Some(key) && hash != digest_from_key(key) {
        return Err(Error::conflict(
            "The retained setting photo did not match its checksum",
        ));
    }
    row.require_distinct_setting(&hash)?;
    if [
        &sku.detail_photo_storage_key,
        &sku.second_detail_photo_storage_key,
    ]
    .into_iter()
    .filter_map(present)
    .any(|key| digest_from_key(key) == hash)
    {
        return Err(Error::validation(
            "The retained setting photo must be distinct from the detail photo",
        ));
    }
    Ok((data, hash))
}

fn reconcile_groups(
    tx: &mut Tx<'_>,
    team: Uuid,
    manifest: &CuratedCatalogueManifest,
) -> Result<()> {
    let edited: Vec<_> = manifest
        .skus
        .iter()
        .filter(|row| row.gallery.is_some())
        .map(|row| row.sku_id)
        .collect();
    let group_ids: Vec<_> = manifest
        .groups
        .iter()
        .map(|row| {
            Uuid::new_v5(
                &team,
                format!("curated-catalogue:{}", row.folded_title()).as_bytes(),
            )
        })
        .collect();
    let existing = queries::existing_variants(tx, team, &edited, &group_ids)?;
    let now = tx.now();
    let mut desired = HashMap::new();
    for (group, id) in manifest.groups.iter().zip(group_ids) {
        let options = serde_json::to_value(group.options()).map_err(Error::internal)?;
        queries::save_group(tx, team, id, &group.title, &options, now)?;
        for variant in &group.variants {
            let signature = serde_json::to_string(&variant.options).map_err(Error::internal)?;
            if signature.chars().count() > 2048 {
                return Err(Error::validation(
                    "Product group option values are too long",
                ));
            }
            let options = serde_json::to_value(&variant.options).map_err(Error::internal)?;
            desired.insert(
                variant.sku_id,
                queries::Variant {
                    group: id,
                    options,
                    signature,
                },
            );
        }
    }
    let mut remove = Vec::new();
    for (id, sku, previous) in existing {
        if desired.get(&sku) == Some(&previous) {
            desired.remove(&sku);
        } else {
            remove.push(id);
        }
    }
    if !remove.is_empty() {
        queries::remove_variants(tx, team, &remove)?;
    }
    for (sku, variant) in desired {
        queries::add_variant(tx, team, sku, &variant, now)?;
    }
    Ok(())
}
