//! Partial customer and supplier payments. `test_booked_portion_...` is a `unit_pending` row.

use chrono::{Days, Utc};
use firstout_backend::domain::time::shop_date;
use serde_json::{Value, json};

use crate::support::{
    Client, Response, TestApp,
    factories::{
        bank::{line_path, payment_lines, receipt, supplier_bill, upload, usd_bill},
        customers::create_customer,
        invoices::create_invoice,
        ledger::{account_balances, id_of, list},
    },
    row,
};

const PAYMENTS: &str = "/api/v1/payments";

async fn invoice(owner: &Client, name: &str, issue_date: &str, unit_ex_vat: &str) -> Value {
    let customer = create_customer(owner, name).await;
    create_invoice(owner, &customer, issue_date, unit_ex_vat, "Desk").await
}

async fn pay(owner: &Client, invoice: &Value, amount: &str, paid_on: &str) -> Response {
    owner
        .post(PAYMENTS, receipt(invoice, amount, paid_on))
        .await
}

async fn invoice_detail(owner: &Client, invoice: &Value) -> Value {
    let path = format!("/api/v1/invoices/{}", id_of(invoice));
    owner.get(&path).await.expect(200)
}

async fn bill_detail(owner: &Client, bill: &Value) -> Value {
    let path = format!("/api/v1/bills/{}", id_of(bill));
    owner.get(&path).await.expect(200)
}

async fn pay_bill(owner: &Client, bill: &Value, amount: &str, fx_to_zar: &str) -> Response {
    let body = json!({
        "direction": "out",
        "bill_id": bill["id"],
        "amount": amount,
        "currency": "USD",
        "fx_to_zar": fx_to_zar,
        "paid_on": "2026-09-03",
    });
    owner.post(PAYMENTS, body).await
}

#[actix_web::test]
async fn test_partial_then_settle_invoice() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let invoice = invoice(&owner, "Partial Customer", "2026-09-01", "1000.00").await;
    assert_eq!(invoice["payment_status"], "unpaid");
    assert_eq!(invoice["balance"], "1150.00");
    assert_eq!(invoice["amount_paid"], "0.00");

    let first = pay(&owner, &invoice, "400.00", "2026-09-02")
        .await
        .expect(201);
    assert_eq!(first["amount"], "400.00");
    assert_eq!(first["amount_zar"], "400.00");

    let partial = invoice_detail(&owner, &invoice).await;
    assert_eq!(partial["amount_paid"], "400.00");
    assert_eq!(partial["balance"], "750.00");
    assert_eq!(partial["total_inc_vat"], "1150.00");
    assert_eq!(partial["payment_status"], "partially_paid");

    let balances = account_balances(&owner).await;
    assert_eq!(balances["1100"], "400.00");
    assert_eq!(balances["1200"], "750.00");
    assert_eq!(
        payment_lines(&app, &first["id"]),
        [["1100", "400.00", "0.00"], ["1200", "0.00", "400.00"]]
    );

    let history = async |field: &str| -> Vec<Value> {
        let path = format!("{PAYMENTS}?invoice_id={}", id_of(&invoice));
        let listed = owner.get(&path).await.expect(200);
        list(&listed["items"])
            .iter()
            .map(|item| item[field].clone())
            .collect()
    };
    assert_eq!(
        history("payment_number").await,
        [first["payment_number"].clone()]
    );

    let second = pay(&owner, &invoice, "750.00", "2026-09-10")
        .await
        .expect(201);
    let settled = invoice_detail(&owner, &invoice).await;
    assert_eq!(settled["amount_paid"], "1150.00");
    assert_eq!(settled["balance"], "0.00");
    assert_eq!(settled["payment_status"], "paid");

    let balances = account_balances(&owner).await;
    assert_eq!(balances["1100"], "1150.00");
    assert_eq!(balances["1200"], "0.00");
    assert_eq!(
        payment_lines(&app, &second["id"]),
        [["1100", "750.00", "0.00"], ["1200", "0.00", "750.00"]]
    );
    assert_eq!(history("amount").await, ["750.00", "400.00"]);

    let again = pay(&owner, &invoice, "0.01", "2026-09-02").await;
    assert_eq!(again.status(), 400);
    assert_eq!(again.detail(), "Invoice is already fully paid");
}

#[actix_web::test]
async fn test_overpayment_zero_and_subcent_are_rejected() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let invoice = invoice(&owner, "Reject Customer", "2026-09-01", "1000.00").await;
    let number = invoice["invoice_number"].as_str().unwrap();
    let still_owing =
        |owed: &str| format!("Payment is more than the {owed} still owing on {number}.");
    let refused = async |amount: &str, detail: &str| {
        let answer = pay(&owner, &invoice, amount, "2026-09-02").await;
        assert_eq!(answer.status(), 400, "{amount}");
        assert_eq!(answer.detail(), detail, "{amount}");
    };

    refused("1150.01", &still_owing("R 1 150.00")).await;
    refused("0", "Payment amount must be more than zero.").await;
    refused("-10.00", "Payment amount must be more than zero.").await;
    refused("10.001", "Payment amount must be in cents.").await;

    pay(&owner, &invoice, "100.00", "2026-09-02")
        .await
        .expect(201);
    refused("2000.00", &still_owing("R 1 050.00")).await;
}

#[actix_web::test]
async fn test_three_cent_slices_settle_without_drift() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let invoice = invoice(&owner, "Cents Customer", "2026-09-01", "100.00").await;
    assert_eq!(invoice["total_inc_vat"], "115.00");
    for amount in ["33.33", "33.33", "48.34"] {
        pay(&owner, &invoice, amount, "2026-09-02")
            .await
            .expect(201);
    }
    let settled = invoice_detail(&owner, &invoice).await;
    assert_eq!(settled["amount_paid"], "115.00");
    assert_eq!(settled["balance"], "0.00");
    assert_eq!(settled["payment_status"], "paid");
    let balances = account_balances(&owner).await;
    assert_eq!(balances["1200"], "0.00");
    assert_eq!(balances["1100"], "115.00");
}

