//! S6 credit note tests.

use serde_json::{Value, json};

use super::ledger_invoices::{assert_pdf_openable, pdf_text};
use crate::support::{
    Client, TestApp,
    factories::{
        customers::create_customer,
        invoices::create_invoice,
        ledger::{account_balances, id_of},
    },
};

const CREDIT_NOTES: &str = "/api/v1/credit-notes";

/// Python's `_create_invoice` of this file: one sofa at R2000.00 ex VAT.
pub async fn sofa_invoice(owner: &Client) -> Value {
    let customer = create_customer(owner, "CN Customer").await;
    create_invoice(owner, &customer, "2026-09-01", "2000.00", "Sofa").await
}

#[actix_web::test]
async fn test_credit_note_reverses_invoice() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let invoice = sofa_invoice(&owner).await;
    let body = json!({"invoice_id": invoice["id"], "reason": "Returned"});
    let note = owner.post(CREDIT_NOTES, body).await.expect(201);
    assert_eq!(note["credit_note_number"], "CN-0001");
    assert_eq!(note["total_inc_vat"], invoice["total_inc_vat"]);
    assert!(note["total_inc_vat"].is_string());

    let balances = account_balances(&owner).await;
    for code in ["1200", "4000", "2200"] {
        assert_eq!(balances[code], "0.00", "{code}");
    }
}

#[actix_web::test]
async fn test_duplicate_credit_note_conflict() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let invoice = sofa_invoice(&owner).await;
    let body = json!({"invoice_id": invoice["id"]});
    owner.post(CREDIT_NOTES, body.clone()).await.expect(201);
    assert_eq!(owner.post(CREDIT_NOTES, body).await.status(), 409);
}

#[actix_web::test]
async fn test_credit_note_pdf() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let invoice = sofa_invoice(&owner).await;
    let body = json!({"invoice_id": invoice["id"], "reason": "Returned"});
    let note = owner.post(CREDIT_NOTES, body).await.expect(201);

    let pdf = owner
        .get(&format!("{CREDIT_NOTES}/{}/pdf", id_of(&note)))
        .await;
    assert_eq!(pdf.status(), 200);
    assert_eq!(pdf.header("content-type"), Some("application/pdf"));
    assert_pdf_openable(pdf.bytes());
    let text = pdf_text(pdf.bytes());
    let invoice_number = invoice["invoice_number"].as_str().unwrap();
    for wanted in ["Credit note", "CN-0001", invoice_number, "Returned"] {
        assert!(text.contains(wanted), "{wanted} not in {text}");
    }
}
