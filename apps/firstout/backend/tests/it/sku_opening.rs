//! S1 opening on-hand on SKU create.

use serde_json::json;

use crate::support::{
    TestApp,
    factories::{
        skus::{id, sku, sku_path},
        values::{dec, decimal},
    },
    row,
};

#[actix_web::test]
async fn test_create_sku_with_opening_at_kramerville() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location_id = app.location_id(&owner, "Kramerville").await;
    let created = sku("OPEN-KRAM-REF")
        .with("opening_location_id", location_id.as_str())
        .with("opening_qty", 5)
        .with("opening_unit_cost_zar", "100.00")
        .create(&owner)
        .await;

    let inventory = owner.get("/api/v1/inventory").await.expect(200);
    let item = row(&inventory, "sku_id", id(&created));
    assert_eq!(item["on_hand"], 5.0);
    let place = row(&item["locations"], "location_id", &location_id);
    assert_eq!(place["on_hand"], 5.0);
    assert_eq!(decimal(&place["unit_cost_zar"]), dec("100.0000"));

    let audit = format!("{}/cost-audit", sku_path(&created));
    let audit = owner.get(&audit).await.expect(200);
    row(&audit, "source", "opening");
}

#[actix_web::test]
async fn test_partial_opening_fields_return_422() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location_id = app.location_id(&owner, "Kramerville").await;
    let partial = owner
        .post(
            "/api/v1/skus",
            json!({
                "our_ref": "OPEN-PART-REF",
                "our_barcode": "OPEN-PART-BAR",
                "name": "Opening sofa",
                "design": "Opening partial design",
                "fabric": "Opening partial fabric",
                "opening_location_id": location_id,
            }),
        )
        .await;
    assert_eq!(partial.status(), 422);
}
