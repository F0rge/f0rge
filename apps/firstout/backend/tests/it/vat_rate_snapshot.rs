//! Firstout ADR 0003: a sale document keeps the VAT rate it was computed at.
//!
//! Each test makes a document at the team's 15%, changes the setting to 16%, and shows that
//! reprints, credit notes, conversions and layby completion stay at the stored 15%, while a
//! new document takes 16%.

use serde_json::{Value, json};

use super::ledger_credit_notes::sofa_invoice;
use crate::support::{
    Client, TestApp,
    factories::{
        customers::create_customer,
        invoices::create_invoice,
        ledger::{id_of, post_empty},
        purchasing::receive,
        skus::set_retail_price,
        stock::stocked_at_bedford,
        values::{dec, decimal},
        vat201::set_vat_rate,
    },
    pdf,
};

async fn change_rate(owner: &Client, rate: &str) {
    let settings = owner
        .patch("/api/v1/settings", json!({"vat_rate": rate}))
        .await
        .expect(200);
    assert_eq!(decimal(&settings["vat_rate"]), dec(rate));
}

async fn printed(client: &Client, document: &str, record: &Value) -> String {
    let path = format!("/api/v1/{document}/{}/pdf", id_of(record));
    let pdf = client.get(&path).await;
    assert_eq!(pdf.status(), 200);
    pdf::text(pdf.bytes())
}

#[actix_web::test]
async fn test_reprint_and_credit_note_keep_the_invoice_rate() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let invoice = sofa_invoice(&owner).await; // R2000.00 ex VAT
    assert_eq!(decimal(&invoice["vat_rate"]), dec("0.15"));
    assert_eq!(invoice["vat_amount"], "300.00");

    change_rate(&owner, "0.16").await;

    let reprint = printed(&owner, "invoices", &invoice).await;
    assert!(
        reprint.contains("VAT (15%)") && !reprint.contains("16%"),
        "{reprint}"
    );

    let credit = owner
        .post(
            "/api/v1/credit-notes",
            json!({"invoice_id": invoice["id"], "reason": "Returned"}),
        )
        .await
        .expect(201);
    assert_eq!(decimal(&credit["vat_rate"]), dec("0.15"));
    assert_eq!(credit["vat_amount"], "300.00");
    let credit_text = printed(&owner, "credit-notes", &credit).await;
    assert!(credit_text.contains("VAT (15%)"), "{credit_text}");

    // A new document takes the new rate.
    let customer = invoice["customer_id"].as_str().unwrap();
    let fresh = create_invoice(&owner, customer, "2026-09-02", "2000.00", "Sofa").await;
    assert_eq!(decimal(&fresh["vat_rate"]), dec("0.16"));
    assert_eq!(fresh["vat_amount"], "320.00");
    assert_eq!(fresh["total_inc_vat"], "2320.00");
    let fresh_text = printed(&owner, "invoices", &fresh).await;
    assert!(fresh_text.contains("VAT (16%)"), "{fresh_text}");
}

#[actix_web::test]
async fn test_quote_to_order_to_invoice_keeps_the_quote_rate() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let item = receive(&app, &owner, "VAT-SNAP-QT", 1, "Kramerville").await;
    set_retail_price(&owner, id_of(&item), "1000.00").await;
    let customer = owner
        .post(
            "/api/v1/customers",
            json!({"name": "VAT snapshot quote", "customer_type": "retail"}),
        )
        .await
        .expect(201);
    let quote = owner
        .post(
            "/api/v1/quotes",
            json!({"customer_id": customer["id"], "lines": [{"sku_id": item["id"], "qty": 1}]}),
        )
        .await
        .expect(201);
    assert_eq!(decimal(&quote["vat_rate"]), dec("0.15"));

    change_rate(&owner, "0.16").await;

    let location_id = app.location_id(&owner, "Kramerville").await;
    let order = owner
        .post(
            &format!("/api/v1/quotes/{}/accept", id_of(&quote)),
            json!({"location_id": location_id, "hold_stock": false}),
        )
        .await
        .expect(200);
    assert_eq!(decimal(&order["vat_rate"]), dec("0.15"));
    assert_eq!(order["vat_amount"], "150.00");

    let invoiced = post_empty(&owner, &format!("/api/v1/orders/{}/invoice", id_of(&order)))
        .await
        .expect(200);
    assert_invoiced_at_15_percent(&owner, &invoiced).await;
}

async fn assert_invoiced_at_15_percent(client: &Client, document: &Value) {
    let invoice_id = document["invoice_id"].as_str().unwrap();
    let invoice = client
        .get(&format!("/api/v1/invoices/{invoice_id}"))
        .await
        .expect(200);
    assert_eq!(decimal(&invoice["vat_rate"]), dec("0.15"));
    assert_eq!(invoice["vat_amount"], "150.00");
    assert_eq!(invoice["total_inc_vat"], "1150.00");
}

#[actix_web::test]
async fn test_layby_completion_invoices_at_the_rate_it_was_concluded_at() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (sku_id, bedford) = stocked_at_bedford(&app, &owner, "VAT-SNAP-LB", 2).await;
    let customer = create_customer(&owner, "Layby Customer").await;
    let till = app.staff("till-s6-lb@example.com", "till").await;
    let layby = till
        .post(
            "/api/v1/laybys",
            json!({
                "customer_id": customer,
                "location_id": bedford,
                "due_date": "2026-12-01",
                "hold_stock": true,
                "deposit_amount": "1150.00",
                "tender": "cash",
                "lines": [{"sku_id": sku_id, "qty": 1}],
            }),
        )
        .await
        .expect(201);
    assert_eq!(decimal(&layby["vat_rate"]), dec("0.15"));

    // The till cannot edit settings, so the rate changes behind it in the database.
    set_vat_rate(&app, "0.16");

    let completed = post_empty(&till, &format!("/api/v1/laybys/{}/complete", id_of(&layby)))
        .await
        .expect(200);
    // SARS 2018 FAQ Q13: the layby's rate, not the one in force at completion.
    assert_invoiced_at_15_percent(&till, &completed).await;
}
