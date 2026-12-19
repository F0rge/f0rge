//! Imported source history cannot become live debt or reconstructed correspondence.

use std::collections::BTreeSet;

use actix_web::http::Method;
use firstout_backend::application::ports::Storage;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, TestApp,
    factories::{
        bills::imported_bill,
        invoices::{free_line, imported_invoice, issue_invoice},
        parties::{create_party, create_zar_supplier},
        purchasing::MINIMAL_PDF,
        values::{dec, decimal, text},
    },
};

fn journal_count(app: &TestApp) -> Value {
    app.value(
        "SELECT to_jsonb(count(*)) AS value FROM journal_entries",
        &[],
    )
}

async fn search(owner: &Client, path: &str, pairs: &[(&str, &str)]) -> Value {
    let request = owner.request(Method::GET, path).query(pairs);
    request.send().await.expect(200)
}

fn set<'a>(rows: &'a Value, field: &str) -> BTreeSet<&'a str> {
    let rows = rows.as_array().unwrap();
    rows.iter().map(|row| text(&row[field])).collect()
}

#[actix_web::test]
async fn test_archive_api_history_readable_but_live_debt_and_reconstructed_pdf_are_blocked() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = create_party(
        &owner,
        "customers",
        json!({"name": "Source history customer", "email": "history@example.com"}),
    )
    .await;
    let supplier = create_zar_supplier(&owner, "Source history supplier").await;
    let live_invoice = issue_invoice(
        &owner,
        text(&customer["id"]),
        "2026-11-14",
        json!([free_line("Current sale", 1, "100")]),
    )
    .await;
    assert_eq!(live_invoice["is_archive"], false);
    let bill_data = |reference: &str| {
        json!({
            "supplier_id": supplier,
            "supplier_ref": reference,
            "issue_date": "2026-11-14",
            "currency": "ZAR",
            "lines": [{"description": "Current purchase", "qty": 1, "unit_amount": "200"}],
        })
    };
    let live_bill = owner
        .post("/api/v1/bills", bill_data("CURRENT"))
        .await
        .expect(201);
    assert_eq!(live_bill["is_archive"], false);
    assert_eq!(live_bill["fx_rate_known"], true);

    let journal_before = journal_count(&app);
    let invoice = imported_invoice(
        &app,
        "SOURCE-HISTORY-INV",
        text(&customer["id"]),
        "Source invoice line",
        ["200", "30", "230"],
    );
    let bills = [1, 2].map(|month| {
        let number = format!("CIN7-SOURCE-HISTORY-{month}");
        imported_bill(&app, &number, &supplier, "ORIGINAL-REF", month)
    });
    assert_eq!(journal_count(&app), journal_before);

    let invoices = owner.get("/api/v1/invoices").await.expect(200);
    let purchases = owner.get("/api/v1/bills").await.expect(200);
    assert_eq!(
        set(&invoices["items"], "id"),
        BTreeSet::from([text(&live_invoice["id"])])
    );
    assert_eq!(
        set(&purchases["items"], "id"),
        BTreeSet::from([text(&live_bill["id"])])
    );
    assert_eq!(
        search(&owner, "/api/v1/invoices", &[("q", "SOURCE-HISTORY")]).await["total"],
        0
    );
    assert_eq!(
        search(&owner, "/api/v1/bills", &[("q", "ORIGINAL-REF")]).await["total"],
        0
    );
    let detail = owner
        .get(&format!("/api/v1/invoices/{invoice}"))
        .await
        .expect(200);
    assert_eq!(detail["is_archive"], true);
    assert_eq!(detail["payment_status"], "unknown");
    assert_eq!(decimal(&detail["total_inc_vat"]), dec("230.00"));
    assert_eq!(decimal(&detail["lines"][0]["ex_vat"]), dec("200.00"));
    let bill_path = format!("/api/v1/bills/{}", bills[0]);
    let bill_detail = owner.get(&bill_path).await.expect(200);
    assert_eq!(bill_detail["is_archive"], true);
    assert_eq!(bill_detail["payment_status"], "unknown");
    assert_eq!(bill_detail["fx_rate_known"], false);
    assert_eq!(decimal(&bill_detail["amount_foreign"]), dec("115.00"));
    assert_eq!(bill_detail["lines"][0]["qty"], 4.576);

    let sales_history = search(
        &owner,
        "/api/v1/history/sales",
        &[("q", "SOURCE-HISTORY-INV")],
    )
    .await;
    let purchase_history = search(
        &owner,
        "/api/v1/history/purchases",
        &[("q", "ORIGINAL-REF")],
    )
    .await;
    assert_eq!(sales_history["total"], 1);
    assert_eq!(
        decimal(&sales_history["items"][0]["inc_vat"]),
        dec("230.00")
    );
    assert_eq!(purchase_history["total"], 2);
    assert_eq!(
        set(&purchase_history["items"], "bill_number"),
        BTreeSet::from(["ORIGINAL-REF"])
    );
    for row in purchase_history["items"].as_array().unwrap() {
        assert_eq!(row.get("bill_amount_zar"), Some(&Value::Null));
        assert_eq!(row["fx_rate_known"], false);
        assert_eq!(row.get("unit_amount"), Some(&Value::Null));
        assert_eq!(decimal(&row["amount_foreign"]), dec("115.00"));
    }
    let as_of = [("as_of", "2026-11-14")];
    let ar = search(&owner, "/api/v1/reports/aged-ar", &as_of).await;
    let ap = search(&owner, "/api/v1/reports/aged-ap", &as_of).await;
    assert_eq!(
        set(&ar["lines"], "document_number"),
        BTreeSet::from([text(&live_invoice["invoice_number"])])
    );
    assert_eq!(
        set(&ap["lines"], "document_number"),
        BTreeSet::from([text(&live_bill["bill_number"])])
    );

    let attachments = format!("{bill_path}/attachments");
    let upload = owner
        .request(Method::POST, &attachments)
        .multipart(&[], &[("file", "new.pdf", "application/pdf", MINIMAL_PDF)]);
    assert_eq!(upload.send().await.status(), 409);
    let imported = owner.get(&bill_path).await.json();
    assert_eq!(imported["attachments"], json!([]));
    // A retained original attachment is still available without reconstructing it.
    let attachment = Uuid::new_v4().to_string();
    let storage_key = app
        .fakes()
        .storage
        .save(app.team_id(), "synthetic/source-original.pdf", MINIMAL_PDF)
        .unwrap();
    app.sql(
        "INSERT INTO bill_attachments (id, bill_id, storage_key, filename, content_type, uploaded_at)
         VALUES ($1::uuid, $2::uuid, $3, 'source-original.pdf', 'application/pdf', now())",
        &[&attachment, &bills[0], &storage_key],
    );
    let original_path = format!("{attachments}/{attachment}");
    let original = owner.get(&original_path).await;
    assert_eq!(original.status(), 200);
    assert_eq!(original.bytes(), MINIMAL_PDF);
    assert_eq!(owner.delete(&original_path).await.status(), 409);

    // Archive references do not participate in the live invoice uniqueness rule.
    let followup = owner
        .post("/api/v1/bills", bill_data("ORIGINAL-REF"))
        .await
        .expect(201);
    assert_eq!(followup["is_archive"], false);
    let duplicate = owner.post("/api/v1/bills", bill_data("ORIGINAL-REF")).await;
    assert_eq!(duplicate.status(), 409);
}
