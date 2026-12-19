//! The category repair at startup. `sku_catalogue_fields.rs` tests the rows it fixes; this is
//! the count of names it does not know, which the server only logs.

use firstout_backend::application::sku_classification::relink_sku_categories;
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
