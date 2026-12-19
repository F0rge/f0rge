//! Managed catalogue lists: categories with one level of sub-categories, and materials.

use uuid::Uuid;

use crate::{
    domain::{
        catalogue_lists::{
            CategoryChange, CategoryResponse, CategoryTree, Material, MaterialChange,
            MaterialFamily, MaterialResponse, Relabelling, SkuCategory, category_in_use,
            category_taken, check_shop_category, is_taken, material_taken, parent_archived,
            sort_materials,
        },
        error::{Error, Found, Result},
        skus::Lifecycle,
        time::Timestamp,
    },
    infrastructure::db::{OnIntegrity, Tx, catalogue_lists},
};

// Categories.

pub fn category_tree(tx: &mut Tx<'_>, lifecycle: Lifecycle) -> Result<CategoryTree> {
    let team_id = tx.team_id()?;
    let rows = catalogue_lists::list_categories(tx, team_id)?;
    let counts = catalogue_lists::category_sku_counts(tx, team_id)?;
    let accounts = catalogue_lists::sales_accounts(tx, team_id)?;
    Ok(CategoryTree::new(rows, lifecycle, &counts, &accounts))
}

pub fn create_category(
    tx: &mut Tx<'_>,
    name: &str,
    parent_id: Option<Uuid>,
    shop_category: Option<&str>,
) -> Result<CategoryResponse> {
    if let Some(parent_id) = parent_id {
        let parent = category(tx, parent_id)?;
        if parent.parent_id.is_some() {
            return Err(Error::conflict(format!(
                "'{}' is a sub-category; sub-categories cannot have their own.",
                parent.name
            )));
        }
        if parent.is_archived {
            return Err(parent_archived(&parent.name));
        }
    }
    check_shop_category(shop_category, parent_id)?;
    ensure_category_free(tx, name, parent_id, None)?;
    let now = tx.now();
    let id = tx
        .unit_of_work(|tx| {
            Ok(catalogue_lists::insert_category(
                tx,
                name,
                parent_id,
                shop_category,
                now,
            )?)
        })
        .on_integrity(|| category_taken(name, parent_id))?;
    category_response(tx, id)
}

pub fn update_category(
    tx: &mut Tx<'_>,
    id: Uuid,
    change: &CategoryChange,
) -> Result<CategoryResponse> {
    let before = category(tx, id)?;
    let parent_id = before.parent_id;
    if change.parent_id.is_some_and(|wanted| wanted != parent_id) {
        return Err(Error::conflict(
            "A category cannot move to another level or parent. \
             Add a new sub-category under the right category instead.",
        ));
    }
    if let Some(shop_category) = &change.shop_category {
        check_shop_category(shop_category.as_deref(), parent_id)?;
    }
    let mut category = before.clone();
    if let Some(name) = &change.name {
        category.name.clone_from(name);
    }
    if let Some(is_archived) = change.is_archived {
        category.is_archived = is_archived;
    }
    if let Some(shop_category) = &change.shop_category {
        category.shop_category.clone_from(shop_category);
    }
    let renamed = category.name != before.name;
    if renamed && !category.is_archived {
        ensure_category_free(tx, &category.name, parent_id, Some(id))?;
    }
    let now = tx.now();
    tx.unit_of_work(|tx| save_category(tx, &before, &category, now))
        .on_integrity(|| category_taken(&category.name, parent_id))?;
    category_response(tx, id)
}

/// Writes a category and everything that follows from what changed.
fn save_category(
    tx: &mut Tx<'_>,
    before: &SkuCategory,
    category: &SkuCategory,
    now: Timestamp,
) -> Result<()> {
    let team_id = tx.team_id()?;
    let is_top_level = category.parent_id.is_none();
    if before.name != category.name && is_top_level {
        rename_followers(tx, before, &category.name, now)?;
    }
    match (before.is_archived, category.is_archived) {
        (false, true) => {
            let in_use = catalogue_lists::category_sku_count(tx, team_id, category)?;
            if in_use > 0 {
                return Err(category_in_use(in_use, category.kind()));
            }
            // Its sub-categories are unused here: every SKU in one is also in this category.
            if is_top_level {
                catalogue_lists::archive_children(tx, team_id, category.id, now)?;
            }
        }
        (true, false) => {
            if let Some(parent_id) = category.parent_id {
                let parent = self::category(tx, parent_id)?;
                if parent.is_archived {
                    return Err(parent_archived(&parent.name));
                }
            }
            ensure_category_free(tx, &category.name, category.parent_id, Some(category.id))?;
        }
        _ => {}
    }
    if before.shop_category != category.shop_category {
        catalogue_lists::touch_skus(tx, team_id, category.id, now)?;
    }
    Ok(catalogue_lists::save_category(tx, before, category, now)?)
}

/// `skus.category` and the ledger map follow the name in the same transaction.
fn rename_followers(
    tx: &mut Tx<'_>,
    before: &SkuCategory,
    name: &str,
    now: Timestamp,
) -> Result<()> {
    let team_id = tx.team_id()?;
    catalogue_lists::rename_on_skus(tx, team_id, before.id, name)?;
    let target = catalogue_lists::account_map(tx, team_id, name)?;
    let mapping = catalogue_lists::account_map(tx, team_id, &before.name)?;
    let own = mapping.as_ref().map(|(id, _)| *id);
    if let Some((id, category)) = target
        && Some(id) != own
    {
        return Err(Error::conflict(format!(
            "Category posting already has an entry named '{category}'. \
             Rename or remove that entry first."
        )));
    }
    if let Some((id, category)) = mapping
        && category != name
    {
        catalogue_lists::rename_account_map(tx, id, name, now)?;
    }
    Ok(())
}

