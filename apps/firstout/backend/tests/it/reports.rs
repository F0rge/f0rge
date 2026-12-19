//! S7 financial reports and VAT201 draft tests.

use rust_decimal::Decimal;
use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{
        customers::create_customer,
        invoices::create_invoice,
        ledger::{account_ids, list, post_pair},
        values::{dec, decimal},
    },
    row,
};

const VAT201: &str = "/api/v1/reports/vat201?from=2026-09-01&to=2026-09-30";

async fn desk_invoice(owner: &Client, ex_vat: &str) -> Value {
    let customer = create_customer(owner, "Report Customer").await;
    create_invoice(owner, &customer, "2026-09-01", ex_vat, "Desk").await
}

async fn balance_sheet(owner: &Client, as_of: &str) -> Value {
    owner
        .get(&format!("/api/v1/reports/balance-sheet?as_of={as_of}"))
        .await
        .expect(200)
}

#[actix_web::test]
async fn test_profit_loss_includes_sales() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    desk_invoice(&owner, "1000.00").await;
    let body = owner
        .get("/api/v1/reports/profit-loss?from=2026-09-01&to=2026-09-30")
        .await
        .expect(200);
    assert_eq!(body["total_income_zar"], "1000.00");
    assert_eq!(
        row(&body["income"], "code", "4000")["amount_zar"],
        "1000.00"
    );
}

#[actix_web::test]
async fn test_balance_sheet_lists_assets() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    desk_invoice(&owner, "1000.00").await;
    row(
        &balance_sheet(&owner, "2026-09-30").await["assets"],
        "code",
        "1200",
    );
}

#[actix_web::test]
async fn test_aged_ar_shows_unpaid_invoice() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let invoice = desk_invoice(&owner, "1000.00").await;
    let body = owner
        .get("/api/v1/reports/aged-ar?as_of=2026-09-15")
        .await
        .expect(200);
    assert_eq!(body["total_zar"], "1150.00");
    let number = invoice["invoice_number"].as_str().unwrap();
    row(&body["lines"], "document_number", number);
}

#[actix_web::test]
async fn test_vat201_draft_totals_15_percent() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    desk_invoice(&owner, "1000.00").await;
    let body = owner.get(VAT201).await.expect(200);
    assert_eq!(body["standard_rated_supplies_ex_vat"], "1000.00");
    assert_eq!(body["output_tax"], "150.00");
    assert_eq!(
        decimal(&body["output_tax"]),
        decimal(&body["standard_rated_supplies_ex_vat"]) * dec("0.15")
    );
    assert_eq!(body["net_vat_payable"], "150.00");
    let disclaimer = body["disclaimer"].as_str().unwrap();
    assert!(disclaimer.contains("eFiling"));
    assert!(disclaimer.contains("SARS"));
}

#[actix_web::test]
async fn test_vat201_vendor_from_settings() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    owner
        .patch(
            "/api/v1/settings",
            json!({"legal_name": "Vendor Legal Co", "vat_number": "4999888777"}),
        )
        .await
        .expect(200);
    desk_invoice(&owner, "100.00").await;
    let body = owner.get(VAT201).await.expect(200);
    assert_eq!(body["vendor_name"], "Vendor Legal Co");
    assert_eq!(body["vendor_vat_number"], "4999888777");
}

const DATE_RANGE_REPORTS: [&str; 14] = [
    "/api/v1/reports/profit-loss",
    "/api/v1/reports/vat201",
    "/api/v1/reports/vat201/csv",
    "/api/v1/reports/vat201/pdf",
    "/api/v1/reports/sales-by-sku",
    "/api/v1/reports/sales-by-sku/csv",
    "/api/v1/reports/sku-criticality",
    "/api/v1/reports/sku-criticality/csv",
    "/api/v1/reports/sales-vat",
    "/api/v1/reports/sales-vat/csv",
    "/api/v1/reports/journals",
    "/api/v1/reports/journals/csv",
    "/api/v1/reports/cash-summary",
    "/api/v1/reports/cash-summary/csv",
];

#[actix_web::test]
async fn test_report_rejects_start_after_end() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    for path in DATE_RANGE_REPORTS {
        let resp = owner
            .get(&format!("{path}?from=2026-09-30&to=2026-09-01"))
            .await;
        assert_eq!(resp.status(), 400, "{path}");
        assert_eq!(
            resp.detail(),
            "The start date must be on or before the end date.",
            "{path}"
        );
    }
}

#[actix_web::test]
async fn test_report_accepts_same_day_range() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    for path in DATE_RANGE_REPORTS {
        let resp = owner
            .get(&format!("{path}?from=2026-09-15&to=2026-09-15"))
            .await;
        assert_eq!(resp.status(), 200, "{path}");
    }
}

#[actix_web::test]
async fn test_sku_criticality_rejects_half_open_range() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let resp = owner
        .get("/api/v1/reports/sku-criticality?from=2026-09-01")
        .await;
    assert_eq!(resp.status(), 400);
    assert_eq!(
        resp.detail(),
        "Provide both a start and an end date, or neither."
    );
}

