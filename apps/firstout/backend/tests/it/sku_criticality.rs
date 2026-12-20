//! F8 SKU ABC / Pareto criticality report.

use serde_json::json;

use crate::support::{
    TestApp,
    factories::{
        catalogue::ensure_category,
        purchasing::receive,
        rows::{column, insert},
        skus::{id, sku_path},
        transfers::complete_transfer,
        values::decimal,
    },
    row,
};

#[actix_web::test]
async fn test_sku_criticality_till_sale_ex_vat() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    // SKU writes resolve category names to existing categories only.
    ensure_category(&app, "Seating");
    let sku = receive(&app, &owner, "RPT-ABC-SALE", 1, "Kramerville").await;
    let price = json!({"retail_ex_vat": "1000.00", "category": "Seating"});
    owner.patch(&sku_path(&sku), price).await.expect(200);
    let kramerville = app.location_id(&owner, "Kramerville").await;
    let bedford = app.location_id(&owner, "Bedfordview").await;
    let warehouse = app.sign_in("warehouse-po@example.com").await;
    let transfer = complete_transfer(&warehouse, &kramerville, &bedford, id(&sku), 1).await;
    assert_eq!(transfer["status"], "received");

    let till = app.staff("till-po@example.com", "till").await;
    let sale = till
        .post(
            "/api/v1/till/sales",
            json!({
                "location_id": bedford,
                "lines": [{"sku_id": sku["id"], "qty": 1}],
                "tender": "cash",
            }),
        )
        .await
        .expect(201);
    let day = sale["issue_date"].as_str().unwrap();

    let report = owner
        .get(&format!(
            "/api/v1/reports/sku-criticality?from={day}&to={day}"
        ))
        .await
        .expect(200);
    let line = row(&report["lines"], "our_ref", "RPT-ABC-SALE");
    assert_eq!(line["qty"], 1.0);
    assert_eq!(line["value_zar"], "1000.00");
    assert_eq!(line["category"], "Seating");
    let class = line["abc_class"].as_str().unwrap();
    assert!(["A", "B", "C"].contains(&class));
    assert_eq!(line["is_a"], class == "A");
    assert!(line["hits_50pct_band"].is_boolean());
    assert!(report["sku_count_for_50pct"].as_i64().unwrap() >= 1);
    assert!(report["sku_count_for_80pct"].as_i64().unwrap() >= 1);
    assert!(decimal(&report["top_sku_share_pct"]) > 0.into());
}

#[actix_web::test]
async fn test_sales_by_sku_csv_header_unchanged() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let csv = owner
        .get("/api/v1/reports/sales-by-sku/csv?from=2026-09-01&to=2026-09-30")
        .await;
    assert_eq!(csv.status(), 200, "{}", csv.text());
    let header = csv.text().lines().nth(1).map(ToOwned::to_owned);
    assert_eq!(
        header.as_deref(),
        Some("sku_id,our_ref,name,qty,ex_vat_zar,inc_vat_zar")
    );
}

#[actix_web::test]
async fn test_sku_criticality_does_not_write_lead_time_days() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sku_id = insert(
        &app,
        "skus",
        json!({
            "our_ref": "RPT-ABC-LTD",
            "our_barcode": "RPT-ABC-LTD-BAR",
            "name": "Lead time sentinel",
            "design": "ABC",
            "fabric": "-",
            "lead_time_days": 14,
        }),
    );

    owner
        .get("/api/v1/reports/sku-criticality")
        .await
        .expect(200);

    assert_eq!(column(&app, "skus", "lead_time_days", &sku_id), "14");
}