fn category(tx: &mut Tx<'_>, id: Uuid) -> Result<SkuCategory> {
    let team_id = tx.team_id()?;
    catalogue_lists::category(tx, team_id, id)?.found("Category not found")
}

fn category_response(tx: &mut Tx<'_>, id: Uuid) -> Result<CategoryResponse> {
    category_tree(tx, Lifecycle::All)?
        .find(id)
        .found("Category not found")
}

fn ensure_category_free(
    tx: &mut Tx<'_>,
    name: &str,
    parent_id: Option<Uuid>,
    except: Option<Uuid>,
) -> Result<()> {
    let team_id = tx.team_id()?;
    let others = catalogue_lists::active_level(tx, team_id, parent_id)?;
    let others = others.iter().filter(|other| Some(other.id) != except);
    if is_taken(name, others.map(|other| &other.name)) {
        return Err(category_taken(name, parent_id));
    }
    Ok(())
}

// Materials.

pub fn list_materials(tx: &mut Tx<'_>, lifecycle: Lifecycle) -> Result<Vec<MaterialResponse>> {
    let team_id = tx.team_id()?;
    let counts = catalogue_lists::material_sku_counts(tx, team_id)?;
    let mut rows = catalogue_lists::list_materials(tx, team_id)?;
    rows.retain(|row| lifecycle.shows(row.is_archived));
    sort_materials(&mut rows);
    Ok(rows
        .into_iter()
        .map(|row| MaterialResponse::new(row, &counts))
        .collect())
}

pub fn create_material(
    tx: &mut Tx<'_>,
    name: &str,
    family: MaterialFamily,
) -> Result<MaterialResponse> {
    ensure_material_free(tx, name, None)?;
    let now = tx.now();
    let id = tx
        .unit_of_work(|tx| Ok(catalogue_lists::insert_material(tx, name, family, now)?))
        .on_integrity(|| material_taken(name))?;
    material_response(tx, id)
}

/// Archiving is always allowed: SKUs keep the material, it just cannot be newly picked.
pub fn update_material(
    tx: &mut Tx<'_>,
    id: Uuid,
    change: &MaterialChange,
) -> Result<MaterialResponse> {
    let before = material(tx, id)?;
    let material = Material {
        id,
        name: change.name.clone().unwrap_or_else(|| before.name.clone()),
        family: change.family.unwrap_or(before.family),
        is_archived: change.is_archived.unwrap_or(before.is_archived),
    };
    let renamed = material.name != before.name;
    if !material.is_archived && (renamed || before.is_archived) {
        ensure_material_free(tx, &material.name, Some(id))?;
    }
    let (team_id, now) = (tx.team_id()?, tx.now());
    let mut saved = before.clone();
    let mut labels = Vec::new();
    if renamed {
        // Python writes the archive change here, under the old name and outside the step that
        // answers 409: a 500 when that name was taken meanwhile.
        saved.is_archived = material.is_archived;
        catalogue_lists::save_material(tx, &before, &saved, now)?;
        labels = new_finish_labels(tx, &before, &material.name)?;
    }
    tx.unit_of_work(|tx| {
        catalogue_lists::save_material(tx, &saved, &material, now)?;
        for (sku_id, label) in &labels {
            catalogue_lists::set_finish_label(tx, team_id, *sku_id, label)?;
        }
        Ok(())
    })
    .on_integrity(|| material_taken(&material.name))?;
    material_response(tx, id)
}

fn new_finish_labels(
    tx: &mut Tx<'_>,
    material: &Material,
    new_name: &str,
) -> Result<Vec<(Uuid, String)>> {
    let team_id = tx.team_id()?;
    let skus = catalogue_lists::skus_made_of(tx, team_id, material.id)?;
    let mut plan = Relabelling::new(&skus, &material.name, new_name);
    if !plan.labels.is_empty() {
        let relabelled: Vec<Uuid> = plan.labels.iter().map(|(sku_id, _)| *sku_id).collect();
        let others = catalogue_lists::skus_with_finish(tx, team_id, plan.pairs(), &relabelled)?;
        plan.check(&others);
    }
    plan.finish(new_name)
}

fn material(tx: &mut Tx<'_>, id: Uuid) -> Result<Material> {
    let team_id = tx.team_id()?;
    catalogue_lists::material(tx, team_id, id)?.found("Material not found")
}

fn material_response(tx: &mut Tx<'_>, id: Uuid) -> Result<MaterialResponse> {
    let team_id = tx.team_id()?;
    let material = material(tx, id)?;
    let counts = catalogue_lists::material_sku_counts(tx, team_id)?;
    Ok(MaterialResponse::new(material, &counts))
}

fn ensure_material_free(tx: &mut Tx<'_>, name: &str, except: Option<Uuid>) -> Result<()> {
    let team_id = tx.team_id()?;
    let rows = catalogue_lists::list_materials(tx, team_id)?;
    let others = rows
        .iter()
        .filter(|other| !other.is_archived && Some(other.id) != except);
    if is_taken(name, others.map(|other| &other.name)) {
        return Err(material_taken(name));
    }
    Ok(())
}
