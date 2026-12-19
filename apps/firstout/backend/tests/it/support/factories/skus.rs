pub use super::ledger::id_of as id;
use crate::support::Client;
use crate::support::TestApp;
use serde_json::Value;
use serde_json::json;
use uuid::Uuid;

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

/// Python's `_set_retail_price`. Returns the SKU.
pub async fn set_retail_price(client: &Client, sku_id: &str, retail_ex_vat: &str) -> Value {
    let body = json!({"retail_ex_vat": retail_ex_vat});
    client
        .patch(&format!("/api/v1/skus/{sku_id}"), body)
        .await
        .expect(200)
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

/// Python's `_sku(client, ref, retail_ex_vat=...)`.
pub async fn priced_sku(client: &Client, our_ref: &str, retail_ex_vat: &str) -> Value {
    let created = sku(our_ref).with("name", our_ref).create(client).await;
    set_retail_price(client, created["id"].as_str().unwrap(), retail_ex_vat).await
}

/// Python's `_sku` with opening stock at a location. The price is set afterwards.
pub async fn opening_sku(
    client: &Client,
    our_ref: &str,
    location_id: &str,
    quantity: i64,
    unit_cost_zar: &str,
    retail_ex_vat: Option<&str>,
) -> Value {
    let created = sku(our_ref)
        .with("name", our_ref)
        .with("opening_location_id", location_id)
        .with("opening_qty", quantity)
        .with("opening_unit_cost_zar", unit_cost_zar)
        .create(client)
        .await;
    match retail_ex_vat {
        Some(price) => set_retail_price(client, created["id"].as_str().unwrap(), price).await,
        None => created,
    }
}

/// Python's `_put_bom`: replaces the components of a kit.
pub async fn put_bom(client: &Client, parent_id: &str, components: &[(&str, i64)]) {
    let lines: Vec<Value> = components
        .iter()
        .map(|(sku_id, quantity)| json!({"component_sku_id": sku_id, "qty": quantity}))
        .collect();
    client
        .put(
            &format!("/api/v1/skus/{parent_id}/bom"),
            json!({"lines": lines}),
        )
        .await
        .expect(200);
}

/// The IDs of a dining set sold at R5000: one table (cost 800) and four chairs (cost 100).
pub struct Kit {
    pub parent: String,
    pub table: String,
    pub chairs: String,
}

/// Python's `_kit` with both components in stock: `table` and `chairs` are (location, quantity).
pub async fn stocked_kit(
    client: &Client,
    prefix: &str,
    table: (&str, i64),
    chairs: (&str, i64),
) -> Kit {
    let id = |sku: Value| sku["id"].as_str().unwrap().to_owned();
    let table_ref = format!("{prefix}-TABLE");
    let chair_ref = format!("{prefix}-CHAIR");
    let table = id(opening_sku(client, &table_ref, table.0, table.1, "800.00", None).await);
    let chairs = id(opening_sku(client, &chair_ref, chairs.0, chairs.1, "100.00", None).await);
    let parent = id(priced_sku(client, &format!("{prefix}-SET"), "5000.00").await);
    put_bom(client, &parent, &[(&table, 1), (&chairs, 4)]).await;
    Kit {
        parent,
        table,
        chairs,
    }
}

/// Sets a SKU's selling rule on its row, as the Python tests do through the ORM.
pub fn set_sell_rule(app: &TestApp, sku_id: &str, multiple: i64, minimum: i64) {
    let changed = app.sql(
        "UPDATE skus SET sell_multiple = $2::int, min_sell_qty = $3::int WHERE id = $1::uuid",
        &[sku_id, &multiple.to_string(), &minimum.to_string()],
    );
    assert_eq!(changed, 1, "no SKU {sku_id}");
}

/// `/api/v1/skus/{id}` of a SKU.
#[track_caller]
pub fn sku_path(sku: &Value) -> String {
    format!("/api/v1/skus/{}", id(sku))
}

/// Archives a SKU by its row, for tests of what an archived SKU still may do.
pub fn archive_row(app: &TestApp, sku: &Value) {
    let changed = app.sql(
        "UPDATE skus SET is_archived = true, archived_at = now() AT TIME ZONE 'UTC' WHERE id = $1::uuid",
        &[id(sku)],
    );
    assert_eq!(changed, 1);
}
