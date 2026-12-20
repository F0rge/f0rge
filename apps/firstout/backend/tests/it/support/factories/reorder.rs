//! SKUs that run low, and the reorder list.

use serde_json::{Value, json};

use super::{ledger::list, skus::sku};
use crate::support::{Client, TestApp};

/// Python's `_sku_with_opening`: this many at Kramerville at R100.00, then the minimum and
/// the preferred supplier. Returns the SKU.
pub async fn low_sku(
    app: &TestApp,
    owner: &Client,
    our_ref: &str,
    opening: i64,
    reorder_min: Option<i64>,
    preferred_supplier_id: Option<&str>,
) -> Value {
    let location_id = app.location_id(owner, "Kramerville").await;
    let created = sku(our_ref)
        .opening(&location_id, opening)
        .create(owner)
        .await;
    let mut changes = json!({});
    if let Some(minimum) = reorder_min {
        changes["reorder_min"] = json!(minimum);
    }
    if let Some(supplier) = preferred_supplier_id {
        changes["preferred_supplier_id"] = json!(supplier);
    }
    if changes == json!({}) {
        return created;
    }
    let path = format!("/api/v1/skus/{}", created["id"].as_str().unwrap());
    owner.patch(&path, changes).await.expect(200)
}

/// Python's `_reorder_item`: the SKU's row on the reorder list, if it is there.
pub async fn reorder_item(client: &Client, sku_id: &str) -> Option<Value> {
    let rows = client.get("/api/v1/reorder").await.expect(200);
    let found = list(&rows).iter().find(|row| row["sku_id"] == sku_id);
    found.cloned()
}
