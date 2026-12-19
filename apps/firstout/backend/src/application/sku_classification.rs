//! Looking up the categories and materials a SKU names.
//!
//! The lists are controlled: only their own routes and the migrations add to them.
//! `seed_categories` is the one exception, for the playground and local fixtures.

use std::collections::{BTreeSet, HashMap};

use uuid::Uuid;

use crate::{
    domain::{
        catalogue_lists::{Material, SkuCategory, fold_name},
        error::Result,
        shop_categories::default_section,
        text::strip,
    },
    infrastructure::db::{Tx, catalogue_lists},
};

/// The active category with this name, top-level when `parent_id` is `None`.
///
/// Ignores capitals and accents, as the list itself does ("Decor" finds "Décor"). The exact
/// spelling wins.
pub fn category_by_name(
    tx: &mut Tx<'_>,
    name: &str,
    parent_id: Option<Uuid>,
) -> Result<Option<SkuCategory>> {
    let team_id = tx.team_id()?;
    // ponytail: reads one level's active names; fine for a managed list of tens of rows.
    let mut level = catalogue_lists::active_level(tx, team_id, parent_id)?;
    let (exact, key) = (strip(name).to_lowercase(), fold_name(name));
    let found = level
        .iter()
        .position(|row| row.name.to_lowercase() == exact)
        .or_else(|| level.iter().position(|row| fold_name(&row.name) == key));
    Ok(found.map(|index| level.swap_remove(index)))
}

pub fn categories_by_id(
    tx: &mut Tx<'_>,
    ids: impl IntoIterator<Item = Option<Uuid>>,
) -> Result<HashMap<Uuid, SkuCategory>> {
    let (team_id, ids) = (tx.team_id()?, distinct(ids));
    let rows = catalogue_lists::categories_by_ids(tx, team_id, &ids)?;
    Ok(rows.into_iter().map(|row| (row.id, row)).collect())
}

pub fn materials_by_id(
    tx: &mut Tx<'_>,
    ids: impl IntoIterator<Item = Option<Uuid>>,
) -> Result<HashMap<Uuid, Material>> {
    let (team_id, ids) = (tx.team_id()?, distinct(ids));
    let rows = catalogue_lists::materials_by_ids(tx, team_id, &ids)?;
    Ok(rows.into_iter().map(|row| (row.id, row)).collect())
}

fn distinct(ids: impl IntoIterator<Item = Option<Uuid>>) -> Vec<Uuid> {
    let ids: BTreeSet<Uuid> = ids.into_iter().flatten().collect();
    ids.into_iter().collect()
}

/// Seeds and local fixtures only: makes sure these top-level categories exist, each in the
/// shop section of its name. Keyed by lower-case name.
pub fn seed_categories(tx: &mut Tx<'_>, names: &[&str]) -> Result<HashMap<String, SkuCategory>> {
    let mut found = HashMap::new();
    for name in names.iter().map(|name| strip(name)) {
        let key = name.to_lowercase();
        if name.is_empty() || found.contains_key(&key) {
            continue;
        }
        if category_by_name(tx, name, None)?.is_none() {
            let now = tx.now();
            catalogue_lists::insert_category(tx, name, None, default_section(name), now)?;
        }
        if let Some(category) = category_by_name(tx, name, None)? {
            found.insert(key, category);
        }
    }
    Ok(found)
}

/// Makes each SKU's link to its category agree with the category text: the startup repair.
///
/// The previous backend (during a release, or after a rollback) writes only the text.
///
/// - Text that names a top-level category is linked to it and takes its spelling. A
///   sub-category that no longer fits is cleared.
/// - Blank text clears the link and the sub-category.
/// - Text that names no category is logged and counted, never created. A link it still has is
///   cleared, so the SKU leaves its old shop section and posts by its text.
///
/// One query when nothing needs fixing. Returns how many SKUs were fixed and how many name an
/// unknown category.
pub fn relink_sku_categories(tx: &mut Tx<'_>) -> Result<(usize, usize)> {
    let team_id = tx.team_id()?;
    let links = catalogue_lists::disagreeing_links(tx, team_id)?;
    if links.is_empty() {
        return Ok((0, 0));
    }
    // Active categories first, then the oldest.
    let categories = catalogue_lists::list_categories(tx, team_id)?;
    let top_level = || categories.iter().filter(|row| row.parent_id.is_none());
    let (mut fixed, mut unmatched) = (0, Vec::new());
    for link in &links {
        let text = strip(link.category.as_deref().unwrap_or_default());
        let mut found = link
            .named
            .and_then(|id| top_level().find(|row| row.id == id));
        if found.is_none() && !text.is_empty() {
            // SQL ignored capitals only; the list ignores accents too.
            let key = fold_name(text);
            found = top_level().find(|row| fold_name(&row.name) == key);
            if found.is_none() {
                unmatched.push(text);
            }
            if found.map(|row| row.id) == link.category_id {
                continue;
            }
        }
        let subcategory_id = categories
            .iter()
            .find(|row| Some(row.id) == link.subcategory_id)
            .filter(|sub| sub.parent_id == found.map(|row| row.id))
            .map(|sub| sub.id);
        let now = tx.now();
        catalogue_lists::relink(tx, link, found, subcategory_id, now)?;
        fixed += 1;
    }
    if fixed > 0 {
        tracing::warn!(
            "Re-linked or unlinked the category of {fixed} SKU(s) written by an older backend"
        );
    }
    if !unmatched.is_empty() {
        let names: BTreeSet<&str> = unmatched.iter().copied().collect();
        let names: Vec<&str> = names.into_iter().take(20).collect();
        tracing::warn!(
            "{} SKU(s) name a category that is not in the managed list; add it in Settings: {}",
            unmatched.len(),
            names.join(", ")
        );
    }
    Ok((fixed, unmatched.len()))
}
