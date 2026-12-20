//! Python's purchase-order helpers, `_create_supplier` to `_receive_qty_at_location`.

use actix_web::http::Method;
use serde_json::{Value, json};

use super::skus::sku;
use crate::support::{Client, TestApp};

/// Python's `MINIMAL_PDF`: the smallest file every PDF check accepts.
pub const MINIMAL_PDF: &[u8] = include_bytes!("../../fixtures/minimal.pdf");

pub async fn create_supplier(client: &Client, name: &str) -> String {
    let supplier = client
        .post("/api/v1/suppliers", json!({"name": name}))
        .await
        .expect(201);
    supplier["id"].as_str().unwrap().to_owned()
}

/// The form fields Python's tests land an order with.
pub const LANDING: [(&str, &str); 10] = [
    ("fx_to_zar", "18.50"),
    ("factory_invoice_number", "F"),
    ("factory_amount", "500.00"),
    ("factory_currency", "USD"),
    ("freight_invoice_number", "FR"),
    ("freight_amount", "100.00"),
    ("freight_currency", "ZAR"),
    ("clearance_invoice_number", "CL"),
    ("clearance_amount", "50.00"),
    ("clearance_currency", "USD"),
];

pub const LANDING_FILES: [(&str, &str, &str, &[u8]); 3] = [
    ("factory_file", "f.pdf", "application/pdf", MINIMAL_PDF),
    ("freight_file", "fr.pdf", "application/pdf", MINIMAL_PDF),
    ("clearance_file", "c.pdf", "application/pdf", MINIMAL_PDF),
];

/// Orders a new SKU, ships and lands it, and receives it at a location as a warehouse
/// colleague. Returns the SKU. Python's `_receive_qty_at_location`.
pub async fn receive(
    app: &TestApp,
    owner: &Client,
    our_ref: &str,
    quantity: i64,
    location_name: &str,
) -> Value {
    let supplier_id = create_supplier(owner, &format!("Supplier {our_ref}")).await;
    let item = sku(our_ref).create(owner).await;
    let order = owner
        .post(
            "/api/v1/purchase-orders",
            json!({
                "supplier_id": supplier_id,
                "lines": [{"sku_id": item["id"], "qty": quantity, "factory_unit_amount": "100.00"}],
            }),
        )
        .await
        .expect(201);
    let order_path = format!("/api/v1/purchase-orders/{}", order["id"].as_str().unwrap());
    owner
        .post(&format!("{order_path}/on-water"), Value::Null)
        .await
        .expect(200);
    let landing = owner
        .request(Method::POST, &format!("{order_path}/land"))
        .multipart(&LANDING, &LANDING_FILES);
    landing.send().await.expect(200);
    let location_id = app.location_id(owner, location_name).await;
    let warehouse = app.staff("warehouse-po@example.com", "warehouse").await;
    let receipt = json!({"purchase_order_id": order["id"], "location_id": location_id});
    warehouse.post("/api/v1/receive", receipt).await.expect(200);
    item
}

/// Orders `quantity` of a SKU at this factory price, ships it and lands it with the given
/// form. Returns the order's ID.
pub async fn landed_order(
    client: &Client,
    supplier_id: &str,
    sku_id: &str,
    quantity: i64,
    factory_unit_amount: &str,
    landing: &[(&str, &str)],
) -> String {
    let line =
        json!({"sku_id": sku_id, "qty": quantity, "factory_unit_amount": factory_unit_amount});
    let order = client
        .post(
            "/api/v1/purchase-orders",
            json!({"supplier_id": supplier_id, "lines": [line]}),
        )
        .await
        .expect(201);
    let id = order["id"].as_str().unwrap().to_owned();
    let path = format!("/api/v1/purchase-orders/{id}");
    client
        .post(&format!("{path}/on-water"), Value::Null)
        .await
        .expect(200);
    client
        .request(Method::POST, &format!("{path}/land"))
        .multipart(landing, &LANDING_FILES)
        .send()
        .await
        .expect(200);
    id
}
