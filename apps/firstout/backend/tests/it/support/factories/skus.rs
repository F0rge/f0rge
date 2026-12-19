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

    pub async fn create(self, client: &Client) -> Value {
        client.post("/api/v1/skus", self.0).await.expect(201)
    }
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
