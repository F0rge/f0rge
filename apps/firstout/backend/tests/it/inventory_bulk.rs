//! Inventory list loads stock in bulk instead of once per SKU.

use std::{collections::BTreeSet, time::Instant};

use rust_decimal::Decimal;
use serde_json::{Value, json};

use crate::support::{
    TestApp,
    factories::{accounts::decimal, rows::insert_all, stock::default_bin},
    row,
};

const SKU_COUNT: usize = 25;

async fn seed_stock(app: &TestApp) {
    let each = |make: &dyn Fn(usize) -> Value| (0..SKU_COUNT).map(make).collect::<Vec<_>>();
    let skus = insert_all(
        app,
        "skus",
        each(&|index| {
            json!({
                "our_ref": format!("BULK-{index:03}"),
                "our_barcode": format!("BULK-BAR-{index:03}"),
                "name": format!("Bulk sofa {index}"),
                "design": format!("Bulk design {index}"),
                "fabric": "Linen",
                "category": if index % 2 == 0 { "Sofas" } else { "Dining" },
            })
        }),
    );
    insert_all(
        app,
        "sku_stock",
        each(&|index| json!({"sku_id": skus[index], "on_order": index % 3})),
    );
    let owner = app.owner().await;
    for (name, cost) in [("Kramerville", "10.00"), ("Bedfordview", "30.00")] {
        let location = app.location_id(&owner, name).await;
        let bin = default_bin(app, &location);
        insert_all(
            app,
            "location_stock",
            each(
                &|index| json!({"sku_id": skus[index], "location_id": location, "on_hand": 2, "unit_cost_zar": cost}),
            ),
        );
        insert_all(
            app,
            "bin_stock",
            each(&|index| json!({"sku_id": skus[index], "bin_id": bin, "on_hand": 2})),
        );
    }
}

/// Python also times the per-SKU queries this list replaced. That half measures a loop the
/// test writes itself, so only the list is ported.
#[actix_web::test]
async fn test_inventory_list_is_three_stock_queries() {
    let app = TestApp::new().await;
    seed_stock(&app).await;
    let owner = app.owner().await;

    app.take_statements();
    let started = Instant::now();
    let rows = owner.get("/api/v1/inventory").await.expect(200);
    let elapsed = started.elapsed();
    let statements = app.take_statements();

    let bulk = rows
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["our_ref"].as_str().unwrap().starts_with("BULK-"));
    assert_eq!(bulk.count(), SKU_COUNT);
    let sample = row(&rows, "our_ref", "BULK-001");
    assert_eq!(sample["on_hand"].as_f64(), Some(4.0));
    assert_eq!(sample["on_order"].as_f64(), Some(1.0));
    assert_eq!(sample["sellable"], true);
    assert_eq!(decimal(&sample["unit_cost_zar"]), Decimal::from(20));
    let places = sample["locations"].as_array().unwrap();
    let names: BTreeSet<_> = places
        .iter()
        .map(|place| place["location_name"].as_str().unwrap())
        .collect();
    assert_eq!(names, BTreeSet::from(["Kramerville", "Bedfordview"]));
    for place in places {
        let bins = place["bins"].as_array().unwrap();
        assert_eq!(bins.len(), 1);
        assert_eq!(bins[0]["on_hand"].as_f64(), Some(2.0));
    }
    for table in ["sku_stock", "location_stock", "bin_stock"] {
        let hits = statements
            .iter()
            .filter(|sql| sql.to_lowercase().contains(table));
        assert_eq!(hits.count(), 1, "{table}: {statements:#?}");
    }
    assert!(elapsed.as_secs_f64() < 1.0, "{elapsed:?}");
}
