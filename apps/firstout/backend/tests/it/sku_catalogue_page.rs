//! Catalogue SKU pagination stays backward compatible and carries unit cost.

use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{
        catalogue::ensure_category,
        purchasing::create_supplier,
        skus::{id, sku, sku_path},
        values::{dec, decimal},
    },
    row,
};

async fn app_with_categories() -> TestApp {
    let app = TestApp::new().await;
    ensure_category(&app, "Sofas");
    ensure_category(&app, "Dining");
    app
}

async fn create(owner: &Client, our_ref: &str, category: &str) -> Value {
    sku(our_ref).with("category", category).create(owner).await
}

fn refs(rows: &Value) -> Vec<&str> {
    let rows = rows
        .as_array()
        .unwrap_or_else(|| panic!("not a list: {rows}"));
    rows.iter()
        .map(|row| row["our_ref"].as_str().unwrap())
        .collect()
}

#[actix_web::test]
async fn test_sku_list_without_limit_stays_an_array() {
    let app = app_with_categories().await;
    let owner = app.owner().await;
    create(&owner, "PAGE-A", "Sofas").await;
    create(&owner, "PAGE-B", "Dining").await;
    let listed = owner.get("/api/v1/skus").await.expect(200);
    assert!(refs(&listed).contains(&"PAGE-A"));
    assert!(refs(&listed).contains(&"PAGE-B"));

    let searched = owner.get("/api/v1/skus?q=PAGE-A-BAR").await.json();
    assert_eq!(refs(&searched), ["PAGE-A"]);

    let underscored = owner.get("/api/v1/skus?q=PAGE_A").await;
    assert_eq!(underscored.json(), json!([]));
}

#[actix_web::test]
async fn test_sku_categories_use_full_unicode_casefold_order() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    for (our_ref, name) in [("FOLD-1", "Strassey"), ("FOLD-2", "Straße")] {
        ensure_category(&app, name);
        create(&owner, our_ref, name).await;
    }
    let page = owner.get("/api/v1/skus?limit=10").await.expect(200);
    assert_eq!(page["categories"], json!(["Straße", "Strassey"]));
}

#[actix_web::test]
async fn test_sku_page_and_unit_costs_share_filters() {
    let app = app_with_categories().await;
    let owner = app.owner().await;
    let location_id = app.location_id(&owner, "Kramerville").await;
    let created = sku("COST-1")
        .with("name", "Costed sofa")
        .with("category", "Sofas")
        .with("opening_location_id", location_id)
        .with("opening_qty", 2)
        .with("opening_unit_cost_zar", "10.50")
        .create(&owner)
        .await;
    create(&owner, "COST-2", "Dining").await;

    let page = owner.get("/api/v1/skus?limit=10&offset=0&q=COST-&category=sofas");
    let page = page.await.expect(200);
    assert_eq!(page["total"], 1);
    assert_eq!(refs(&page["items"]), ["COST-1"]);
    let categories = page["categories"].as_array().unwrap();
    assert!(categories.contains(&json!("Sofas")));
    assert!(categories.contains(&json!("Dining")));

    let costs = owner.get("/api/v1/skus/unit-costs?limit=10&q=COST-&category=Sofas");
    let costs = costs.await.expect(200);
    assert_eq!(costs["total"], 1);
    assert_eq!(costs["items"][0]["sku_id"], created["id"]);
    assert_eq!(decimal(&costs["items"][0]["unit_cost_zar"]), dec("10.50"));

    let inventory = owner.get("/api/v1/inventory").await.json();
    let stocked = row(&inventory, "sku_id", id(&created));
    assert_eq!(decimal(&stocked["unit_cost_zar"]), dec("10.50"));

    let too_big = owner.get("/api/v1/skus?limit=101").await;
    assert_eq!(too_big.status(), 422);
}

#[actix_web::test]
async fn test_unit_costs_hidden_without_permission() {
    let app = app_with_categories().await;
    let owner = app.owner().await;
    let supplier_id = create_supplier(&owner, "Hidden cost supplier").await;
    let location_id = app.location_id(&owner, "Kramerville").await;
    let created = sku("HIDDEN-COST")
        .with("category", "Sofas")
        .with("opening_location_id", location_id)
        .with("opening_qty", 1)
        .with("opening_unit_cost_zar", "4.00")
        .create(&owner)
        .await;
    let assign = json!({"preferred_supplier_id": supplier_id});
    owner.patch(&sku_path(&created), assign).await.expect(200);

    let warehouse = app.sign_in("warehouse@example.com").await;
    let costs = warehouse
        .get(&format!(
            "/api/v1/skus/unit-costs?q=HIDDEN-COST&preferred_supplier_id={supplier_id}"
        ))
        .await
        .expect(200);
    assert_eq!(costs["total"], 1);
    assert_eq!(costs["items"][0].get("unit_cost_zar"), Some(&Value::Null));
}
