//! S6 tax invoice tests.

use serde_json::json;

use crate::support::{
    TestApp,
    factories::{
        customers::create_customer,
        invoices::create_invoice,
        ledger::{account_balances, id_of},
        skus::{set_retail_price, sku},
    },
};

/// The text of each page as pypdf's `extract_text` gives it: one line per drawn string.
// harness: proposed `support::pdf::pages(&[u8]) -> Vec<String>`. Every PDF test of lane
// t-books reads through here; see "Harness needs" in its notes.
pub fn pdf_pages(pdf: &[u8]) -> Vec<String> {
    panic!(
        "the harness cannot read PDFs yet: call support::pdf::pages here ({} bytes)",
        pdf.len()
    )
}

/// Python's `_pdf_text`: the pages joined by a line break.
pub fn pdf_text(pdf: &[u8]) -> String {
    pdf_pages(pdf).join("\n")
}

/// Python's `tests/pdf_fixture.py::assert_pdf_openable`.
#[track_caller]
pub fn assert_pdf_openable(pdf: &[u8]) {
    let marker = b"startxref";
    assert!(
        pdf.starts_with(b"%PDF") && pdf.windows(marker.len()).any(|part| part == marker),
        "PDF missing %PDF header or startxref"
    );
}

#[actix_web::test]
async fn test_create_invoice_posts_journal_and_pdf() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = create_customer(&owner, "Invoice Customer").await;
    let body = create_invoice(&owner, &customer, "2026-09-01", "1000.00", "Dining table").await;
    assert_eq!(body["invoice_number"], "INV-0001");
    assert_eq!(body["subtotal_ex_vat"], "1000.00");
    assert_eq!(body["vat_amount"], "150.00");
    assert_eq!(body["total_inc_vat"], "1150.00");
    assert_eq!(body["balance"], "1150.00");

    let balances = account_balances(&owner).await;
    assert_eq!(balances["1200"], "1150.00");
    assert_eq!(balances["4000"], "-1000.00");
    assert_eq!(balances["2200"], "-150.00");

    let pdf = owner
        .get(&format!("/api/v1/invoices/{}/pdf", id_of(&body)))
        .await;
    assert_eq!(pdf.status(), 200);
    assert_eq!(pdf.header("content-type"), Some("application/pdf"));
    assert_pdf_openable(pdf.bytes());
    let text = pdf_text(pdf.bytes());
    for wanted in ["INV-0001", "150.00", "1150.00", "Tax invoice"] {
        assert!(text.contains(wanted), "{wanted} not in {text}");
    }
}

#[actix_web::test]
async fn test_invoice_pdf_generated_carton_text() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let bedford = app.location_id(&owner, "Bedfordview").await;
    let item = sku("INV-CARTON-SOFA")
        .with("name", "Invoice carton sofa")
        .with("design", "Invoice carton")
        .with("fabric", "Velvet")
        .with("carton_count", 3)
        .with("opening_location_id", bedford.as_str())
        .with("opening_qty", 2)
        .with("opening_unit_cost_zar", "1000.00")
        .create(&owner)
        .await;
    set_retail_price(&owner, id_of(&item), "5000.00").await;

    let till = app.staff("till-po@example.com", "till").await;
    let sale = till
        .post(
            "/api/v1/till/sales",
            json!({
                "location_id": bedford,
                "lines": [{"sku_id": item["id"], "qty": 2}],
                "tender": "cash",
            }),
        )
        .await
        .expect(201);

    // Python fetches this with the till session it signed in last.
    let invoice_id = sale["invoice_id"].as_str().unwrap();
    let pdf = till
        .get(&format!("/api/v1/invoices/{invoice_id}/pdf"))
        .await;
    assert_eq!(pdf.status(), 200);
    let text = pdf_text(pdf.bytes());
    assert!(text.contains("Ships in 6 cartons"), "{text}");
}
