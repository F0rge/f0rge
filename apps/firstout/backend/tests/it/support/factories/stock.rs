//! Stock on hand without a purchase order: written as rows, for lanes that run before
//! purchasing exists. Use `purchasing::receive` to test receiving itself.

use uuid::Uuid;

use crate::support::TestApp;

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
