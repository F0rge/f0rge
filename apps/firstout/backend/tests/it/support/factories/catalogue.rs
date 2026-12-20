//! Python's `tests/catalogue_lists.py`: a SKU may only name a category that exists, so
//! tests create the ones they use.

use serde_json::json;

use super::rows::insert;
use crate::support::TestApp;

/// Python's `SHOP_CATEGORIES`: the shop section a new top-level category gets by its name.
const SHOP_SECTIONS: [(&str, &str); 6] = [
    ("sofas", "sofas-armchairs"),
    ("armchairs", "sofas-armchairs"),
    ("dining room", "dining-room"),
    ("bedroom", "bedroom"),
    ("coffee and lamp tables", "coffee-console-tables"),
    ("consoles and tv units", "coffee-console-tables"),
];

pub fn shop_section(category: &str) -> Option<&'static str> {
    let name = category.trim().to_lowercase();
    let known = SHOP_SECTIONS.iter().find(|(known, _)| *known == name);
    known.map(|(_, section)| *section)
}

/// The ID of the active top-level category with this name in any case, created when missing.
pub fn ensure_category(app: &TestApp, name: &str) -> String {
    let known = app.value(
        "SELECT to_jsonb(id) AS value FROM sku_categories
         WHERE team_id = $1::uuid AND parent_id IS NULL AND NOT is_archived AND lower(name) = lower($2)",
        &[&app.team_id().to_string(), name],
    );
    let create = || json!({"name": name, "shop_category": shop_section(name)});
    known.as_str().map_or_else(
        || insert(app, "sku_categories", create()),
        ToOwned::to_owned,
    )
}

/// The ID of the active material with this name in any case, created when missing.
pub fn ensure_material(app: &TestApp, name: &str, family: &str) -> String {
    let known = app.value(
        "SELECT to_jsonb(id) AS value FROM materials
         WHERE team_id = $1::uuid AND NOT is_archived AND lower(name) = lower($2)",
        &[&app.team_id().to_string(), name],
    );
    let create = || json!({"name": name, "family": family});
    known
        .as_str()
        .map_or_else(|| insert(app, "materials", create()), ToOwned::to_owned)
}
