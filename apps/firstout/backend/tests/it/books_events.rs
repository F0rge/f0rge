//! B8 append-only books document history (#569).

use serde_json::{Value, json};

use crate::support::{
    OWNER_EMAIL, TestApp,
    factories::{
        customers::create_customer,
        invoices::create_invoice,
        ledger::{account_ids, id_of, list, manual_body, post_empty},
    },
};

#[actix_web::test]
async fn test_posted_journal_then_void_leaves_two_history_rows() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let accounts = account_ids(&owner).await;
    let created = owner
        .post("/api/v1/journals", manual_body(&accounts, "posted"))
        .await
        .expect(201);
    let journal_id = id_of(&created);
    post_empty(&owner, &format!("/api/v1/journals/{journal_id}/void"))
        .await
        .expect(200);

    let events = owner
        .get(&format!(
            "/api/v1/books-events?document_type=journal&document_id={journal_id}"
        ))
        .await
        .expect(200);
    let rows = list(&events);
    assert_eq!(rows.len(), 2);
    let actions: Vec<&Value> = rows.iter().map(|row| &row["action"]).collect();
    assert_eq!(actions, ["posted", "voided"]);
    assert!(rows.iter().all(|row| row["document_type"] == "journal"));
    assert!(rows.iter().all(|row| row["document_id"] == journal_id));
    assert_eq!(rows[0]["actor_email"], OWNER_EMAIL);

    let edited = owner
        .patch(
            &format!("/api/v1/books-events/{}", id_of(&rows[0])),
            json!({"note": "edited"}),
        )
        .await;
    assert!(matches!(edited.status(), 404 | 405), "{}", edited.status());
}

#[actix_web::test]
async fn test_create_invoice_records_one_created_event() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = create_customer(&owner, "Books Event Customer").await;
    let created = create_invoice(&owner, &customer, "2026-09-01", "1000.00", "Table").await;
    let invoice_id = id_of(&created);

    let events = owner
        .get(&format!(
            "/api/v1/books-events?document_type=invoice&document_id={invoice_id}"
        ))
        .await
        .expect(200);
    let rows = list(&events);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["action"], "created");
    assert_eq!(rows[0]["document_type"], "invoice");
    assert_eq!(rows[0]["document_id"], invoice_id);
    assert_eq!(rows[0]["actor_email"], OWNER_EMAIL);
}
