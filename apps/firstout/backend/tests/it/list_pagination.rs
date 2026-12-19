//! Paginated list endpoints for books and operations documents.

use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{
        purchasing::{create_supplier, landed_order},
        rows::create,
        skus::sku,
    },
    row,
};

async fn get(client: &Client, path: &str, query: &[(&str, &str)]) -> Value {
    let request = client.request(actix_web::http::Method::GET, &format!("/api/v1/{path}"));
    request.query(query).send().await.expect(200)
}

fn items(page: &Value) -> &Vec<Value> {
    page["items"].as_array().unwrap()
}

fn total(page: &Value) -> u64 {
    page["total"].as_u64().unwrap()
}

fn has(page: &Value, id: &str) -> bool {
    items(page).iter().any(|row| row["id"] == id)
}

fn has_lines(detail: &Value) -> bool {
    !detail["lines"].as_array().unwrap().is_empty()
}

#[actix_web::test]
async fn test_invoice_list_pagination() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let mut ids = Vec::new();
    for (name, date, line, price) in [
        ("Alpha Furnishings", "2026-09-01", "Alpha table", "100.00"),
        ("Beta Interiors", "2026-09-02", "Beta chair", "200.00"),
    ] {
        let customer = create(&owner, "customers", json!({"name": name})).await;
        let invoice = json!({
            "customer_id": customer,
            "issue_date": date,
            "lines": [{"description": line, "qty": 1, "unit_ex_vat": price}],
        });
        ids.push(create(&owner, "invoices", invoice).await);
    }

    let page = get(&owner, "invoices", &[]).await;
    assert!(total(&page) >= 2);
    assert!(items(&page).len() >= 2);
    assert!(items(&page)[0].get("lines").is_none());

    let detail = get(&owner, &format!("invoices/{}", ids[0]), &[]).await;
    assert!(has_lines(&detail));

    let limited = get(&owner, "invoices", &[("limit", "1"), ("offset", "0")]).await;
    assert_eq!(items(&limited).len(), 1);
    assert!(total(&limited) >= 2);

    let offset = get(&owner, "invoices", &[("limit", "1"), ("offset", "1")]).await;
    assert!(!has(&offset, items(&limited)[0]["id"].as_str().unwrap()));

    let filtered = get(&owner, "invoices", &[("q", "Beta")]).await;
    assert!(total(&filtered) >= 1);
    assert!(
        items(&filtered)
            .iter()
            .all(|row| row["customer_name"].as_str().unwrap().contains("Beta"))
    );
    assert!(has(&filtered, &ids[1]));
    assert!(!has(&filtered, &ids[0]));

    for limit in [0, 101] {
        let refused = owner.get(&format!("/api/v1/invoices?limit={limit}")).await;
        assert_eq!(refused.status(), 422, "{limit}");
    }
}

#[actix_web::test]
async fn test_journal_list_pagination() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let accounts = get(&owner, "accounts", &[]).await;
    let account = |code: &str| row(&accounts, "code", code)["id"].clone();
    let journal_id = create(
        &owner,
        "journals",
        json!({
            "entry_date": "2026-09-03",
            "memo": "Pagination rent",
            "source": "manual",
            "status": "posted",
            "lines": [
                {"account_id": account("5000"), "debit_zar": "50.00", "credit_zar": "0.00"},
                {"account_id": account("1100"), "debit_zar": "0.00", "credit_zar": "50.00"},
            ],
        }),
    )
    .await;

    let page = get(&owner, "journals", &[]).await;
    assert!(total(&page) >= 1);
    let entry = row(&page["items"], "id", &journal_id);
    assert!(entry.get("lines").is_none());
    assert_eq!(entry["debit_total_zar"], "50.00");
    assert_eq!(entry["credit_total_zar"], "50.00");

    let detail = get(&owner, &format!("journals/{journal_id}"), &[]).await;
    assert!(has_lines(&detail));

    let filtered = get(&owner, "journals", &[("q", "Pagination")]).await;
    assert!(has(&filtered, &journal_id));
}

#[actix_web::test]
async fn test_purchase_order_list_pagination() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier_id = create_supplier(&owner, "Pagination PO Supplier").await;
    let item = sku("PG-PAG-1").create(&owner).await;
    let sku_id = item["id"].as_str().unwrap();
    let open_id = create(
        &owner,
        "purchase-orders",
        json!({
            "supplier_id": supplier_id,
            "lines": [{"sku_id": sku_id, "qty": 2, "factory_unit_amount": "10.00"}],
        }),
    )
    .await;
    let landing = [
        ("fx_to_zar", "18.50"),
        ("factory_invoice_number", "FAC-1"),
        ("factory_amount", "20.00"),
        ("factory_currency", "USD"),
        ("freight_invoice_number", "FRT-1"),
        ("freight_amount", "5.00"),
        ("freight_currency", "USD"),
        ("clearance_invoice_number", "CLR-1"),
        ("clearance_amount", "2.00"),
        ("clearance_currency", "USD"),
    ];
    let landed_id = landed_order(&owner, &supplier_id, sku_id, 1, "20.00", &landing).await;

    let page = get(&owner, "purchase-orders", &[]).await;
    assert!(total(&page) >= 2);
    let order = row(&page["items"], "id", &open_id);
    assert!(order.get("lines").is_none());
    assert!(order.get("bills").is_none());
    assert_eq!(order["line_count"], 1);

    let detail = get(&owner, &format!("purchase-orders/{open_id}"), &[]).await;
    assert!(has_lines(&detail));

    let landed = get(&owner, "purchase-orders", &[("status", "landed")]).await;
    assert!(total(&landed) >= 1);
    assert!(items(&landed).iter().all(|row| row["status"] == "landed"));
    assert!(has(&landed, &landed_id));
    assert!(!has(&landed, &open_id));
}
