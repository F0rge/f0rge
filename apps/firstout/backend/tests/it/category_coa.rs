//! B1 per-category CoA posting (#562).

use chrono::{NaiveDate, Utc};
use firstout_backend::domain::time::shop_date;
use serde_json::json;

use crate::support::{
    Client, TestApp,
    factories::{
        catalogue::ensure_category,
        customers::create_customer,
        invoices::create_invoice,
        ledger::{account_balances, id_of, list, post_empty},
        purchasing::receive,
        skus::{set_retail_price, sku},
        transfers::complete_transfer,
        values::{dec, decimal},
    },
};

/// Python's autouse fixture: SKU writes resolve category names to existing categories only.
async fn with_seating() -> TestApp {
    let app = TestApp::new().await;
    ensure_category(&app, "Seating");
    app
}

async fn seat(client: &Client, sku_id: &str) {
    client
        .patch(
            &format!("/api/v1/skus/{sku_id}"),
            json!({"category": "Seating"}),
        )
        .await
        .expect(200);
}

#[actix_web::test]
async fn test_till_sale_of_seating_sku_hits_4010_on_pnl() {
    let app = with_seating().await;
    let owner = app.owner().await;
    let item = receive(&app, &owner, "CAT-TILL-SEAT", 1, "Kramerville").await;
    let sku_id = id_of(&item);
    seat(&owner, sku_id).await;
    set_retail_price(&owner, sku_id, "1000.00").await;
    let kramerville = app.location_id(&owner, "Kramerville").await;
    let bedford = app.location_id(&owner, "Bedfordview").await;
    complete_transfer(&owner, &kramerville, &bedford, sku_id, 1).await;

    let till = app.staff("till-po@example.com", "till").await;
    let sale = till
        .post(
            "/api/v1/till/sales",
            json!({
                "location_id": bedford,
                "lines": [{"sku_id": sku_id, "qty": 1}],
                "tender": "cash",
            }),
        )
        .await
        .expect(201);

    let today = shop_date(Utc::now());
    let day = |number| NaiveDate::from_ymd_opt(2026, 9, number).unwrap();
    let (from, to) = (day(1).min(today), day(30).max(today));
    let report = owner
        .get(&format!("/api/v1/reports/profit-loss?from={from}&to={to}"))
        .await
        .expect(200);
    let income = |code: &str| {
        list(&report["income"])
            .iter()
            .find(|line| line["code"] == code)
            .map(|line| decimal(&line["amount_zar"]))
    };
    assert_eq!(income("4010"), Some(decimal(&sale["subtotal_ex_vat"])));
    assert_eq!(income("4000").unwrap_or_default(), dec("0"));
}

#[actix_web::test]
async fn test_books_invoice_without_sku_still_credits_4000() {
    let app = with_seating().await;
    let owner = app.owner().await;
    let customer = create_customer(&owner, "Invoice Customer").await;
    create_invoice(&owner, &customer, "2026-09-01", "1000.00", "Dining table").await;
    assert_eq!(account_balances(&owner).await["4000"], "-1000.00");
}

#[actix_web::test]
async fn test_damage_on_seating_sku_hits_stock_adj_5110() {
    let app = with_seating().await;
    let owner = app.owner().await;
    let location_id = app.location_id(&owner, "Kramerville").await;
    let item = sku("ADJ-SEAT-DMG-REF")
        .with("our_barcode", "ADJ-SEAT-DMG-BAR")
        .with("opening_location_id", location_id.as_str())
        .with("opening_qty", 5)
        .with("opening_unit_cost_zar", "100.00")
        .create(&owner)
        .await;
    seat(&owner, id_of(&item)).await;

    let created = owner
        .post(
            "/api/v1/adjustments",
            json!({"location_id": location_id, "reason": "damage"}),
        )
        .await
        .expect(201);
    let path = format!("/api/v1/adjustments/{}", id_of(&created));
    owner
        .post(
            &format!("{path}/lines"),
            json!({"sku_id": item["id"], "qty_delta": -2}),
        )
        .await
        .expect(201);
    post_empty(&owner, &format!("{path}/complete"))
        .await
        .expect(200);

    let balances = account_balances(&owner).await;
    assert_eq!(balances["5110"], "200.00");
    assert_eq!(balances["1300"], "-200.00");

    let journals = owner.get("/api/v1/journals").await.expect(200);
    let posted = list(&journals["items"])
        .iter()
        .find(|row| {
            row["document_type"] == "stock_adjustment" && row["document_id"] == created["id"]
        })
        .unwrap();
    assert_eq!(decimal(&posted["debit_total_zar"]), dec("200.00"));
    assert_eq!(decimal(&posted["credit_total_zar"]), dec("200.00"));
}

#[actix_web::test]
async fn test_put_category_map_unknown_code_rejected() {
    let app = with_seating().await;
    let owner = app.owner().await;
    let resp = owner
        .put(
            "/api/v1/category-maps",
            json!({
                "category": "Seating",
                "sales_code": "ZZZZ",
                "cogs_code": "5010",
                "stock_adj_code": "5110",
                "count_var_code": "5210",
            }),
        )
        .await;
    assert!(matches!(resp.status(), 400 | 404), "{}", resp.text());
    // Not the router's own answer for a path that does not exist.
    assert_ne!(resp.detail(), "Not Found");
}