#[actix_web::test]
async fn test_balance_sheet_balances_owner_equity_and_debit_liability() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let ids = account_ids(&owner).await;
    // Owner capital into the bank.
    post_pair(&owner, &ids, "2026-09-10", "1100", "3000", "1000.00").await;
    // Input VAT leaves VAT control in debit (refund due).
    post_pair(&owner, &ids, "2026-09-10", "2200", "1100", "150.00").await;

    let body = balance_sheet(&owner, "2026-09-30").await;
    assert_eq!(decimal(&body["total_assets_zar"]), dec("850.00"));
    assert_eq!(decimal(&body["total_liabilities_zar"]), dec("-150.00"));
    assert_eq!(decimal(&body["equity_zar"]), dec("1000.00"));
    let liabilities: Vec<(&Value, Decimal)> = list(&body["liabilities"])
        .iter()
        .map(|line| (&line["code"], decimal(&line["balance_zar"])))
        .collect();
    assert_eq!(liabilities, [(&json!("2200"), dec("-150.00"))]);
}

#[track_caller]
fn assert_equity_identity(body: &Value) {
    let accounts: Decimal = list(&body["equity"])
        .iter()
        .map(|line| decimal(&line["balance_zar"]))
        .sum();
    let parts = accounts
        + decimal(&body["profit_this_year_zar"])
        + decimal(&body["profit_earlier_years_zar"]);
    assert_eq!(parts, decimal(&body["equity_zar"]));
    assert_eq!(
        decimal(&body["total_assets_zar"]) - decimal(&body["total_liabilities_zar"]),
        parts
    );
}

#[actix_web::test]
async fn test_balance_sheet_lists_equity_and_profit_by_financial_year() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let ids = account_ids(&owner).await;
    for (date, debit, credit, amount) in [
        ("2025-06-01", "1100", "3000", "1000.00"), // opening
        ("2026-01-15", "1100", "4000", "500.00"),  // FY 2025/26 sale
        ("2026-02-10", "5000", "1100", "120.00"),  // FY 2025/26 cost
        ("2026-04-01", "1100", "4000", "300.00"),  // this year
        ("2026-05-01", "5000", "2100", "50.00"),   // this year, owed
    ] {
        post_pair(&owner, &ids, date, debit, credit, amount).await;
    }

    let body = balance_sheet(&owner, "2026-09-30").await;
    assert_eq!(body["financial_year_start"], "2026-03-01"); // March, the default
    let equity = list(&body["equity"]);
    assert_eq!(equity.len(), 1);
    assert_eq!(equity[0]["code"], "3000");
    assert_eq!(equity[0]["type"], "equity");
    assert_eq!(decimal(&equity[0]["balance_zar"]), dec("1000.00"));
    assert_eq!(decimal(&body["profit_earlier_years_zar"]), dec("380.00"));
    assert_eq!(decimal(&body["profit_this_year_zar"]), dec("250.00"));
    assert_eq!(decimal(&body["equity_zar"]), dec("1630.00"));
    assert_equity_identity(&body);

    // A team year starting in July moves the split; the totals stay the same.
    owner
        .patch("/api/v1/settings", json!({"financial_year_start_month": 7}))
        .await
        .expect(200);
    let july = balance_sheet(&owner, "2026-09-30").await;
    assert_eq!(july["financial_year_start"], "2026-07-01");
    assert_eq!(decimal(&july["profit_this_year_zar"]), dec("0"));
    assert_eq!(decimal(&july["profit_earlier_years_zar"]), dec("630.00"));
    assert_equity_identity(&july);
}

#[actix_web::test]
async fn test_balance_sheet_shows_a_loss_as_negative_profit() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let ids = account_ids(&owner).await;
    post_pair(&owner, &ids, "2026-03-05", "1100", "3000", "200.00").await;
    post_pair(&owner, &ids, "2026-04-05", "5000", "1100", "260.00").await;
    let body = balance_sheet(&owner, "2026-04-30").await;
    assert_eq!(decimal(&body["profit_this_year_zar"]), dec("-260.00"));
    assert_eq!(decimal(&body["profit_earlier_years_zar"]), dec("0"));
    assert_eq!(decimal(&body["equity_zar"]), dec("-60.00"));
    assert_eq!(decimal(&body["total_assets_zar"]), dec("-60.00"));
    assert_equity_identity(&body);
}

#[actix_web::test]
async fn test_commission_keeps_python_month_validation_boundaries() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    for (month, status) in [
        ("2026-13", 400),
        ("2026-9", 422),
        ("２０２６-09", 200),
        ("٢٠٢٦-09", 200),
        ("2026-٠٩", 400),
    ] {
        let res = owner
            .request(actix_web::http::Method::GET, "/api/v1/reports/commission")
            .query(&[("month", month)])
            .send()
            .await;
        let body = res.expect(status);
        if status == 200 {
            assert_eq!(body["month"], "2026-09");
            assert_eq!(body["from_date"], "2026-09-01");
        } else if status == 400 {
            assert_eq!(body["detail"], "month must be YYYY-MM");
        } else {
            assert_eq!(body["detail"][0]["loc"], json!(["query", "month"]));
            assert_eq!(body["detail"][0]["type"], "string_pattern_mismatch");
        }
    }
}
