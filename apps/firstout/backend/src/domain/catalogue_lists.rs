//! Managed catalogue lists: categories with one level of sub-categories, and materials.

use std::collections::{BTreeSet, HashMap};

use serde::Serialize;
use unicode_normalization::{UnicodeNormalization, char::canonical_combining_class};
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    error::{Error, Result},
    shop_categories::{SHOP_CATEGORIES, is_section},
    sku_classification::finish_label,
    skus::Lifecycle,
    text::strip,
};
use crate::text_enum;

/// Case- and accent-insensitive key: "Boucle" and "Bouclé" are the same name. Python's
/// `casefold`, then NFKD without its combining marks.
pub fn fold_name(name: &str) -> String {
    let folded = strip(name).chars().flat_map(|ch| {
        // Upper and then lower case is the full case folding of every character but this one
        // (and Cherokee letters, which keep one case here and the other there).
        let keep = (ch == 'ı').then_some(ch);
        let fold = keep.is_none().then(|| ch.to_uppercase());
        keep.into_iter()
            .chain(fold.into_iter().flatten().flat_map(char::to_lowercase))
    });
    folded
        .nfkd()
        .filter(|ch| canonical_combining_class(*ch) == 0)
        .collect()
}

/// Whether one of these names is the same as `name` to a person.
pub fn is_taken<'a>(name: &str, others: impl IntoIterator<Item = &'a String>) -> bool {
    let key = fold_name(name);
    others.into_iter().any(|other| fold_name(other) == key)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkuCategory {
    pub id: Uuid,
    pub name: String,
    /// `None` for a category; a sub-category belongs to exactly one category.
    pub parent_id: Option<Uuid>,
    /// A shop section slug, on top-level categories only.
    pub shop_category: Option<String>,
    pub is_archived: bool,
}

impl SkuCategory {
    /// What messages call it.
    pub fn kind(&self) -> &'static str {
        if self.parent_id.is_none() {
            "category"
        } else {
            "sub-category"
        }
    }
}

/// `None` leaves a field alone.
#[derive(Debug, Clone, Default)]
pub struct CategoryChange {
    pub name: Option<String>,
    pub is_archived: Option<bool>,
    /// `Some(None)` clears the shop section.
    pub shop_category: Option<Option<String>>,
    /// Accepted only to refuse a move clearly.
    pub parent_id: Option<Option<Uuid>>,
}

pub fn category_taken(name: &str, parent_id: Option<Uuid>) -> Error {
    let level = if parent_id.is_none() {
        "category"
    } else {
        "sub-category in this category"
    };
    Error::conflict(format!("An active {level} is already called '{name}'."))
}

pub fn parent_archived(name: &str) -> Error {
    Error::conflict(format!("'{name}' is archived. Restore it first."))
}

/// Refuses a section on a sub-category and one the shop does not have.
pub fn check_shop_category(value: Option<&str>, parent_id: Option<Uuid>) -> Result<()> {
    let Some(value) = value else {
        return Ok(());
    };
    let reason = if parent_id.is_some() {
        "Only a top-level category can have a shop section.".to_owned()
    } else if !is_section(value) {
        format!("Unknown shop section '{value}'.")
    } else {
        return Ok(());
    };
    Err(Error::fields([("shop_category", reason)]))
}

/// Why a category that active SKUs use cannot be archived.
pub fn category_in_use(count: i64, kind: &str) -> Error {
    let (plural, verb, them) = if count == 1 {
        ("", "uses", "it")
    } else {
        ("s", "use", "them")
    };
    Error::conflict(format!(
        "{count} active SKU{plural} {verb} this {kind}. Move {them} to another {kind} first."
    ))
}

