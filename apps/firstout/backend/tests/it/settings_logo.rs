//! Company logo upload and PDF embedding.

use actix_web::http::Method;
use serde_json::{Value, json};

use crate::{
    document_template::{pdf_page_count, pdf_text},
    support::{Client, TestApp},
};

/// 40 by 30 pixels of one colour.
const TINY_JPEG: &[u8] = include_bytes!("fixtures/logo.jpg");

async fn printed(owner: &Client, customer: &Value, date: &str, item: &str, price: &str) -> Vec<u8> {
    let body = json!({
        "customer_id": customer["id"],
        "issue_date": date,
        "lines": [{"description": item, "qty": 1, "unit_ex_vat": price}],
    });
    let invoice = owner.post("/api/v1/invoices", body).await.expect(201);
    let path = format!("/api/v1/invoices/{}/pdf", invoice["id"].as_str().unwrap());
    let pdf = owner.get(&path).await;
    assert_eq!(pdf.status(), 200, "{}", pdf.text());
    pdf.bytes().to_vec()
}

#[actix_web::test]
async fn test_invoice_pdf_ok_with_and_without_logo() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = owner
        .post("/api/v1/customers", json!({"name": "Invoice Customer"}))
        .await
        .expect(201);
    let without = printed(&owner, &customer, "2026-09-01", "Table", "1000.00").await;
    assert!(!pdf_text(&without).is_empty());

    let upload = owner
        .request(Method::POST, "/api/v1/settings/logo")
        .multipart(&[], &[("logo", "logo.jpg", "image/jpeg", TINY_JPEG)])
        .send()
        .await;
    assert_eq!(upload.status(), 200, "{}", upload.text());

    let with_logo = printed(&owner, &customer, "2026-09-02", "Chair", "500.00").await;
    assert!(pdf_page_count(&with_logo) > 0);
}
