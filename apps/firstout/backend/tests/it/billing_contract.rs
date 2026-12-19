use firstout_backend::app;
use serde_json::json;

use crate::support::{
    TestApp,
    factories::{customers::create_customer, invoices::create_invoice},
};

#[test]
fn billing_downloads_describe_the_bytes_the_routes_return() {
    let contract = serde_json::to_value(app::openapi()).unwrap();
    let routes: [(&str, &[&str]); 4] = [
        ("/api/v1/invoices/{invoice_id}/pdf", &["application/pdf"]),
        (
            "/api/v1/credit-notes/{credit_note_id}/pdf",
            &["application/pdf"],
        ),
        ("/api/v1/payments/{payment_id}/pdf", &["application/pdf"]),
        (
            "/api/v1/bills/{bill_id}/attachments/{attachment_id}",
            &["application/pdf", "image/png", "image/jpeg"],
        ),
    ];
    for (path, media_types) in routes {
        let content = &contract["paths"][path]["get"]["responses"]["200"]["content"];
        for media in media_types {
            let schema = &content[media]["schema"];
            assert_eq!(schema["type"], "string", "{path}, {media}: {schema}");
            assert_eq!(schema["format"], "binary", "{path}, {media}: {schema}");
        }
    }
}

#[actix_web::test]
async fn billing_dtos_enforce_strict_edits_and_accept_both_decimal_forms() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = create_customer(&owner, "Billing Contract Fixture").await;
    let invoice = create_invoice(&owner, &customer, "2026-10-15", "100.00", "Assembly").await;
    let invoice_path = format!("/api/v1/invoices/{}", invoice["id"].as_str().unwrap());

    let refused = owner
        .patch(&invoice_path, json!({"unexpected": true}))
        .await
        .expect(422);
    assert_eq!(refused["detail"][0]["type"], "extra_forbidden");
    assert_eq!(refused["detail"][0]["loc"], json!(["body", "unexpected"]));

    let mut payment = json!({"direction": "in", "invoice_id": invoice["id"], "amount": 10.25,
                             "currency": "ZAR", "paid_on": "2026-10-15", "reference": "x".repeat(201)});
    let refused = owner
        .post("/api/v1/payments", payment.clone())
        .await
        .expect(422);
    assert_eq!(refused["detail"][0]["type"], "string_too_long");
    assert_eq!(refused["detail"][0]["loc"], json!(["body", "reference"]));
    assert_eq!(refused["detail"][0]["ctx"]["max_length"], 200);

    payment["reference"] = json!("x".repeat(200));
    let accepted = owner
        .post("/api/v1/payments", payment.clone())
        .await
        .expect(201);
    assert_eq!(accepted["amount"], "10.25");
    payment["amount"] = json!("10.25");
    let accepted = owner.post("/api/v1/payments", payment).await.expect(201);
    assert_eq!(accepted["amount"], "10.25");
}
