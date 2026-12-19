//! S6 payment tests including FX gain/loss.

use actix_web::http::Method;
use serde_json::{Value, json};

use super::ledger_invoices::{assert_pdf_openable, pdf_text};
use crate::support::{
    Client, TestApp,
    factories::{
        customers::create_customer,
        invoices::create_invoice,
        ledger::{account_balances, account_ids, id_of},
    },
};

const PAYMENTS: &str = "/api/v1/payments";

async fn customer_invoice(owner: &Client) -> Value {
    let customer = create_customer(owner, "Pay Customer").await;
    create_invoice(owner, &customer, "2026-09-01", "1000.00", "Desk").await
}

async fn usd_bill(owner: &Client) -> Value {
    let supplier = owner
        .post(
            "/api/v1/suppliers",
            json!({"name": "FX Supplier", "default_currency": "USD"}),
        )
        .await
        .expect(201);
    owner
        .post(
            "/api/v1/bills",
            json!({
                "supplier_id": supplier["id"],
                "supplier_ref": "FX-1",
                "issue_date": "2026-09-01",
                "currency": "USD",
                "fx_to_zar": "18.00",
                "lines": [{"description": "Factory invoice", "qty": 1, "unit_amount": "100.00"}],
            }),
        )
        .await
        .expect(201)
}

fn receipt(invoice: &Value) -> Value {
    json!({
        "direction": "in",
        "invoice_id": invoice["id"],
        "amount": "1150.00",
        "currency": "ZAR",
        "paid_on": "2026-09-02",
    })
}

async fn pay_bill(owner: &Client, bill: &Value, fx_to_zar: &str, paid_on: &str) -> Value {
    let body = json!({
        "direction": "out",
        "bill_id": bill["id"],
        "amount": "100.00",
        "currency": "USD",
        "fx_to_zar": fx_to_zar,
        "paid_on": paid_on,
    });
    owner.post(PAYMENTS, body).await.expect(201)
}

#[actix_web::test]
async fn test_payment_in_clears_ar() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let invoice = customer_invoice(&owner).await;
    let payment = owner.post(PAYMENTS, receipt(&invoice)).await.expect(201);
    assert_eq!(payment["payment_number"], "PAY-0001");
    assert_eq!(payment["fx_gain_loss_zar"], "0.00");

    let balances = account_balances(&owner).await;
    assert_eq!(balances["1200"], "0.00");
    assert_eq!(balances["1100"], "1150.00");
}

#[actix_web::test]
async fn test_payment_in_pdf() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let invoice = customer_invoice(&owner).await;
    let payment = owner.post(PAYMENTS, receipt(&invoice)).await.expect(201);
    assert_eq!(payment["payment_number"], "PAY-0001");

    let pdf = owner
        .get(&format!("{PAYMENTS}/{}/pdf", id_of(&payment)))
        .await;
    assert_eq!(pdf.status(), 200);
    assert_eq!(pdf.header("content-type"), Some("application/pdf"));
    assert_pdf_openable(pdf.bytes());
    let text = pdf_text(pdf.bytes());
    let invoice_number = invoice["invoice_number"].as_str().unwrap();
    for wanted in [
        "Payment receipt",
        "PAY-0001",
        "1150.00",
        invoice_number,
        "Received",
    ] {
        assert!(text.contains(wanted), "{wanted} not in {text}");
    }
}

#[actix_web::test]
async fn test_payment_out_fx_loss() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let bill = usd_bill(&owner).await;
    let balances = account_balances(&owner).await;
    assert_eq!(balances["1300"], "1800.00");
    assert_eq!(balances["2100"], "-1800.00");

    let payment = pay_bill(&owner, &bill, "19.00", "2026-09-03").await;
    assert_eq!(payment["amount_zar"], "1900.00");
    assert_eq!(payment["fx_gain_loss_zar"], "-100.00");

    let balances = account_balances(&owner).await;
    assert_eq!(balances["2100"], "0.00");
    assert_eq!(balances["1100"], "-1900.00");
    assert_eq!(balances["6100"], "100.00");
}

#[actix_web::test]
async fn test_payment_out_fx_gain() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let bill = usd_bill(&owner).await;
    let payment = pay_bill(&owner, &bill, "17.00", "2026-09-04").await;
    assert_eq!(payment["amount_zar"], "1700.00");
    assert_eq!(payment["fx_gain_loss_zar"], "100.00");

    let balances = account_balances(&owner).await;
    assert_eq!(balances["2100"], "0.00");
    assert_eq!(balances["1100"], "-1700.00");
    assert_eq!(balances["6100"], "-100.00");
}

#[actix_web::test]
async fn test_manual_cash_payment_matches_only_the_selected_account() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let invoice = customer_invoice(&owner).await;
    let accounts = account_ids(&owner).await;
    let cash_into = |code: &str| {
        let mut body = receipt(&invoice);
        body["tender"] = json!("cash");
        body["bank_account_id"] = json!(accounts[code]);
        body
    };
    let rejected = owner.post(PAYMENTS, cash_into("4000")).await;
    assert_eq!(rejected.status(), 400);
    assert_eq!(rejected.detail(), "Choose an active bank or cash account.");

    let paid = owner.post(PAYMENTS, cash_into("1120")).await.expect(201);
    assert_eq!(paid["bank_account_code"], "1120");

    let csv: &[u8] = b"Date,Description,Reference,Amount\n2026-09-02,Cash received,C1,1150.00\n";
    for (code, expected) in [("1100", 400), ("1120", 200)] {
        let statement = owner
            .request(Method::POST, "/api/v1/bank-imports")
            .multipart(
                &[("account_id", &accounts[code])],
                &[("file", "statement.csv", "text/csv", csv)],
            )
            .send()
            .await
            .expect(201);
        let matched = owner
            .post(
                &format!(
                    "/api/v1/bank-imports/{}/lines/{}/match",
                    id_of(&statement),
                    id_of(&statement["lines"][0])
                ),
                json!({"payment_id": paid["id"]}),
            )
            .await;
        assert_eq!(matched.status(), expected, "{}", matched.text());
        if expected == 400 {
            assert_eq!(
                matched.detail(),
                "Payment is not posted to this bank account"
            );
        }
    }
}
