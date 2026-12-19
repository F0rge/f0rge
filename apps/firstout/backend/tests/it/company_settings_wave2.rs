//! Settings caps and wholesale pricing.

use actix_web::http::Method;
use serde_json::{Value, json};

use crate::support::{
    Client, Response, TestApp,
    factories::{
        purchasing::{LANDING_FILES, create_supplier, receive},
        skus::sku,
        transfers::complete_transfer,
    },
};

const ORDERS: &str = "/api/v1/purchase-orders";

async fn cap(owner: &Client, field: &str, value: &str) {
    owner
        .patch("/api/v1/settings", json!({field: value}))
        .await
        .expect(200);
}

/// A supplier who invoices in this currency. Returns the ID.
async fn supplier_in(owner: &Client, name: &str, currency: &str) -> String {
    let body = json!({"name": name, "default_currency": currency});
    let supplier = owner.post("/api/v1/suppliers", body).await.expect(201);
    supplier["id"].as_str().unwrap().to_owned()
}

/// Orders one of a SKU at this factory price.
async fn order(client: &Client, supplier_id: &str, sku: &Value, price: &str) -> Value {
    let body = json!({
        "supplier_id": supplier_id,
        "lines": [{"sku_id": sku["id"], "qty": 1, "factory_unit_amount": price}],
    });
    client.post(ORDERS, body).await.expect(201)
}

async fn on_water(client: &Client, order: &Value) -> Response {
    let path = format!("{ORDERS}/{}/on-water", order["id"].as_str().unwrap());
    client.request(Method::POST, &path).send().await
}

async fn land(client: &Client, order: &Value, suffix: &str, fx: &str, amount: &str) -> Response {
    let [factory, freight, clearance] =
        ["FAC", "FRE", "CLR"].map(|prefix| format!("{prefix}-{suffix}"));
    let path = format!("{ORDERS}/{}/land", order["id"].as_str().unwrap());
    let fields = [
        ("fx_to_zar", fx),
        ("factory_invoice_number", factory.as_str()),
        ("factory_amount", amount),
        ("factory_currency", "USD"),
        ("freight_invoice_number", &freight),
        ("freight_amount", "1.00"),
        ("freight_currency", "ZAR"),
        ("clearance_invoice_number", &clearance),
        ("clearance_amount", "1.00"),
        ("clearance_currency", "ZAR"),
    ];
    let form = client.request(Method::POST, &path);
    form.multipart(&fields, &LANDING_FILES).send().await
}

#[actix_web::test]
async fn test_till_discount_cap_409_without_manage() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    cap(&owner, "max_till_discount_percent", "10.00").await;
    let item = receive(&app, &owner, "CAP-TILL", 2, "Kramerville").await;
    let sku_id = item["id"].as_str().unwrap();
    owner
        .patch(
            &format!("/api/v1/skus/{sku_id}"),
            json!({"retail_ex_vat": "1000.00", "wholesale_ex_vat": "800.00"}),
        )
        .await
        .expect(200);
    let kramerville = app.location_id(&owner, "Kramerville").await;
    let bedford = app.location_id(&owner, "Bedfordview").await;
    complete_transfer(&owner, &kramerville, &bedford, sku_id, 2).await;

    let till = app.staff("till-po@example.com", "till").await;
    let sale = json!({
        "location_id": bedford,
        "lines": [{"sku_id": sku_id, "qty": 1, "discount_percent": "15"}],
        "tender": "cash",
    });
    let blocked = till.post("/api/v1/till/sales", sale.clone()).await;
    assert_eq!(blocked.status(), 409, "{}", blocked.text());
    let allowed = owner.post("/api/v1/till/sales", sale).await;
    assert_eq!(allowed.status(), 201, "{}", allowed.text());
}

#[actix_web::test]
async fn test_po_threshold_pending_approval_for_buyer() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    cap(&owner, "po_approval_threshold_zar", "100.00").await;
    let supplier = create_supplier(&owner, "Cap Supplier").await;
    let item = sku("CAP-PO").create(&owner).await;
    let buyer = app.staff("buyer-po@example.com", "buyer").await;

    let pending = order(&buyer, &supplier, &item, "500.00").await;
    assert_eq!(pending["status"], "pending_approval");
    let allowed = order(&owner, &supplier, &item, "500.00").await;
    assert_eq!(allowed["status"], "open");
}

#[actix_web::test]
async fn test_po_threshold_converts_factory_currency_to_zar() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    cap(&owner, "po_approval_threshold_zar", "1000.00").await;
    let in_dollars = supplier_in(&owner, "USD Cap Supplier", "USD").await;
    let dollar_item = sku("CAP-USD").create(&owner).await;
    let in_rand = supplier_in(&owner, "ZAR Cap Supplier", "ZAR").await;
    let rand_item = sku("CAP-ZAR").create(&owner).await;
    let buyer = app.staff("buyer-po@example.com", "buyer").await;

    // 80 USD looks under 1000 if compared raw; no prior FX → pending approval.
    let no_rate = order(&buyer, &in_dollars, &dollar_item, "80.00").await;
    assert_eq!(no_rate["status"], "pending_approval");
    order(&buyer, &in_rand, &rand_item, "80.00").await;

    let seed = order(&owner, &in_dollars, &dollar_item, "10.00").await;
    on_water(&owner, &seed).await.expect(200);
    land(&owner, &seed, "CAP", "18.00", "10.00")
        .await
        .expect(200);

    // 50 USD * 18 = 900 ZAR, under 1000.
    order(&buyer, &in_dollars, &dollar_item, "50.00").await;
    // 80 USD * 18 = 1440 ZAR, over 1000.
    let over = order(&buyer, &in_dollars, &dollar_item, "80.00").await;
    assert_eq!(over["status"], "pending_approval");
    assert_eq!(on_water(&buyer, &over).await.status(), 409);
}

#[actix_web::test]
async fn test_po_threshold_rechecks_land_fx() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    cap(&owner, "po_approval_threshold_zar", "1000.00").await;
    let supplier = supplier_in(&owner, "USD Land Cap Supplier", "USD").await;
    let item = sku("CAP-LAND-USD").create(&owner).await;
    let seed = order(&owner, &supplier, &item, "10.00").await;
    on_water(&owner, &seed).await.expect(200);
    land(&owner, &seed, "SEED", "18.00", "10.00")
        .await
        .expect(200);

    let buyer = app.staff("buyer-po@example.com", "buyer").await;
    let created = order(&buyer, &supplier, &item, "50.00").await;
    let afloat = on_water(&buyer, &created).await;
    assert_eq!(afloat.status(), 200, "{}", afloat.text());

    // 50 USD * 25 = 1250 ZAR: the landing rate takes it over the threshold.
    let blocked = land(&buyer, &created, "LAND", "25.00", "50.00").await;
    assert_eq!(blocked.status(), 409, "{}", blocked.text());
    let allowed = land(&owner, &created, "LAND", "25.00", "50.00").await;
    assert_eq!(allowed.status(), 200, "{}", allowed.text());
}
