//! Printed and internal notes on till sales and tax invoices.

use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    TestApp,
    factories::{
        stock::stocked_at_bedfordview,
        till::{self, BASKET, HELD, fill_basket, line, stocked},
        values::text,
    },
};

const PRINTED: &str = "Deliver after 10:00. Call on arrival.";
const INTERNAL: &str = "Agreed free re-delivery if the Saturday slot is missed.";

/// The text of every page, Python's `_pdf_text` with pypdf.
// harness: proposed
fn pdf_text(pdf: &[u8]) -> String {
    assert!(pdf.starts_with(b"%PDF"), "not a PDF");
    panic!("the harness has no PDF reader yet: needs support::pdf_text (lopdf)")
}

#[actix_web::test]
async fn test_till_sale_notes_reach_invoice_and_only_printed_note_is_printed() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (sku_id, bedford_id) = stocked_at_bedfordview(&app, &owner, "TILL-NOTES-1", 1).await;
    let till = app.staff("till-po@example.com", "till").await;
    let sale = till
        .post(
            "/api/v1/till/sales",
            json!({
                "location_id": bedford_id,
                "lines": [{"sku_id": sku_id, "qty": 1}],
                "tender": "card",
                "note_printed": format!("  {PRINTED} "),
                "note_internal": INTERNAL,
            }),
        )
        .await
        .expect(201);
    let path = format!("/api/v1/invoices/{}", text(&sale["invoice_id"]));

    // The till role reads the invoice but cannot edit its internal note.
    let denied = till.patch(&path, json!({"note_internal": "x"})).await;
    assert_eq!(denied.status(), 403);

    let invoice = owner.get(&path).await.expect(200);
    assert_eq!(invoice["note_printed"], PRINTED);
    assert_eq!(invoice["note_internal"], INTERNAL);

    let pdf = owner.get(&format!("{path}/pdf")).await;
    assert_eq!(pdf.status(), 200);
    let printed = pdf_text(pdf.bytes());
    let words: Vec<&str> = printed.split_whitespace().collect();
    let printed = words.join(" ");
    assert!(printed.contains("Note"));
    assert!(printed.contains(PRINTED));
    assert!(!printed.contains("Saturday"));

    let updated = owner
        .patch(&path, json!({"note_internal": "Customer prefers email."}))
        .await
        .expect(200);
    assert_eq!(updated["note_internal"], "Customer prefers email.");
    assert_eq!(updated["note_printed"], PRINTED);

    let cleared = owner.patch(&path, json!({"note_internal": " "})).await;
    assert_eq!(cleared.json().get("note_internal"), Some(&Value::Null));

    // The printed note is part of the issued document and is not editable.
    let refused = owner.patch(&path, json!({"note_printed": "changed"})).await;
    assert_eq!(refused.status(), 422);
    let too_long = owner
        .patch(&path, json!({"note_internal": "x".repeat(2001)}))
        .await;
    assert_eq!(too_long.status(), 422);
}

#[actix_web::test]
async fn test_basket_and_held_sale_keep_the_notes() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location = app.location_id(&owner, "Bedfordview").await;
    let sofa = stocked(&owner, "NOTES-HOLD", &location).await;
    let lines = [line(&sofa, 2, "0")];
    let notes = json!({"note_printed": PRINTED, "note_internal": INTERNAL});
    let notes_of = |record: &Value| {
        json!({
            "note_printed": record["note_printed"],
            "note_internal": record["note_internal"],
        })
    };
    let basket = till::basket(&owner, &location).await;
    let extra = [("note_printed", PRINTED), ("note_internal", INTERNAL)];
    let basket = fill_basket(&owner, &basket, &lines, &extra).await;
    assert_eq!(notes_of(&basket), notes);

    let hold = json!({
        "id": Uuid::new_v4(),
        "location_id": location,
        "lines": lines,
        "basket_id": basket["id"],
        "note_printed": PRINTED,
        "note_internal": INTERNAL,
    });
    let held = owner.post(HELD, hold).await.expect(201);
    assert_eq!(notes_of(&held), notes);
    let emptied = till::basket(&owner, &location).await;
    assert_eq!(emptied.get("note_printed"), Some(&Value::Null));
    assert_eq!(emptied.get("note_internal"), Some(&Value::Null));

    let resumed = owner
        .post(
            &format!("{HELD}/{}/resume", text(&held["id"])),
            json!({
                "operation_id": Uuid::new_v4(),
                "location_id": location,
                "version": held["version"],
                "basket_id": basket["id"],
            }),
        )
        .await
        .expect(200);
    assert_eq!(notes_of(&resumed["basket"]), notes);
    let path = format!("{BASKET}?location_id={location}");
    assert_eq!(owner.get(&path).await.json()["note_printed"], PRINTED);
}
