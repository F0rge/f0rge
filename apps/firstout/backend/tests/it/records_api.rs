//! Read APIs over imported Cin7 detail: addresses, contacts, supplier prices, history, bins.

use serde_json::{Value, json};

use crate::support::{
    TestApp,
    factories::{
        ledger::list,
        rows::insert,
        values::{dec, decimal, text},
    },
};

/// Python's `_load`: one imported record of every kind. Returns the customer's and the
/// supplier's ID.
fn load(app: &TestApp) -> (String, String) {
    let customer = insert(
        app,
        "customers",
        json!({"name": "Fixture Buyer", "customer_type": "trade"}),
    );
    let supplier = insert(app, "suppliers", json!({"name": "Fixture Mill"}));
    let chair = insert(
        app,
        "skus",
        json!({"our_ref": "CHAIR-1", "our_barcode": "CHAIR-1", "name": "Chair", "design": "Oak",
               "fabric": "Natural"}),
    );
    let bin = app.value(
        "SELECT to_jsonb(id) AS value FROM location_bins LIMIT 1",
        &[],
    );
    for (table, row) in [
        (
            "customer_addresses",
            json!({"customer_id": customer, "natural_key": "address", "city": "Johannesburg"}),
        ),
        (
            "customer_contacts",
            json!({"customer_id": customer, "natural_key": "contact", "name": "Buyer"}),
        ),
        (
            "supplier_addresses",
            json!({"supplier_id": supplier, "natural_key": "address", "city": "Cape Town"}),
        ),
        (
            "supplier_contacts",
            json!({"supplier_id": supplier, "natural_key": "contact", "name": "Ada"}),
        ),
        (
            "sku_supplier_prices",
            json!({"sku_id": chair, "supplier_id": supplier, "latest_price": 100}),
        ),
        (
            "bin_stock",
            json!({"sku_id": chair, "bin_id": bin, "on_hand": "2.4"}),
        ),
    ] {
        insert(app, table, row);
    }
    let invoice = insert(
        app,
        "tax_invoices",
        json!({"invoice_number": "INV-9001", "customer_id": customer, "is_archive": true,
               "issue_date": "2025-01-01", "subtotal_ex_vat": 100, "vat_amount": 15,
               "total_inc_vat": 115, "vat_rate": "0.15"}),
    );
    // These two tables have no `created_at`.
    app.sql(
        "INSERT INTO invoice_lines (id, invoice_id, description, sku_id, qty, unit_ex_vat, ex_vat, vat_amount, inc_vat)
         VALUES (gen_random_uuid(), $1::uuid, 'Chair', $2::uuid, 1, 100, 100, 15, 115)",
        &[&invoice, &chair],
    );
    let credit = insert(
        app,
        "archive_credit_notes",
        json!({"document_number": "CR-9001", "customer_id": customer, "issue_date": "2025-01-02",
               "subtotal_ex_vat": -100, "vat_amount": -15, "total_inc_vat": -115}),
    );
    insert(
        app,
        "archive_credit_note_lines",
        json!({"credit_note_id": credit, "description": "Returned chair", "sku_id": chair,
               "qty": -1, "ex_vat": -100, "vat_amount": -15, "inc_vat": -115}),
    );
    let bill = insert(
        app,
        "bills",
        json!({"bill_number": "AP-001", "is_archive": true, "supplier_id": supplier,
               "supplier_ref": "A", "issue_date": "2025-01-01", "currency": "USD", "fx_to_zar": 1,
               "amount_foreign": 10, "amount_zar": 10, "fx_rate_known": false}),
    );
    app.sql(
        "INSERT INTO bill_lines (id, bill_id, description, qty, unit_amount, amount_foreign)
         VALUES (gen_random_uuid(), $1::uuid, 'Chair', 1, 10, 10)",
        &[&bill],
    );
    (customer, supplier)
}

