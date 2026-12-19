//! Company logo upload and PDF embedding.

use actix_web::http::Method;
use serde_json::{Value, json};

use crate::support::{Client, TestApp, pdf};

/// 40 by 30 pixels of one colour.
const TINY_JPEG: &[u8] = include_bytes!("fixtures/logo.jpg");

#[actix_web::test]
async fn multipart_logo_uses_the_last_scalar_part() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let path = "/api/v1/settings/logo";
    let jpeg = ("logo", "correct.jpg", "image/jpeg", TINY_JPEG);
    let invalid = (
        "logo",
        "invalid.txt",
        "text/plain",
        b"not an image".as_slice(),
    );
    owner
        .request(Method::POST, path)
        .multipart(&[("extra", "ignored")], &[invalid, jpeg])
        .send()
        .await
        .expect(200);
    assert_eq!(
        owner.get(path).await.header("content-type"),
        Some("image/jpeg")
    );
    let invalid_last = owner
        .request(Method::POST, path)
        .multipart(&[], &[jpeg, invalid])
        .send()
        .await;
    assert_eq!(
        invalid_last.expect(400)["detail"],
        "Logo must be JPEG or PNG"
    );
}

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
    assert!(!pdf::text(&without).is_empty());

    let upload = owner
        .request(Method::POST, "/api/v1/settings/logo")
        .multipart(&[], &[("logo", "logo.jpg", "image/jpeg", TINY_JPEG)])
        .send()
        .await;
    assert_eq!(upload.status(), 200, "{}", upload.text());

    let with_logo = printed(&owner, &customer, "2026-09-02", "Chair", "500.00").await;
    assert!(!pdf::pages(&with_logo).is_empty());
}
