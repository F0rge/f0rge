//! V2-S15 stock and sales report tests.

use actix_web::http::Method;
use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{
        customers::create_customer,
        invoices::create_invoice,
        ledger::list,
        skus::{id, set_retail_price, sku},
        stock::stocked_at_bedfordview,
        till::SALES,
        till_baskets::CASHIER,
        values::{dec, decimal},
    },
    row,
};

/// A SKU with opening stock at Kramerville. Returns the SKU and the location's ID.
async fn opening(
    app: &TestApp,
    owner: &Client,
    our_ref: &str,
    quantity: i64,
    cost: &str,
) -> (Value, String) {
    let location_id = app.location_id(owner, "Kramerville").await;
    let created = sku(our_ref)
        .opening(&location_id, quantity)
        .with("opening_unit_cost_zar", cost)
        .create(owner)
        .await;
    (created, location_id)
}

async fn report(client: &Client, name: &str, from: &str, to: &str) -> Value {
    let request = client.request(Method::GET, &format!("/api/v1/reports/{name}"));
    let request = request.query(&[("from", from), ("to", to)]);
    request.send().await.expect(200)
}

fn has_ref(lines: &Value, our_ref: &str) -> bool {
    list(lines).iter().any(|line| line["our_ref"] == our_ref)
}

#[actix_web::test]
async fn test_stock_valuation_opening_qty_times_cost() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (created, location_id) = opening(&app, &owner, "RPT-SV-001", 4, "250.00").await;

    let body = owner.get("/api/v1/reports/stock-valuation").await;
    let body = body.expect(200);
    let line = list(&body["lines"])
        .iter()
        .find(|line| line["sku_id"] == created["id"] && line["location_id"] == location_id)
        .unwrap();
    assert_eq!(line["on_hand"], 4.0);
    assert_eq!(line["unit_cost_zar"], "250.0000");
    assert_eq!(line["value_zar"], "1000.00");
    assert_eq!(body["total_value_zar"], "1000.00");
}

#[actix_web::test]
async fn test_aged_stock_fresh_stock_in_zero_ninety_bucket() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    opening(&app, &owner, "RPT-AGED-001", 3, "100.00").await;

    let body = owner.get("/api/v1/reports/aged-stock").await.expect(200);
    let bucket = row(&body["buckets"], "bucket", "0-90");
    assert!(bucket["qty"].as_f64().unwrap() >= 3.0);
    assert!(decimal(&bucket["value_zar"]) >= dec("300.00"));
    assert!(has_ref(&bucket["lines"], "RPT-AGED-001"));
}

#[actix_web::test]
async fn test_aged_stock_one_eighty_plus_after_backdated_update() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (created, location_id) = opening(&app, &owner, "RPT-AGED-OLD", 2, "500.00").await;
    let changed = app.sql(
        "UPDATE location_stock SET updated_at = (now() AT TIME ZONE 'UTC') - interval '200 days'
         WHERE sku_id = $1::uuid AND location_id = $2::uuid",
        &[id(&created), &location_id],
    );
    assert_eq!(changed, 1);

    let body = owner.get("/api/v1/reports/aged-stock").await.expect(200);
    let bucket = row(&body["buckets"], "bucket", "180+");
    assert!(has_ref(&bucket["lines"], "RPT-AGED-OLD"));
}

#[actix_web::test]
async fn test_sales_by_sku_till_sale_in_range() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (sku_id, bedford) = stocked_at_bedfordview(&app, &owner, "RPT-SKU-SALE", 1).await;
    set_retail_price(&owner, &sku_id, "800.00").await;
    let transfers = app.rows("SELECT status FROM transfers", &[]);
    assert_eq!(transfers, [json!({"status": "received"})]);

    let till = app.staff(CASHIER, "till").await;
    let sale = json!({
        "location_id": bedford,
        "lines": [{"sku_id": sku_id, "qty": 1}],
        "tender": "cash",
    });
    let sale = till.post(SALES, sale).await.expect(201);
    let issue_date = sale["issue_date"].as_str().unwrap();

    let in_range = report(&owner, "sales-by-sku", issue_date, issue_date).await;
    let line = row(&in_range["lines"], "our_ref", "RPT-SKU-SALE");
    assert_eq!(line["qty"], 1);
    assert_eq!(line["ex_vat_zar"], "800.00");

    let out_of_range = report(&owner, "sales-by-sku", "2020-01-01", "2020-01-31").await;
    assert!(!has_ref(&out_of_range["lines"], "RPT-SKU-SALE"));
}

#[actix_web::test]
async fn test_sales_vat_15_percent_on_thousand_ex() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer_id = create_customer(&owner, "Sales VAT Customer").await;
    create_invoice(&owner, &customer_id, "2026-09-10", "1000.00", "Desk").await;

    let body = report(&owner, "sales-vat", "2026-09-10", "2026-09-10").await;
    assert_eq!(body["invoice_count"], 1);
    assert_eq!(body["subtotal_ex_vat"], "1000.00");
    assert_eq!(body["vat_amount"], "150.00");
    assert_eq!(body["total_inc_vat"], "1150.00");
}

/// A report's CSV is a download.
async fn csv(client: &Client, name: &str) -> String {
    let path = format!("/api/v1/reports/{name}/csv");
    let response = client.get(&path).await;
    assert_eq!(response.status(), 200, "{}", response.text());
    assert!(
        response
            .header("content-type")
            .unwrap()
            .contains("text/csv")
    );
    let disposition = response.header("content-disposition").unwrap();
    assert!(disposition.to_lowercase().contains("attachment"));
    response.text()
}

#[actix_web::test]
async fn test_stock_valuation_csv_content_type() {
    let app = TestApp::new().await;
    let content = csv(&app.owner().await, "stock-valuation").await;
    assert!(content.contains("location_name"), "{content}");
}

#[actix_web::test]
async fn test_aged_stock_csv_content_type() {
    let app = TestApp::new().await;
    csv(&app.owner().await, "aged-stock").await;
}
