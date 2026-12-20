//! Document numbering via `document_sequences`.

use std::collections::BTreeSet;

use futures_util::future::join;
use serde_json::{Value, json};

use crate::support::{Client, TestApp, factories::skus::sku};

/// Python calls `DocumentNumberingService.allocate("transfer")` in two sessions. A draft
/// transfer is the request that allocates one, and two at once are two transactions.
#[actix_web::test]
async fn test_concurrent_allocate_does_not_collide() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let item = sku("SEQ-CONCURRENT").create(&owner).await;
    let draft = json!({
        "from_location_id": app.location_id(&owner, "Kramerville").await,
        "to_location_id": app.location_id(&owner, "Bedfordview").await,
        "lines": [{"sku_id": item["id"], "qty": 1}],
    });
    let allocate = || owner.post("/api/v1/transfers", draft.clone());
    let (first, second) = join(allocate(), allocate()).await;
    let (first, second) = (first.expect(201), second.expect(201));
    let number = |transfer: &Value| transfer["transfer_number"].as_str().unwrap().to_owned();
    assert_ne!(number(&first), number(&second));
    assert_eq!(
        BTreeSet::from([number(&first), number(&second)]),
        BTreeSet::from(["TRF-0001".to_owned(), "TRF-0002".to_owned()])
    );
}

async fn invoice(owner: &Client, customer: &Value, date: &str, item: &str, price: &str) -> Value {
    let body = json!({
        "customer_id": customer["id"],
        "issue_date": date,
        "lines": [{"description": item, "qty": 1, "unit_ex_vat": price}],
    });
    owner.post("/api/v1/invoices", body).await.expect(201)
}

#[actix_web::test]
async fn test_prefix_change_uses_new_prefix_on_next_invoice() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = owner
        .post("/api/v1/customers", json!({"name": "Prefix Customer"}))
        .await
        .expect(201);

    let first = invoice(&owner, &customer, "2026-09-01", "Chair", "100.00").await;
    assert_eq!(first["invoice_number"], "INV-0001");

    owner
        .patch(
            "/api/v1/settings",
            json!({"document_sequences": [{"doc_type": "invoice", "prefix": "TAX"}]}),
        )
        .await
        .expect(200);

    let second = invoice(&owner, &customer, "2026-09-02", "Table", "200.00").await;
    assert_eq!(second["invoice_number"], "TAX-0002");
    // The first keeps the number it was issued with.
    let path = format!("/api/v1/invoices/{}", first["id"].as_str().unwrap());
    assert_eq!(
        owner.get(&path).await.expect(200)["invoice_number"],
        "INV-0001"
    );
}