#[actix_web::test]
async fn test_party_addresses_and_contacts() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (customer, supplier) = load(&app);

    let path = format!("/api/v1/customers/{customer}");
    let addresses = owner.get(&format!("{path}/addresses")).await.expect(200);
    assert!(!list(&addresses).is_empty());
    owner.get(&format!("{path}/contacts")).await.expect(200);
    let path = format!("/api/v1/suppliers/{supplier}");
    let contacts = owner.get(&format!("{path}/contacts")).await.json();
    let names: Vec<&str> = list(&contacts)
        .iter()
        .map(|row| text(&row["name"]))
        .collect();
    assert_eq!(names, ["Ada"]);
    let addresses = owner.get(&format!("{path}/addresses")).await.json();
    assert_eq!(list(&addresses).len(), 1);

    let missing = owner
        .get("/api/v1/customers/00000000-0000-0000-0000-000000000000/addresses")
        .await;
    assert_eq!(missing.status(), 404);
    // Not the router's own 404.
    assert_eq!(missing.detail(), "Customer not found");
}

#[actix_web::test]
async fn test_sales_history_includes_archive_credit_notes() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    load(&app);
    let history = owner.get("/api/v1/history/sales").await.expect(200);
    for (kind, number) in [("invoice", "INV-9001"), ("credit_note", "CR-9001")] {
        let mut rows = list(&history["items"]).iter();
        assert!(
            rows.any(|row| row["kind"] == kind && row["document_number"] == number),
            "no {kind} {number}: {history}"
        );
    }
    let only_credit = owner.get("/api/v1/history/sales?q=CR-9001").await.json();
    assert_eq!(only_credit["total"], 1);
    assert_eq!(decimal(&only_credit["items"][0]["inc_vat"]), dec("-115.00"));
}

#[actix_web::test]
async fn test_purchase_history_and_supplier_prices_hide_cost() {
    const PURCHASES: &str = "/api/v1/history/purchases";
    const PRICES: &str = "/api/v1/supplier-prices";
    let app = TestApp::new().await;
    let owner = app.owner().await;
    load(&app);
    let bills = owner.get(PURCHASES).await.expect(200);
    let row = &bills["items"][0];
    assert_eq!(row["currency"], "USD");
    assert_eq!(row["fx_rate_known"], false);
    assert_eq!(row.get("bill_amount_zar"), Some(&Value::Null));
    assert!(!row["amount_foreign"].is_null(), "{row}");

    let prices = owner.get(PRICES).await.expect(200);
    assert!(prices["total"].as_i64().unwrap() >= 1);

    let warehouse = app
        .staff("warehouse-records@example.com", "warehouse")
        .await;
    let hidden = warehouse.get(PURCHASES).await.json();
    assert_eq!(hidden["items"][0].get("amount_foreign"), Some(&Value::Null));
    let hidden = warehouse.get(PRICES).await.json();
    for item in list(&hidden["items"]) {
        assert_eq!(item.get("latest_price"), Some(&Value::Null));
    }
}

#[actix_web::test]
async fn test_stock_by_bin() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    load(&app);
    let stock = owner
        .get("/api/v1/stock/by-bin?q=CHAIR-1")
        .await
        .expect(200);
    let items = list(&stock["items"]);
    assert!(!items.is_empty());
    assert_eq!(items[0]["on_hand"], 2.4);
    assert!(!text(&items[0]["bin_code"]).is_empty());
}

#[actix_web::test]
async fn search_keeps_purchase_order_and_archived_invoice_hits() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (_, supplier) = load(&app);
    let purchase = insert(
        &app,
        "purchase_orders",
        json!({"po_number":"PO-SEARCH-9001", "supplier_id":supplier, "status":"open"}),
    );
    let answer = owner.get("/api/v1/search?q=%209001%20").await.expect(200);
    assert_eq!(answer["q"], "9001");
    assert_eq!(answer["skus"], json!([]));
    let orders = list(&answer["purchase_orders"]);
    assert_eq!(orders.len(), 1);
    assert_eq!(
        orders[0],
        json!({
            "id": purchase, "po_number":"PO-SEARCH-9001", "status":"open", "supplier_name":"Fixture Mill"
        })
    );
    let invoices = list(&answer["invoices"]);
    assert_eq!(invoices.len(), 1);
    assert_eq!(invoices[0]["invoice_number"], "INV-9001");
    assert_eq!(invoices[0]["customer_name"], "Fixture Buyer");
}
