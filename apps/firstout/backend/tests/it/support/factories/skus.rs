use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{Client, TestApp};

pub struct NewSku(Value);

/// Python's `_create_sku`: the barcode, name, design and fabric follow from `our_ref`.
pub fn sku(our_ref: &str) -> NewSku {
    NewSku(json!({
        "our_ref": our_ref,
        "our_barcode": format!("{our_ref}-BAR"),
        "name": format!("Item {our_ref}"),
        "design": format!("{our_ref} Design"),
        "fabric": format!("{our_ref} Fabric"),
    }))
}

impl NewSku {
    /// Any field of `SkuCreate`.
    pub fn with(mut self, field: &str, value: impl Into<Value>) -> Self {
        self.0[field] = value.into();
        self
    }

    /// Starts with stock at a location, at R100.00 each.
    pub fn opening(self, location_id: &str, quantity: impl Into<Value>) -> Self {
        self.with("opening_location_id", location_id)
            .with("opening_qty", quantity)
            .with("opening_unit_cost_zar", "100.00")
    }

    pub async fn create(self, client: &Client) -> Value {
        client.post("/api/v1/skus", self.0).await.expect(201)
    }
}

/// Python's `ensure_category`: SKU writes accept only top-level categories that exist.
/// Written as a row; give it the shop section Python looks up in `SHOP_CATEGORIES`, if any.
pub fn ensure_category(app: &TestApp, name: &str, shop_category: Option<&str>) {
    app.sql(
        "INSERT INTO sku_categories (id, team_id, name, shop_category, is_archived, created_at, updated_at)
         SELECT gen_random_uuid(), $1::uuid, $2, nullif($3, ''), false, now(), now()
         WHERE NOT EXISTS (
             SELECT 1 FROM sku_categories
             WHERE team_id = $1::uuid AND parent_id IS NULL AND NOT is_archived AND lower(name) = lower($2)
         )",
        &[&app.team_id().to_string(), name, shop_category.unwrap_or_default()],
    );
}

/// Python's `_set_retail_price`.
pub async fn set_retail_price(client: &Client, sku_id: &str, retail_ex_vat: &str) {
    let body = json!({"retail_ex_vat": retail_ex_vat});
    client
        .patch(&format!("/api/v1/skus/{sku_id}"), body)
        .await
        .expect(200);
}

/// A SKU written as a row, for lanes that run before the catalogue routes exist. The names
/// follow from `our_ref` as in `sku`. Returns the ID.
pub fn insert_sku(app: &TestApp, our_ref: &str) -> Uuid {
    let id = Uuid::new_v4();
    app.sql(
        "INSERT INTO skus (id, our_ref, our_barcode, name, design, fabric, created_at, updated_at)
         VALUES ($1::uuid, $2, $2 || '-BAR', 'Item ' || $2, $2 || ' Design', $2 || ' Fabric', now(), now())",
        &[&id.to_string(), our_ref],
    );
    id
}
