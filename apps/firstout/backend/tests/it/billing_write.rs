//! Billing's HTTP transaction boundaries and customer documents with the real database.

use std::sync::Arc;

use actix_web::http::Method;
use diesel::{
    Connection, PgConnection, RunQueryDsl, connection::SimpleConnection, sql_query,
    sql_types::Uuid as SqlUuid,
};
use firstout_backend::{
    app::InProcess,
    application::ports::{BoundedFile, Storage},
    domain::error::{Error, Result},
    infrastructure::db::Db,
    state::AppState,
};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, OWNER_EMAIL, TestApp,
    factories::{customers::create_customer, invoices::invoice_body, rows::insert},
    pdf,
};

async fn paid_invoice_body(app: &TestApp, owner: &Client) -> Value {
    app.fakes().clock.freeze("2026-10-15T08:00:00Z");
    let customer = create_customer(owner, "Billing Boundary Fixture").await;
    let mut body = invoice_body(&customer, "2026-10-15", "100.00", "Assembly");
    body["payment"] = json!({"tender": "eft", "paid_on": "2026-10-15"});
    body
}

#[actix_web::test]
async fn invoice_and_credit_pdfs_keep_staff_list_names_private() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = create_customer(&owner, "Document privacy fixture").await;
    // A missing full stop on a staff-only note may resemble a complete public fallback.
    for (reference, warning, public) in [
        (
            Some("A 1"),
            "No price in Rates for tier. Confidential for A 1. Wholesale price is missing for A 1; using Retail price",
            Some("Wholesale price is missing for A 1; using Retail price"),
        ),
        (
            None,
            "No price in Rates for tier. Wholesale price is missing for Internal for A-1; using Retail price",
            None,
        ),
        (
            Some("A-1; using Retail price"),
            "No price in Rates for Internal for A-1. Wholesale price is missing for Internal for A-1; using Retail price",
            None,
        ),
        (
            Some("NEW"),
            "No price in Confidential for OLD. Decorator price is missing for NEW. Wholesale price is missing for OLD. Decorator price is missing for NEW; using Retail price",
            None,
        ),
        (
            Some("B.5. Decorator price is missing for B"),
            "No price in Confidential for B.5. Decorator price is missing for B. Wholesale price is missing for B.5. Decorator price is missing for B; using Retail price",
            Some(
                "Wholesale price is missing for B.5. Decorator price is missing for B; using Retail price",
            ),
        ),
        (
            Some("A. Decorator price is missing for B"),
            "No price in Confidential for A. Decorator price is missing for B. Wholesale price is missing for A. Decorator price is missing for B; using Retail price",
            Some(
                "Wholesale price is missing for A. Decorator price is missing for B; using Retail price",
            ),
        ),
    ] {
        let mut body = invoice_body(&customer, "2026-10-15", "100.00", "Assembly");
        if let Some(reference) = reference {
            let sku_id = insert(
                &app,
                "skus",
                json!({
                    "our_ref": reference, "our_barcode": format!("B-{reference}"),
                    "name": "Assembly", "design": reference, "fabric": "Oak", "retail_ex_vat": "100.00"
                }),
            );
            body["lines"][0] = json!({"sku_id": sku_id, "qty": 1, "description": "Assembly"});
        }
        let invoice = owner.post("/api/v1/invoices", body).await.expect(201);
        let id = invoice["id"].as_str().unwrap();
        assert_eq!(
            app.sql(
                "UPDATE invoice_lines SET price_warning = $1 WHERE invoice_id = $2::uuid",
                &[warning, id],
            ),
            1
        );
        let detail = owner
            .get(&format!("/api/v1/invoices/{id}"))
            .await
            .expect(200);
        assert_eq!(detail["lines"][0]["price_warning"], warning);

        // Fetch the invoice before crediting it. Reprinting a fully credited
        // invoice with the paid stamp enabled is a separate legacy error case.
        let invoice_pdf = owner.get(&format!("/api/v1/invoices/{id}/pdf")).await;
        let credit = owner
            .post("/api/v1/credit-notes", json!({"invoice_id": id}))
            .await
            .expect(201);
        let credit_id = credit["id"].as_str().unwrap();
        let credit_pdf = owner
            .get(&format!("/api/v1/credit-notes/{credit_id}/pdf"))
            .await;
        for document in [invoice_pdf, credit_pdf] {
            assert_eq!(document.status(), 200);
            let words = pdf::text(document.bytes())
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            assert!(words.contains("Assembly"), "{words}");
            for private in ["No price in", "Rates for tier", "Confidential", "Internal"] {
                assert!(!words.contains(private), "{words}");
            }
            if let Some(expected) = public {
                assert!(words.contains(expected), "{words}");
            } else {
                assert!(!words.contains("price is missing"), "{words}");
                if reference.is_none() {
                    assert!(!words.contains("Retail price"), "{words}");
                }
            }
        }
        assert_eq!(
            app.value(
                "SELECT to_jsonb(price_warning) AS value FROM invoice_lines WHERE invoice_id = $1::uuid",
                &[id],
            ),
            warning
        );
    }
}

