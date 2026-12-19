//! Stock on hand without a purchase order: written as rows, for lanes that run before
//! purchasing exists. Use `purchasing::receive` to test receiving itself.

use super::purchasing::receive;
use super::skus::set_retail_price;
use super::transfers::complete_transfer;
use crate::support::Client;
use crate::support::TestApp;
use crate::support::row;
use serde_json::Value;
use uuid::Uuid;

/// Puts `quantity` of a SKU on the default bin of a location, at this unit cost.
/// `location_stock` holds the total and the cost, `bin_stock` the same quantity per bin.
pub fn put_on_hand(
    app: &TestApp,
    sku_id: &str,
    location_name: &str,
    quantity: &str,
    unit_cost_zar: &str,
) {
    let row = app.rows(
        "SELECT l.id AS location, b.id AS bin FROM locations l
         JOIN location_bins b ON b.location_id = l.id AND b.is_default AND NOT b.is_archived
         WHERE l.name = $1 AND l.team_id = $2::uuid",
        &[location_name, &app.team_id().to_string()],
    );
    let place = row
        .first()
        .unwrap_or_else(|| panic!("no location {location_name}"));
    let id = |name: &str| place[name].as_str().unwrap();
    let (stock_id, bin_stock_id) = (Uuid::new_v4().to_string(), Uuid::new_v4().to_string());
    app.sql(
        "INSERT INTO location_stock (id, sku_id, location_id, on_hand, unit_cost_zar, created_at, updated_at)
         VALUES ($1::uuid, $2::uuid, $3::uuid, $4::numeric, $5::numeric, now(), now())",
        &[&stock_id, sku_id, id("location"), quantity, unit_cost_zar],
    );
    app.sql(
        "INSERT INTO bin_stock (id, sku_id, bin_id, on_hand, created_at, updated_at)
         VALUES ($1::uuid, $2::uuid, $3::uuid, $4::numeric, now(), now())",
        &[&bin_stock_id, sku_id, id("bin"), quantity],
    );
}

/// On-hand quantity of a SKU at a location as `GET /inventory` shows it. Python's
/// `_inventory_on_hand` and `_location_on_hand`.
pub async fn on_hand(client: &Client, sku_id: &str, location_id: &str) -> f64 {
    let inventory = client.get("/api/v1/inventory").await.expect(200);
    let item = row(&inventory, "sku_id", sku_id);
    row(&item["locations"], "location_id", location_id)["on_hand"]
        .as_f64()
        .unwrap()
}

/// Receives a priced SKU at Kramerville and moves it all to Bedfordview. Returns the SKU
/// and the Bedfordview location ID. `_stocked_sku_at_bedford` of `test_permissions.py`, where
/// the owner moves the stock; `stocked_at_bedfordview` has the warehouse move it.
pub async fn stocked_at_bedford(
    app: &TestApp,
    owner: &Client,
    our_ref: &str,
    quantity: i64,
) -> (String, String) {
    let sku = receive(app, owner, our_ref, quantity, "Kramerville").await;
    let sku_id = sku["id"].as_str().unwrap().to_owned();
    set_retail_price(owner, &sku_id, "1000.00").await;
    let kramerville = app.location_id(owner, "Kramerville").await;
    let bedford = app.location_id(owner, "Bedfordview").await;
    complete_transfer(owner, &kramerville, &bedford, &sku_id, quantity).await;
    (sku_id, bedford)
}

