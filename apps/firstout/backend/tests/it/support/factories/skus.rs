use serde_json::{Value, json};

use crate::support::Client;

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