#[actix_web::test]
async fn test_aged_ar_and_overdue_use_outstanding_balance() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let aged = invoice(&owner, "Aged Partial Customer", "2026-09-01", "1000.00").await;
    pay(&owner, &aged, "400.00", "2026-09-02").await.expect(201);

    let report = owner
        .get("/api/v1/reports/aged-ar?as_of=2026-09-15")
        .await
        .expect(200);
    let number = aged["invoice_number"].as_str().unwrap();
    let line = row(&report["lines"], "document_number", number);
    assert_eq!(line["balance_zar"], "750.00");
    assert_eq!(report["total_zar"], "750.00");

    let issued = (shop_date(Utc::now()) - Days::new(40)).to_string();
    let customer = create_customer(&owner, "Overdue Partial Customer").await;
    let overdue = create_invoice(&owner, &customer, &issued, "500.00", "Desk").await;
    assert_eq!(overdue["total_inc_vat"], "575.00");
    pay(&owner, &overdue, "200.00", &issued).await.expect(201);

    let crm = owner
        .get(&format!("/api/v1/customers/{customer}"))
        .await
        .expect(200);
    assert_eq!(crm["open_invoices_count"], 1);
    assert_eq!(crm["overdue_invoices_count"], 1);
    assert_eq!(crm["open_invoices_zar"], "375.00");
    assert_eq!(crm["overdue_invoices_zar"], "375.00");
}

#[actix_web::test]
async fn test_bank_suggestion_matches_the_partial_amount() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let invoice = invoice(&owner, "Bank Partial Customer", "2026-09-01", "1000.00").await;
    let payment = pay(&owner, &invoice, "400.00", "2026-09-02")
        .await
        .expect(201);

    let csv = "Date,Description,Reference,Amount
2026-09-02,Part payment,REF001,400.00
2026-09-02,Full invoice,REF002,1150.00
";
    let statement = upload(&owner, csv).await;
    let lines = list(&statement["lines"]);
    assert_eq!(lines[0]["suggested_payment_id"], payment["id"]);
    assert_eq!(lines[1]["suggested_payment_id"], Value::Null);

    let matched = owner
        .post(
            &format!("{}/match", line_path(&statement, 0)),
            json!({"payment_id": payment["id"]}),
        )
        .await
        .expect(200);
    assert_eq!(matched["matched_payment_id"], payment["id"]);
}

#[actix_web::test]
async fn test_partial_bill_payments_post_only_the_cleared_slice() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let bill = usd_bill(&owner, "Partial FX Supplier").await;
    assert_eq!(bill["payment_status"], "unpaid");
    assert_eq!(bill["balance_foreign"], "100.00");
    let first = pay_bill(&owner, &bill, "40.00", "19.00").await.expect(201);
    assert_eq!(first["amount_zar"], "760.00");
    assert_eq!(first["fx_gain_loss_zar"], "-40.00");
    assert_eq!(
        payment_lines(&app, &first["id"]),
        [
            ["1100", "0.00", "760.00"],
            ["2100", "720.00", "0.00"],
            ["6100", "40.00", "0.00"],
        ]
    );

    let detail = bill_detail(&owner, &bill).await;
    assert_eq!(detail["amount_paid_foreign"], "40.00");
    assert_eq!(detail["balance_foreign"], "60.00");
    assert_eq!(detail["amount_paid_zar"], "720.00");
    assert_eq!(detail["balance_zar"], "1080.00");
    assert_eq!(detail["payment_status"], "partially_paid");

    let over = pay_bill(&owner, &bill, "60.01", "17.00").await;
    assert_eq!(over.status(), 400);
    let number = bill["bill_number"].as_str().unwrap();
    assert_eq!(
        over.detail(),
        format!("Payment is more than the USD 60.00 still owing on {number}.")
    );

    let second = pay_bill(&owner, &bill, "60.00", "17.00").await.expect(201);
    assert_eq!(second["amount_zar"], "1020.00");
    assert_eq!(second["fx_gain_loss_zar"], "60.00");
    assert_eq!(
        payment_lines(&app, &second["id"]),
        [
            ["1100", "0.00", "1020.00"],
            ["2100", "1080.00", "0.00"],
            ["6100", "0.00", "60.00"],
        ]
    );

    let settled = bill_detail(&owner, &bill).await;
    assert_eq!(settled["payment_status"], "paid");
    assert_eq!(settled["balance_foreign"], "0.00");
    assert_eq!(settled["balance_zar"], "0.00");
    assert_eq!(settled["amount_paid_zar"], "1800.00");
    assert_eq!(account_balances(&owner).await["2100"], "0.00");
}

#[actix_web::test]
async fn test_zar_bill_accepts_a_partial_payment() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let bill = supplier_bill(&owner, "Local Partial Supplier", "ZAR", "50.00", json!({})).await;
    let payment = json!({
        "direction": "out",
        "bill_id": bill["id"],
        "amount": "20.00",
        "currency": "ZAR",
        "paid_on": "2026-09-04",
    });
    let payment = owner.post(PAYMENTS, payment).await.expect(201);
    assert_eq!(payment["fx_gain_loss_zar"], "0.00");
    let detail = bill_detail(&owner, &bill).await;
    assert_eq!(detail["payment_status"], "partially_paid");
    assert_eq!(detail["balance_zar"], "30.00");
    assert_eq!(detail["balance_foreign"], "30.00");
}
