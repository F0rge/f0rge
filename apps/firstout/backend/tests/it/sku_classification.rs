//! The category repair at startup. `sku_catalogue_fields.rs` tests the rows it fixes; this is
//! the count of names it does not know, which the server only logs. And the default materials.

use std::collections::BTreeSet;

use firstout_backend::{
    application::sku_classification::relink_sku_categories,
    domain::{catalogue_lists::DEFAULT_MATERIALS, text_enum::TextEnum},
};
use serde_json::json;

use crate::support::{
    TestApp,
    factories::{catalogue::ensure_category, rows::insert},
};

#[actix_web::test]
async fn the_category_repair_counts_names_it_does_not_know() {
    let app = TestApp::new().await;
    let sofas = ensure_category(&app, "Sofas");
    let decor = ensure_category(&app, "Décor");
    let other = app.add_team("relink-other-org").to_string();
    for (reference, fields) in [
        ("RL-1", json!({"category": " sofas "})),
        ("RL-2", json!({"category": "Lamps"})),
        ("RL-3", json!({"category": null, "category_id": sofas})),
        // Renamed to an unmanaged name, with the old link left behind.
        ("RL-4", json!({"category": "Lamps", "category_id": sofas})),
        // The same name once its accent is folded: nothing to do.
        ("RL-5", json!({"category": " decor ", "category_id": decor})),
        ("RL-6", json!({"category": "Lamps", "team_id": other})),
    ] {
        let mut row = json!({
            "our_ref": reference, "our_barcode": reference, "name": reference,
            "design": reference, "fabric": "-",
        });
        row.as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        insert(&app, "skus", row);
    }
    assert_eq!(app.tx(relink_sku_categories), (3, 2));
    // Only the unmanaged names are reported again.
    assert_eq!(app.tx(relink_sku_categories), (0, 2));
}

/// From `tests/test_sku_catalogue_lists_migration.py`: the migration has its own copy.
#[actix_web::test]
async fn test_frozen_materials_match_the_model_at_this_revision() {
    let app = TestApp::unseeded(|_| {}).await;
    let rows = app.rows("SELECT name, family FROM materials", &[]);
    let migrated: BTreeSet<_> = rows
        .iter()
        .map(|row| {
            (
                row["name"].as_str().unwrap(),
                row["family"].as_str().unwrap(),
            )
        })
        .collect();
    let defaults = DEFAULT_MATERIALS
        .iter()
        .map(|(name, family)| (*name, family.as_str()));
    assert_eq!(migrated, defaults.collect());
}