/// Where a category's sales post.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct SalesAccount {
    pub code: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ShopSection {
    pub slug: &'static str,
    pub label: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct CategoryResponse {
    pub id: Uuid,
    pub name: String,
    pub parent_id: Option<Uuid>,
    pub is_archived: bool,
    /// Top-level only; always null on a sub-category.
    pub shop_category: Option<String>,
    /// The category's ledger map. A sub-category posts with its parent.
    pub sales_account: Option<SalesAccount>,
    /// Active SKUs using this category (top-level) or sub-category.
    pub sku_count: i64,
    #[schema(no_recursion)]
    pub subcategories: Vec<CategoryResponse>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct CategoryTree {
    pub categories: Vec<CategoryResponse>,
    pub shop_sections: Vec<ShopSection>,
}

impl CategoryTree {
    /// Top-level categories with their sub-categories, active rows first.
    ///
    /// `Archived` keeps an active category that has archived sub-categories, so each of those
    /// is shown under its parent. `sales_accounts` is keyed by lower-case category name.
    pub fn new(
        mut rows: Vec<SkuCategory>,
        lifecycle: Lifecycle,
        sku_counts: &HashMap<Uuid, i64>,
        sales_accounts: &HashMap<String, SalesAccount>,
    ) -> Self {
        rows.sort_by_cached_key(|row| (row.is_archived, fold_name(&row.name)));
        let (tops, subs): (Vec<_>, Vec<_>) =
            rows.into_iter().partition(|row| row.parent_id.is_none());
        let mut children: HashMap<Uuid, Vec<SkuCategory>> = HashMap::new();
        for sub in subs {
            if let Some(parent_id) = sub.parent_id {
                children.entry(parent_id).or_default().push(sub);
            }
        }
        let count = |id: &Uuid| sku_counts.get(id).copied().unwrap_or_default();
        let mut categories = Vec::new();
        for top in tops {
            let account = sales_accounts
                .get(&strip(&top.name).to_lowercase())
                .cloned();
            let subcategories: Vec<CategoryResponse> = children
                .remove(&top.id)
                .unwrap_or_default()
                .into_iter()
                .filter(|sub| lifecycle.shows(sub.is_archived))
                .map(|sub| CategoryResponse {
                    sku_count: count(&sub.id),
                    id: sub.id,
                    name: sub.name,
                    parent_id: Some(top.id),
                    is_archived: sub.is_archived,
                    shop_category: None,
                    sales_account: account.clone(),
                    subcategories: Vec::new(),
                })
                .collect();
            if lifecycle.shows(top.is_archived) || !subcategories.is_empty() {
                categories.push(CategoryResponse {
                    sku_count: count(&top.id),
                    id: top.id,
                    name: top.name,
                    parent_id: None,
                    is_archived: top.is_archived,
                    shop_category: top.shop_category,
                    sales_account: account,
                    subcategories,
                });
            }
        }
        Self {
            categories,
            shop_sections: shop_sections(),
        }
    }

    /// The category or sub-category with this ID.
    pub fn find(self, id: Uuid) -> Option<CategoryResponse> {
        self.categories.into_iter().find_map(|mut top| {
            if top.id == id {
                return Some(top);
            }
            let index = top.subcategories.iter().position(|sub| sub.id == id)?;
            Some(top.subcategories.swap_remove(index))
        })
    }
}

/// Every section by slug, with its name as the storefront shows it.
pub fn shop_sections() -> Vec<ShopSection> {
    let slugs: BTreeSet<&str> = SHOP_CATEGORIES.iter().map(|(_, slug)| *slug).collect();
    slugs
        .into_iter()
        .map(|slug| ShopSection {
            slug,
            label: match slug {
                "sofas-armchairs" => "Sofas & Armchairs",
                "dining-room" => "Dining Room",
                "bedroom" => "Bedroom",
                "coffee-console-tables" => "Coffee & Console Tables",
                other => other,
            },
        })
        .collect()
}

text_enum! {
    /// In display order.
    pub enum MaterialFamily: Literal {
        Fabric = "fabric",
        Leather = "leather",
        Wood = "wood",
        Stone = "stone",
        Metal = "metal",
        Glass = "glass",
        Woven = "woven",
        Other = "other",
    }
}

/// What a new business starts with. Migration 120 gave existing ones the same.
pub const DEFAULT_MATERIALS: [(&str, MaterialFamily); 18] = [
    ("Bouclé", MaterialFamily::Fabric),
    ("Velvet", MaterialFamily::Fabric),
    ("Linen", MaterialFamily::Fabric),
    ("Wool", MaterialFamily::Fabric),
    ("Leather", MaterialFamily::Leather),
    ("Oak", MaterialFamily::Wood),
    ("Ash", MaterialFamily::Wood),
    ("Teak", MaterialFamily::Wood),
    ("Beech", MaterialFamily::Wood),
    ("Walnut", MaterialFamily::Wood),
    ("Pine", MaterialFamily::Wood),
    ("Travertine", MaterialFamily::Stone),
    ("Marble", MaterialFamily::Stone),
    ("Brass", MaterialFamily::Metal),
    ("Steel", MaterialFamily::Metal),
    ("Aluminium", MaterialFamily::Metal),
    ("Glass", MaterialFamily::Glass),
    ("Rattan", MaterialFamily::Woven),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Material {
    pub id: Uuid,
    pub name: String,
    pub family: MaterialFamily,
    pub is_archived: bool,
}

/// `None` leaves a field alone.
#[derive(Debug, Clone, Default)]
pub struct MaterialChange {
    pub name: Option<String>,
    pub family: Option<MaterialFamily>,
    pub is_archived: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct MaterialResponse {
    pub id: Uuid,
    pub name: String,
    pub family: MaterialFamily,
    pub is_archived: bool,
    /// Active SKUs carrying it as main or other material.
    pub sku_count: i64,
}

impl MaterialResponse {
    pub fn new(material: Material, sku_counts: &HashMap<Uuid, i64>) -> Self {
        Self {
            sku_count: sku_counts.get(&material.id).copied().unwrap_or_default(),
            id: material.id,
            name: material.name,
            family: material.family,
            is_archived: material.is_archived,
        }
    }
}

/// Active first, then by family and name.
pub fn sort_materials(materials: &mut [Material]) {
    materials.sort_by_cached_key(|row| (row.is_archived, row.family as u8, fold_name(&row.name)));
}

pub fn material_taken(name: &str) -> Error {
    Error::conflict(format!("An active material is already called '{name}'."))
}

/// The parts of a SKU its finish label depends on, and those that must be unique.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinishedSku {
    pub id: Uuid,
    pub our_ref: String,
    pub design: String,
    /// The finish label.
    pub fabric: String,
    pub colour_name: Option<String>,
}

/// New finish labels for the SKUs of a material that gets a new name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Relabelling {
    /// SKU and its new label.
    pub labels: Vec<(Uuid, String)>,
    /// Our reference by lower-case design and new label.
    refs: HashMap<(String, String), String>,
    clashes: Vec<String>,
}

impl Relabelling {
    /// Relabels the SKUs whose label was derived from the old name.
    ///
    /// A label that never was "{colour} {material}" (a legacy, hand-typed one) is left alone:
    /// it does not name the material, and rewriting it could lose detail.
    pub fn new(skus: &[FinishedSku], old_name: &str, new_name: &str) -> Self {
        let mut plan = Self::default();
        for sku in skus {
            let colour = sku.colour_name.as_deref();
            let (Some(old), Some(new)) = (
                finish_label(colour, Some(old_name)),
                finish_label(colour, Some(new_name)),
            ) else {
                continue;
            };
            if sku.fabric.to_lowercase() != old.to_lowercase() {
                continue;
            }
            let key = (sku.design.to_lowercase(), new.to_lowercase());
            plan.labels.push((sku.id, new));
            if let Some(other) = plan.refs.insert(key, sku.our_ref.clone()) {
                plan.clashes.push(format!("{other} and {}", sku.our_ref));
            }
        }
        plan
    }

    /// Lower-case designs and labels that SKUs outside the plan must not have.
    pub fn pairs(&self) -> impl Iterator<Item = &(String, String)> {
        self.refs.keys()
    }

    /// Notes the SKUs outside the plan that already have one of its pairs.
    pub fn check(&mut self, others: &[FinishedSku]) {
        for other in others {
            let key = (other.design.to_lowercase(), other.fabric.to_lowercase());
            if let Some(mine) = self.refs.get(&key) {
                self.clashes.push(format!("{mine} and {}", other.our_ref));
            }
        }
    }

    /// The labels, unless two SKUs would end up with one design and finish.
    pub fn finish(self, new_name: &str) -> Result<Vec<(Uuid, String)>> {
        if self.clashes.is_empty() {
            return Ok(self.labels);
        }
        Err(Error::conflict(format!(
            "Renaming to '{new_name}' would give SKUs the same design, colour and material: {}. \
             Change one of them first.",
            self.clashes.join("; ")
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Expected values from Python's `fold_name`.
    #[test]
    fn names_fold_like_the_pythons() {
        for (name, key) in [
            (" Bouclé ", "boucle"),
            ("DÉCOR", "decor"),
            ("Straße", "strasse"),
            ("ΟΔΟΣ οδός", "οδοσ οδοσ"),
            ("ﬁnish №2", "finish No2"),
            ("İpek ışık", "ipek ısık"),
        ] {
            assert_eq!(fold_name(name), key, "{name}");
        }
    }

    #[test]
    fn sections_are_listed_by_slug() {
        let labels: Vec<_> = shop_sections().iter().map(|row| row.label).collect();
        assert_eq!(
            labels,
            [
                "Bedroom",
                "Coffee & Console Tables",
                "Dining Room",
                "Sofas & Armchairs"
            ]
        );
    }

    #[test]
    fn one_sku_is_spoken_of_in_the_singular() {
        assert_eq!(
            category_in_use(1, "category").to_string(),
            "1 active SKU uses this category. Move it to another category first."
        );
        assert_eq!(
            category_in_use(2, "sub-category").to_string(),
            "2 active SKUs use this sub-category. Move them to another sub-category first."
        );
    }
}
