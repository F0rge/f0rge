//! Ops availability includes operational holds before commerce reads it.

use chrono::NaiveDateTime;
use serde_json::json;

use crate::support::{
    TestApp,
    factories::{
        ledger::post_empty,
        orders::open_held_order,
        skus::id,
        storefront::{feed, publish, shop},
        values::text,
    },
    row,
};

#[actix_web::test]
async fn test_held_stock_is_counted_once_in_versioned_ops_snapshot() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let shop = shop(&app, false).await;
    let (order, sku_id) = open_held_order(&app, &owner, "OPS-HOLD-746", None).await;
    publish(&app, &sku_id);

    let held = feed(&shop, "").await;
    let product = row(&held["products"], "source_sku_id", &sku_id);
    assert_eq!(product["available_quantity"], 1);
    assert_eq!(product["acknowledged_commitment_ids"], json!([]));
    let revision = text(&product["revision"]);
    assert_eq!(revision.len(), "2026-01-01T00:00:00.000000Z".len());
    NaiveDateTime::parse_from_str(revision, "%Y-%m-%dT%H:%M:%S%.6fZ").unwrap();

    let path = format!("/api/v1/orders/{}/cancel", id(&order));
    post_empty(&owner, &path).await.expect(200);
    let released = feed(&shop, "").await;
    let restored = row(&released["products"], "source_sku_id", &sku_id);
    assert_eq!(restored["available_quantity"], 2);
    assert_eq!(restored["acknowledged_commitment_ids"], json!([]));
}
