//! S10 search, home, settings, and unit cost audit tests.

use actix_web::http::Method;
use rust_decimal::Decimal;
use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{
        customers::create_customer,
        invoices::create_invoice,
        ledger::list,
        purchase_orders::{land_order, landing_form, order_line, raise_order, ship_order},
        purchasing::create_supplier,
        skus::sku,
        values::{dec, decimal, text},
    },
    pdf, row,
};

async fn order_on_water(client: &Client, supplier: &str, item: &Value, quantity: i64) -> Value {
    let supplier_id = create_supplier(client, supplier).await;
    let lines = json!([order_line(item, quantity, "1000.00")]);
    let order = raise_order(client, &supplier_id, lines).await;
    ship_order(client, &order).await
}

#[actix_web::test]
async fn test_search_finds_sku_barcode_po_and_invoice() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let item = sku("S10-REF")
        .with("our_barcode", "S10-BARCODE-001")
        .create(&owner)
        .await;
    let order = order_on_water(&owner, "S10 Supplier", &item, 2).await;
    let customer_id = create_customer(&owner, "S10 Customer").await;
    let invoice = create_invoice(&owner, &customer_id, "2026-09-01", "100.00", "Chair").await;

    for (term, hits, field) in [
        ("S10-BARCODE-001", "skus", "our_barcode"),
        (text(&order["po_number"]), "purchase_orders", "po_number"),
        (
            text(&invoice["invoice_number"]),
            "invoices",
            "invoice_number",
        ),
    ] {
        let search = owner.request(Method::GET, "/api/v1/search");
        let found = search.query(&[("q", term)]).send().await.expect(200);
        row(&found[hits], field, term);
    }
}

#[actix_web::test]
async fn test_home_on_order_differs_from_on_hand_when_on_water() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let item = sku("HOME-REF").create(&owner).await;
    order_on_water(&owner, "Home Supplier", &item, 3).await;

    let home = owner.get("/api/v1/home").await.expect(200);
    assert!(home["on_order_qty"].as_f64().unwrap() >= 3.0, "{home}");
    assert_eq!(home["on_hand_qty"].as_f64(), Some(0.0));
    assert!(decimal(&home["on_order_value_zar"]) > Decimal::ZERO);
    assert_eq!(decimal(&home["on_hand_value_zar"]), Decimal::ZERO);
}

#[actix_web::test]
async fn test_land_inserts_cost_audit() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let item = sku("AUD-REF").create(&owner).await;
    let order = order_on_water(&owner, "Audit Supplier", &item, 2).await;
    let form = landing_form(
        "18.50",
        ["FAC-S10", "2000.00", "USD"],
        ["FRE-S10", "500.00", "USD"],
        ["CLR-S10", "300.00", "USD"],
    );
    land_order(&owner, &order, &form).await.expect(200);

    let path = format!("/api/v1/skus/{}/cost-audit", text(&item["id"]));
    let rows = owner.get(&path).await.expect(200);
    let landed = row(&rows, "source", "land");
    assert_eq!(landed.get("old_cost_zar"), Some(&Value::Null));
    assert!(decimal(&landed["new_cost_zar"]) > Decimal::ZERO);
    assert!(!text(&landed["changed_by_email"]).is_empty());
}

#[actix_web::test]
async fn test_settings_default_vat_is_15_percent() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let settings = owner.get("/api/v1/settings").await.expect(200);
    assert_eq!(settings["home_currency"], "ZAR");
    assert_eq!(decimal(&settings["vat_rate"]), dec("0.15"));
    assert_eq!(decimal(&settings["vat_percent"]), dec("15.00"));
    assert_eq!(settings["defaults_locked"], true);
    assert_eq!(settings["legal_name"], "Firstout");
    assert_eq!(settings["payment_terms_days"], 30);
    let sequences = &settings["document_sequences"];
    assert_eq!(list(sequences).len(), 13);
    assert_eq!(row(sequences, "doc_type", "invoice")["prefix"], "INV");
}

#[actix_web::test]
async fn test_settings_receive_default_must_be_warehouse() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let locations = owner.get("/api/v1/locations").await.expect(200);
    let warehouse = &row(&locations, "type", "warehouse")["id"];
    let showroom = &row(&locations, "type", "showroom")["id"];

    for (field, place, status) in [
        ("default_receive_location_id", warehouse, 200),
        ("default_receive_location_id", showroom, 400),
        ("default_till_location_id", showroom, 200),
        ("default_till_location_id", warehouse, 400),
    ] {
        let change = json!({field: place});
        let answer = owner.patch("/api/v1/settings", change).await;
        assert_eq!(answer.status(), status, "{field}: {}", answer.text());
    }
}

#[actix_web::test]
async fn test_invoice_pdf_contains_patched_legal_name() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let name = json!({"legal_name": "Acme Furnishings PDF Test"});
    owner.patch("/api/v1/settings", name).await.expect(200);
    let customer_id = create_customer(&owner, "PDF Legal Name Customer").await;
    let invoice = create_invoice(&owner, &customer_id, "2026-09-01", "100.00", "Desk").await;

    let path = format!("/api/v1/invoices/{}/pdf", text(&invoice["id"]));
    let printed = owner.get(&path).await;
    assert_eq!(printed.status(), 200, "{}", printed.text());
    let words = pdf::text(printed.bytes());
    assert!(words.contains("Acme Furnishings PDF Test"), "{words}");
}
