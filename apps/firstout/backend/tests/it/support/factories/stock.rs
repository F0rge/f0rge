//! Stock on hand without a purchase order: written as rows, for lanes that run before
//! purchasing exists. Use `purchasing::receive` to test receiving itself.

use uuid::Uuid;

use super::{purchasing::receive, skus::set_retail_price, transfers::complete_transfer};
use crate::support::{Client, TestApp, row};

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
/// and the Bedfordview location ID. Python's `_stocked_sku_at_bedford`.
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