/// Adds `quantity` at `unit_cost_zar` to one bin of a location, the default bin for `None`,
/// and moves the location's average cost, in one committed step. Python's tests call
/// `StockMovementService.apply_incoming_qty` for this: a delivery between two requests.
pub fn add_receipt(
    app: &TestApp,
    sku_id: &str,
    location_id: &str,
    bin_id: Option<&str>,
    quantity: &str,
    unit_cost_zar: &str,
) {
    let bin = match bin_id {
        Some(bin) => bin.to_owned(),
        None => default_bin(app, location_id),
    };
    let ids: Vec<String> = (0..3).map(|_| Uuid::new_v4().to_string()).collect();
    app.sql(
        "WITH old AS (
             SELECT on_hand, unit_cost_zar AS cost FROM location_stock
             WHERE sku_id = $1::uuid AND location_id = $2::uuid
         ), cost AS (
             SELECT (SELECT cost FROM old) AS old,
                    COALESCE((SELECT (on_hand * cost + $4::numeric * $5::numeric) / (on_hand + $4::numeric)
                              FROM old WHERE on_hand > 0), $5::numeric) AS new
         ), bin AS (
             INSERT INTO bin_stock (id, sku_id, bin_id, on_hand, created_at, updated_at)
             VALUES ($6::uuid, $1::uuid, $3::uuid, $4::numeric, now(), now())
             ON CONFLICT (team_id, sku_id, bin_id)
             DO UPDATE SET on_hand = bin_stock.on_hand + excluded.on_hand, updated_at = now()
         ), audit AS (
             INSERT INTO unit_cost_audit (id, sku_id, location_id, old_cost_zar, new_cost_zar, changed_by_user_id, source, note)
             SELECT $7::uuid, $1::uuid, $2::uuid, cost.old, cost.new, $9::uuid, 'receive', 'Synthetic receipt' FROM cost
         )
         INSERT INTO location_stock (id, sku_id, location_id, on_hand, unit_cost_zar, created_at, updated_at)
         SELECT $8::uuid, $1::uuid, $2::uuid, $4::numeric, cost.new, now(), now() FROM cost
         ON CONFLICT (team_id, sku_id, location_id)
         DO UPDATE SET on_hand = location_stock.on_hand + excluded.on_hand,
                       unit_cost_zar = excluded.unit_cost_zar, updated_at = now()",
        &[
            sku_id,
            location_id,
            &bin,
            quantity,
            unit_cost_zar,
            &ids[0],
            &ids[1],
            &ids[2],
            &super::rows::owner_id(app),
        ],
    );
}

/// The ID of a location's active default bin.
pub fn default_bin(app: &TestApp, location_id: &str) -> String {
    let bin = app.value(
        "SELECT to_jsonb(id) AS value FROM location_bins
         WHERE location_id = $1::uuid AND is_default AND NOT is_archived",
        &[location_id],
    );
    bin.as_str().unwrap().to_owned()
}

/// The stored average cost of a SKU at a location: text with four decimals, or `null`.
pub fn average_cost(app: &TestApp, sku_id: &str, location_id: &str) -> Value {
    app.value(
        "SELECT to_jsonb(unit_cost_zar::text) AS value FROM location_stock
         WHERE sku_id = $1::uuid AND location_id = $2::uuid",
        &[sku_id, location_id],
    )
}

/// A SKU's row in `GET /inventory`.
pub async fn inventory_row(client: &Client, sku_id: &str) -> Value {
    let inventory = client.get("/api/v1/inventory").await.expect(200);
    row(&inventory, "sku_id", sku_id).clone()
}

/// A SKU's stock at one location in `GET /inventory`. Python's `_inventory_location`.
pub async fn inventory_location(client: &Client, sku_id: &str, location_id: &str) -> Value {
    let item = inventory_row(client, sku_id).await;
    row(&item["locations"], "location_id", location_id).clone()
}

/// How much of a SKU `GET /inventory` shows at a location. Python's `_location_on_hand`.
pub async fn on_hand_at(client: &Client, sku_id: &str, location_id: &str) -> Option<f64> {
    inventory_location(client, sku_id, location_id).await["on_hand"].as_f64()
}

/// Python's `_on_hand_or_zero`: what the inventory list shows at a location. Quantities are
/// JSON numbers with a fraction (`2.0`), so compare them as `f64`.
pub async fn on_hand_or_zero(client: &Client, sku_id: &str, location_id: &str) -> f64 {
    let inventory = client.get("/api/v1/inventory").await.expect(200);
    let found = |list: &Value, field: &str, wanted: &str| {
        let rows = list.as_array().unwrap();
        rows.iter().find(|row| row[field] == wanted).cloned()
    };
    found(&inventory, "sku_id", sku_id)
        .and_then(|item| found(&item["locations"], "location_id", location_id))
        .map_or(0.0, |place| place["on_hand"].as_f64().unwrap())
}

/// Python's `_stocked_sku_at_bedford`: received at Kramerville, priced at R1000 and moved to
/// Bedfordview by the warehouse. Returns the SKU's and the location's ID.
pub async fn stocked_at_bedfordview(
    app: &TestApp,
    owner: &Client,
    our_ref: &str,
    quantity: i64,
) -> (String, String) {
    let item = receive(app, owner, our_ref, quantity, "Kramerville").await;
    let sku_id = item["id"].as_str().unwrap().to_owned();
    set_retail_price(owner, &sku_id, "1000.00").await;
    let kramerville = app.location_id(owner, "Kramerville").await;
    let bedfordview = app.location_id(owner, "Bedfordview").await;
    let warehouse = app.sign_in("warehouse@example.com").await;
    complete_transfer(&warehouse, &kramerville, &bedfordview, &sku_id, quantity).await;
    (sku_id, bedfordview)
}
