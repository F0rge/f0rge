//! A purchase order step by step, for tests that look at what happens between the steps.
//! `purchasing::receive` and `purchasing::landed_order` do several at once.

use actix_web::http::Method;
use serde_json::{Value, json};

use super::{
    ledger::{id_of, post_empty},
    purchasing::{LANDING_FILES, MINIMAL_PDF},
};
use crate::support::{Client, Response, TestApp};

pub const ORDERS: &str = "/api/v1/purchase-orders";

/// Where an order lives, for the order as the API returned it.
#[track_caller]
pub fn order_path(order: &Value) -> String {
    format!("{ORDERS}/{}", id_of(order))
}

/// A line for this SKU, as the API returned it.
pub fn order_line(sku: &Value, quantity: i64, factory_unit_amount: &str) -> Value {
    json!({"sku_id": sku["id"], "qty": quantity, "factory_unit_amount": factory_unit_amount})
}

/// A line the factory named and nobody has given a SKU yet.
pub fn loose_line(description: &str, quantity: i64, factory_unit_amount: &str) -> Value {
    json!({"description": description, "qty": quantity, "factory_unit_amount": factory_unit_amount})
}

/// Python's `_po`: the created order.
pub async fn raise_order(client: &Client, supplier_id: &str, lines: Value) -> Value {
    let body = json!({"supplier_id": supplier_id, "lines": lines});
    client.post(ORDERS, body).await.expect(201)
}

/// Puts an open order on the water.
pub async fn ship_order(client: &Client, order: &Value) -> Value {
    let path = format!("{}/on-water", order_path(order));
    post_empty(client, &path).await.expect(200)
}

/// The landing form with each bill as (invoice number, amount, currency).
pub fn landing_form<'a>(
    fx_to_zar: &'a str,
    factory: [&'a str; 3],
    freight: [&'a str; 3],
    clearance: [&'a str; 3],
) -> [(&'a str, &'a str); 10] {
    [
        ("fx_to_zar", fx_to_zar),
        ("factory_invoice_number", factory[0]),
        ("factory_amount", factory[1]),
        ("factory_currency", factory[2]),
        ("freight_invoice_number", freight[0]),
        ("freight_amount", freight[1]),
        ("freight_currency", freight[2]),
        ("clearance_invoice_number", clearance[0]),
        ("clearance_amount", clearance[1]),
        ("clearance_currency", clearance[2]),
    ]
}

/// Sends the landing form with three small PDFs. The caller checks the answer.
pub async fn land_order(client: &Client, order: &Value, form: &[(&str, &str)]) -> Response {
    let request = client.request(Method::POST, &format!("{}/land", order_path(order)));
    request.multipart(form, &LANDING_FILES).send().await
}

/// Receives an order at a location. The caller checks the answer.
pub async fn receive_order(client: &Client, order: &Value, location_id: &str) -> Response {
    let body = json!({"purchase_order_id": order["id"], "location_id": location_id});
    client.post("/api/v1/receive", body).await
}

/// Files a supplier's proforma. The caller checks the answer.
pub async fn file_proforma(client: &Client, form: &[(&str, &str)]) -> Response {
    let file = [("file", "invoice.pdf", "application/pdf", MINIMAL_PDF)];
    let request = client.request(Method::POST, "/api/v1/proformas");
    request.multipart(form, &file).send().await
}

/// Stage a marker in the writer's transaction. Only its response reads can still see the
/// marked row. The unrestricted test connection can verify effects after a failed reload.
pub fn hide_after_commit(
    app: &TestApp,
    read_table: &str,
    write_table: &str,
    id: &str,
    matching: &str,
) {
    app.sql(
        "CREATE TABLE fixture_writes (id uuid PRIMARY KEY, writer xid8 NOT NULL)",
        &[],
    );
    app.sql("GRANT SELECT ON fixture_writes TO PUBLIC", &[]);
    app.sql(
        &format!(
            "CREATE FUNCTION fixture_mark_write() RETURNS trigger LANGUAGE plpgsql
             SECURITY DEFINER SET search_path = pg_catalog, public AS $$
             BEGIN
                 IF {matching} THEN
                     INSERT INTO public.fixture_writes VALUES (NEW.{id}, pg_current_xact_id())
                         ON CONFLICT (id) DO UPDATE SET writer = excluded.writer;
                 END IF;
                 RETURN NEW;
             END;
             $$"
        ),
        &[],
    );
    app.sql(
        &format!(
            "CREATE TRIGGER fixture_mark_write AFTER INSERT OR UPDATE ON {write_table}
                  FOR EACH ROW EXECUTE FUNCTION fixture_mark_write()"
        ),
        &[],
    );
    app.sql(
        &format!(
            "CREATE POLICY fixture_hide_after_commit ON {read_table} AS RESTRICTIVE FOR SELECT
             USING (NOT EXISTS (SELECT 1 FROM fixture_writes m WHERE m.id = {read_table}.id
               AND m.writer IS DISTINCT FROM pg_current_xact_id_if_assigned()))"
        ),
        &[],
    );
}