#[actix_web::test]
async fn a_failed_invoice_response_keeps_the_invoice_payment_and_postings() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let body = paid_invoice_body(&app, &owner).await;
    // At payment insert the invoice and its lines have been staged. The subsequent
    // posting can proceed, but reloading the invoice's lines will fail.
    app.admin()
        .batch_execute(
            "CREATE FUNCTION test_fail_invoice_reload() RETURNS trigger LANGUAGE plpgsql
         SECURITY DEFINER SET search_path = pg_catalog, public AS $$
         BEGIN REVOKE SELECT ON public.invoice_lines FROM fo_test_app; RETURN NEW; END $$;
         CREATE TRIGGER test_fail_invoice_reload AFTER INSERT ON payments
         FOR EACH ROW EXECUTE FUNCTION test_fail_invoice_reload()",
        )
        .unwrap();
    assert_eq!(owner.post("/api/v1/invoices", body).await.status(), 500);
    app.sql("GRANT SELECT ON invoice_lines TO fo_test_app", &[]);

    let invoices = owner.get("/api/v1/invoices").await.expect(200);
    let invoice = &invoices["items"][0];
    assert_eq!(invoices["total"], 1);
    assert_eq!(invoice["payment_status"], "paid");
    let payments = owner.get("/api/v1/payments").await.expect(200);
    assert_eq!(payments["total"], 1);
    assert_eq!(payments["items"][0]["invoice_id"], invoice["id"]);
    assert_eq!(payments["items"][0]["amount"], "115.00");
    assert_eq!(
        app.value("SELECT to_jsonb(count(*)) AS value FROM journal_entries WHERE document_type IN ('invoice', 'payment')", &[]),
        2
    );
}

#[actix_web::test]
async fn allocation_read_failure_does_not_undo_a_payment() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = create_customer(&owner, "Payment boundary fixture").await;
    let body = invoice_body(&customer, "2026-10-15", "100.00", "Assembly");
    let invoice = owner.post("/api/v1/invoices", body).await.expect(201);
    let payment = json!({
        "direction": "in", "invoice_id": invoice["id"], "paid_on": "2026-10-15",
        "amount": "115.00", "currency": "ZAR", "tender": "eft"
    });

    // A single-invoice payment needs no allocation rows. Only its response reads them.
    app.sql("REVOKE SELECT ON payment_allocations FROM fo_test_app", &[]);
    let response = owner.post("/api/v1/payments", payment).await;
    app.sql("GRANT SELECT ON payment_allocations TO fo_test_app", &[]);
    assert_eq!(response.status(), 500);

    let payments = owner.get("/api/v1/payments").await.expect(200);
    assert_eq!(payments["total"], 1);
    let stored = &payments["items"][0];
    assert_eq!(stored["invoice_id"], invoice["id"]);
    assert_eq!(stored["amount"], "115.00");
    assert_eq!(stored["allocations"], json!([]));
    let invoices = owner.get("/api/v1/invoices").await.expect(200);
    assert_eq!(invoices["items"][0]["balance"], "0.00");
    assert_eq!(invoices["items"][0]["payment_status"], "paid");
    let id = stored["id"].as_str().unwrap();
    assert_eq!(
        app.value(
            "SELECT to_jsonb(count(*)) AS value FROM books_events
             WHERE document_type = 'payment' AND document_id = $1::uuid AND action = 'created'",
            &[id],
        ),
        1
    );
    assert_eq!(
        app.value(
            "SELECT to_jsonb(count(*)) AS value FROM journal_entries
             WHERE document_type = 'payment' AND document_id = $1::uuid",
            &[id],
        ),
        1
    );
}

#[actix_web::test]
async fn the_invoice_and_initial_payment_roll_back_on_a_deferred_write_failure() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let body = paid_invoice_body(&app, &owner).await;
    app.admin()
        .batch_execute(
            "CREATE FUNCTION test_refuse_initial_payment() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN RAISE EXCEPTION 'synthetic deferred payment failure'; END $$;
         CREATE CONSTRAINT TRIGGER test_refuse_initial_payment AFTER INSERT ON payments
         DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION test_refuse_initial_payment()",
        )
        .unwrap();

    assert_eq!(owner.post("/api/v1/invoices", body).await.status(), 500);
    assert_eq!(owner.get("/api/v1/invoices").await.expect(200)["total"], 0);
    assert_eq!(owner.get("/api/v1/payments").await.expect(200)["total"], 0);
    assert_eq!(
        app.value("SELECT to_jsonb(count(*)) AS value FROM journal_entries WHERE document_type IN ('invoice', 'payment')", &[]),
        0
    );
}

