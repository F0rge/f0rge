//! V2-S4 catalogue CSV import.

use actix_web::http::Method;
use serde_json::Value;

use crate::support::{
    Client, Response, TestApp,
    factories::{
        catalogue::ensure_category,
        skus::{id, sku, sku_path},
        stock::on_hand,
    },
    row,
};

async fn app_with_dining() -> TestApp {
    let app = TestApp::new().await;
    // SKU writes resolve category names to existing categories only.
    ensure_category(&app, "Dining");
    app
}

fn inventory_csv(our_ref: &str, name: &str, retail: &str, extra_rows: &str) -> String {
    format!("SKU,Name,Category,Retail Price\n{our_ref},{name},Dining,{retail}\n{extra_rows}")
}

fn inventory(our_ref: &str) -> String {
    inventory_csv(our_ref, "Imported table", "115.00", "")
}

/// Uploads the CSV files to `preview` or `commit`.
async fn import(client: &Client, step: &str, inventory: &str, soh: Option<&str>) -> Response {
    let mut files = vec![(
        "inventory",
        "inventory.csv",
        "text/csv",
        inventory.as_bytes(),
    )];
    files.extend(soh.map(|soh| ("soh", "soh.csv", "text/csv", soh.as_bytes())));
    client
        .request(Method::POST, &format!("/api/v1/imports/{step}"))
        .multipart(&[], &files)
        .send()
        .await
}

/// The preview must report a problem with `expected` in its message.
async fn assert_preview_error(client: &Client, inventory: &str, soh: Option<&str>, expected: &str) {
    let preview = import(client, "preview", inventory, soh).await.expect(200);
    assert_eq!(preview["ok"], false);
    let errors = preview["errors"].as_array().unwrap();
    let message = |error: &Value| error["message"].as_str().unwrap().to_lowercase();
    assert!(
        errors.iter().any(|error| message(error).contains(expected)),
        "{preview}"
    );
}

#[actix_web::test]
async fn test_commit_inventory_creates_sku() {
    let app = app_with_dining().await;
    let owner = app.owner().await;
    let our_ref = "CSV-CREATE-REF";
    let done = import(&owner, "commit", &inventory(our_ref), None).await;
    let done = done.expect(200);
    assert_eq!(done["created_skus"], 1);
    assert_eq!(done["updated_skus"], 0);
    assert_eq!(done["soh_rows"], 0);

    let listed = owner.get("/api/v1/skus").await.expect(200);
    let found = row(&listed, "our_ref", our_ref);
    let sku = owner.get(&sku_path(found)).await.expect(200);
    assert_eq!(sku["retail_inc_vat"], "115.00");
    assert!(sku["design"].as_str().unwrap().starts_with("csv:"));
    assert_eq!(sku["category"], "Dining");
    assert_eq!(sku["fabric"], "-");
}

#[actix_web::test]
async fn test_inventory_import_preserves_exact_retail_price() {
    let app = app_with_dining().await;
    let owner = app.owner().await;
    let our_ref = "CSV-EXACT-PRICE";
    for (entered, gross) in [("999.004", "999.01"), ("999.00", "999.00")] {
        let csv = inventory_csv(our_ref, "Imported table", entered, "");
        import(&owner, "commit", &csv, None).await.expect(200);
        let listed = owner.get(&format!("/api/v1/skus?q={our_ref}")).await;
        let listed = listed.expect(200);
        let sku = row(&listed, "our_ref", our_ref);
        assert_eq!(sku["retail_inc_vat"], gross);
    }
}

#[actix_web::test]
async fn test_missing_category_preview_error_commit_400() {
    let app = app_with_dining().await;
    let owner = app.owner().await;
    let csv = "SKU,Name,Retail Price\nCSV-NOCAT-REF,Table,115.00\n";
    assert_preview_error(&owner, csv, None, "category").await;
    assert_eq!(import(&owner, "commit", csv, None).await.status(), 400);
}

#[actix_web::test]
async fn test_soh_sets_on_hand_not_add() {
    let app = app_with_dining().await;
    let owner = app.owner().await;
    let location_id = app.location_id(&owner, "Kramerville").await;
    let our_ref = "CSV-SET-REF";
    let created = sku(our_ref)
        .with("name", "Set sofa")
        .with("opening_location_id", location_id.as_str())
        .with("opening_qty", 5)
        .with("opening_unit_cost_zar", "100.00")
        .create(&owner)
        .await;

    let csv = inventory_csv(our_ref, "Set sofa", "115.00", "");
    let soh = format!("SKU,Location,Qty,Unit Cost\n{our_ref},Kramerville,8,100.00\n");
    let done = import(&owner, "commit", &csv, Some(&soh)).await.expect(200);
    assert_eq!(done["soh_rows"], 1);
    assert_eq!(on_hand(&owner, id(&created), &location_id).await, 8.0);
}

#[actix_web::test]
async fn test_duplicate_sku_in_inventory_errors() {
    let app = app_with_dining().await;
    let owner = app.owner().await;
    let again = "CSV-DUP-REF,Second,Dining,115.00\n";
    let csv = inventory_csv("CSV-DUP-REF", "Imported table", "115.00", again);
    assert_preview_error(&owner, &csv, None, "duplicate").await;
    assert_eq!(import(&owner, "commit", &csv, None).await.status(), 400);
}

#[actix_web::test]
async fn test_unknown_location_errors() {
    let app = app_with_dining().await;
    let owner = app.owner().await;
    let csv = inventory("CSV-LOC-REF");
    let soh = "SKU,Location,Qty,Unit Cost\nCSV-LOC-REF,Narnia,2,50.00\n";
    assert_preview_error(&owner, &csv, Some(soh), "location").await;
    let commit = import(&owner, "commit", &csv, Some(soh)).await;
    assert_eq!(commit.status(), 400);
}

#[actix_web::test]
async fn test_increase_from_zero_without_cost_errors() {
    let app = app_with_dining().await;
    let owner = app.owner().await;
    let csv = inventory("CSV-NOCOST-REF");
    let soh = "SKU,Location,Qty\nCSV-NOCOST-REF,Kramerville,8\n";
    assert_preview_error(&owner, &csv, Some(soh), "unit cost").await;
    let commit = import(&owner, "commit", &csv, Some(soh)).await;
    assert_eq!(commit.status(), 400);
    assert!(commit.detail().to_lowercase().contains("unit cost"));
}
