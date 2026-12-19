//! Baskets that reserve stock, and selling from one: Python's helpers in
//! `test_till_reservations.py`, `test_held_sale_reservations.py` and `test_till_any_location.py`.
//! `till` has the basket itself.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{
    skus::opening_sku,
    till::{BASKET, SALES, basket, fill_basket, line},
    values::text,
};
use crate::support::{Client, Response, TestApp};

/// The second cashier of Python's `_second_user`: `app.staff(CASHIER, "till")`.
pub const CASHIER: &str = "till-po@example.com";

/// Python's `_put`: the body that replaces a basket's lines, as a new operation.
pub fn basket_body(basket: &Value, lines: &[Value]) -> Value {
    json!({
        "version": basket["version"],
        "operation_id": Uuid::new_v4(),
        "linked_pick_ids": {},
        "lines": lines,
    })
}

/// Sends a body to a basket. The caller checks the answer; `fill_basket` expects a 200.
pub async fn put_basket(client: &Client, basket: &Value, body: Value) -> Response {
    let path = format!("{BASKET}/{}", text(&basket["id"]));
    client.put(&path, body).await
}

/// Python's `_stocked(..., qty)`: this many on hand at R40, sold at R100. Returns the ID.
pub async fn stocked_with(
    client: &Client,
    our_ref: &str,
    location_id: &str,
    quantity: i64,
) -> String {
    let sku = opening_sku(
        client,
        our_ref,
        location_id,
        quantity,
        "40.00",
        Some("100.00"),
    );
    text(&sku.await["id"]).to_owned()
}

/// Python's `_reservations`: what a basket, held sale or invoice reserves, by SKU.
pub fn reservations(app: &TestApp, holder_id: &str) -> BTreeMap<String, i64> {
    let rows = app.rows(
        "SELECT sku_id, qty FROM stock_reservations WHERE holder_id = $1::uuid",
        &[holder_id],
    );
    rows.iter()
        .map(|row| {
            (
                text(&row["sku_id"]).to_owned(),
                row["qty"].as_i64().unwrap(),
            )
        })
        .collect()
}

/// What `reservations` should give.
pub fn reserved<const N: usize>(lines: [(&str, i64); N]) -> BTreeMap<String, i64> {
    lines
        .map(|(sku_id, quantity)| (sku_id.to_owned(), quantity))
        .into()
}

/// Python's `_lapse`: a basket or held sale and its reservations expired five minutes ago.
/// `table` is `till_baskets` or `held_sales`.
pub fn lapse(app: &TestApp, table: &str, id: &str) {
    let changed = app.sql(
        &format!(
            "WITH freed AS (
                 UPDATE stock_reservations SET expires_at = now() - interval '5 minutes' WHERE holder_id = $1::uuid
             )
             UPDATE {table} SET expires_at = now() - interval '5 minutes' WHERE id = $1::uuid"
        ),
        &[id],
    );
    assert_eq!(changed, 1, "no row {id} in {table}");
}

/// The instant a JSON field names.
#[track_caller]
pub fn instant(value: &Value) -> DateTime<Utc> {
    text(value)
        .parse()
        .unwrap_or_else(|cause| panic!("{cause}: {value}"))
}

/// Python's `_sell`: fills the caller's basket with one SKU and completes it for cash. The
/// caller checks the answer.
pub async fn sell_from_basket(
    client: &Client,
    location_id: &str,
    sku_id: &str,
    quantity: i64,
) -> Response {
    let open = basket(client, location_id).await;
    let filled = fill_basket(client, &open, &[line(sku_id, quantity, "0")], &[]).await;
    let body = json!({
        "location_id": location_id,
        "lines": [{"sku_id": sku_id, "qty": quantity}],
        "tender": "cash",
        "basket_id": filled["id"],
        "basket_version": filled["version"],
    });
    client.post(SALES, body).await
}

/// Python's `_return_payload` for the first line of a till sale: one unit, damaged.
pub fn return_of(sale: &Value, location_id: &str, disposition: &str) -> Value {
    json!({
        "invoice_id": sale["invoice_id"],
        "location_id": location_id,
        "reason": "damaged",
        "disposition": disposition,
        "lines": [{"invoice_line_id": sale["lines"][0]["id"], "qty": 1}],
    })
}