#[actix_web::test]
async fn a_failed_bill_response_keeps_the_posted_bill() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let body = bill_body(&owner).await;
    // The attachment list is part of the detail response, even for a newly issued bill.
    app.sql("REVOKE SELECT ON bill_attachments FROM fo_test_app", &[]);
    assert_eq!(owner.post("/api/v1/bills", body).await.status(), 500);
    app.sql("GRANT SELECT ON bill_attachments TO fo_test_app", &[]);

    let bills = owner.get("/api/v1/bills").await.expect(200);
    assert_eq!(bills["total"], 1);
    assert_eq!(bills["items"][0]["approval_status"], "approved");
    assert_eq!(
        app.value(
            "SELECT to_jsonb(count(*)) AS value FROM journal_entries WHERE document_type = 'bill'",
            &[]
        ),
        1
    );
}

#[actix_web::test]
async fn removing_an_attachment_commits_then_deletes_object_then_reads_bill() {
    for refuse_delete in [false, true] {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let bill = owner
            .post("/api/v1/bills", bill_body(&owner).await)
            .await
            .expect(201);
        let id = bill["id"].as_str().unwrap();
        let path = format!("/api/v1/bills/{id}/attachments");
        let attached = owner
            .request(Method::POST, &path)
            .multipart(
                &[],
                &[("file", "bill.pdf", "application/pdf", b"%PDF-1.4 synthetic")],
            )
            .send()
            .await
            .expect(200);
        let attachment = attached["attachments"][0]["id"].as_str().unwrap();

        let mut ports = app.state().ports().clone();
        ports.storage = Arc::new(DeleteBoundary {
            original: ports.storage,
            admin_url: app.admin_url(),
            bill: id.parse().unwrap(),
            attachment: attachment.parse().unwrap(),
            refuse_delete,
        });
        let state = AppState::new(
            app.state().config().clone(),
            ports,
            Db::new(&app.app_url(), 3, None),
        );
        let client = Client::new(InProcess::new(state).await)
            .with_bearer(&app.token_for(OWNER_EMAIL).sign());
        let result = client.delete(&format!("{path}/{attachment}")).await;
        if refuse_delete {
            assert_eq!(result.status(), 500);
            assert_eq!(
                owner.get(&format!("/api/v1/bills/{id}")).await.expect(200)["attachments"],
                json!([])
            );
        } else {
            let bill = result.expect(200);
            assert_eq!(bill["attachments"], json!([]));
            assert_eq!(bill["notes"], "Edited during object deletion");
        }
    }
}

async fn bill_body(owner: &Client) -> Value {
    let supplier = owner
        .post("/api/v1/suppliers", json!({"name": "Boundary Supplier"}))
        .await
        .expect(201);
    json!({"supplier_id": supplier["id"], "supplier_ref": "BOUNDARY-1", "issue_date": "2026-10-15",
           "currency": "ZAR", "lines": [{"description": "Assembly", "qty": 1, "unit_amount": "100.00"}]})
}

struct DeleteBoundary {
    original: Arc<dyn Storage>,
    admin_url: String,
    bill: Uuid,
    attachment: Uuid,
    refuse_delete: bool,
}

impl Storage for DeleteBoundary {
    fn save(&self, tenant: Uuid, path: &str, data: &[u8]) -> Result<String> {
        self.original.save(tenant, path, data)
    }

    fn read(&self, tenant: Uuid, reference: &str) -> Result<Option<Vec<u8>>> {
        self.original.read(tenant, reference)
    }

    fn read_bounded(&self, tenant: Uuid, reference: &str, limit: usize) -> Result<BoundedFile> {
        self.original.read_bounded(tenant, reference, limit)
    }

    fn overwrite(&self, tenant: Uuid, reference: &str, data: &[u8]) -> Result<()> {
        self.original.overwrite(tenant, reference, data)
    }

    fn delete(&self, tenant: Uuid, reference: &str) -> Result<()> {
        let mut conn = PgConnection::establish(&self.admin_url).unwrap();
        let changed = sql_query(
            "UPDATE bills SET notes = 'Edited during object deletion' WHERE id = $1
             AND NOT EXISTS (SELECT id FROM bill_attachments WHERE id = $2)",
        )
        .bind::<SqlUuid, _>(self.bill)
        .bind::<SqlUuid, _>(self.attachment)
        .execute(&mut conn)
        .unwrap();
        assert_eq!(
            changed, 1,
            "the attachment row must be gone before the object is deleted"
        );
        if self.refuse_delete {
            return Err(Error::internal("synthetic object deletion failure"));
        }
        self.original.delete(tenant, reference)
    }

    fn reference(&self, tenant: Uuid, path: &str) -> Result<String> {
        self.original.reference(tenant, path)
    }

    fn presigned_url(&self, tenant: Uuid, reference: &str, seconds: u32) -> Result<Option<String>> {
        self.original.presigned_url(tenant, reference, seconds)
    }
}
