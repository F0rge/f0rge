//! S3 catalogue SKUs API tests.

use actix_web::http::Method;
use serde_json::json;

use crate::support::{
    TestApp,
    factories::{
        catalogue::ensure_category,
        skus::{sku, sku_path},
    },
};

#[actix_web::test]
async fn test_duplicate_our_barcode_returns_409() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let table = |our_ref: &str, name: &str, design: &str, fabric: &str| {
        json!({
            "our_ref": our_ref,
            "our_barcode": "BAR-DUP",
            "name": name,
            "design": design,
            "fabric": fabric,
        })
    };
    let first = table("VEL-004", "Table", "Round", "Oak");
    owner.post("/api/v1/skus", first).await.expect(201);

    let second = table("VEL-005", "Table 2", "Square", "Walnut");
    let dup = owner.post("/api/v1/skus", second).await;
    assert_eq!(dup.status(), 409);
}

#[actix_web::test]
async fn test_patch_category_set_and_clear() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    ensure_category(&app, "Dining");
    ensure_category(&app, "Living");
    let created = sku("VEL-CAT-002")
        .with("our_barcode", "BAR-CAT-002")
        .with("name", "Side table")
        .with("design", "Round")
        .with("fabric", "Oak")
        .with("category", "Dining")
        .create(&owner)
        .await;
    let path = sku_path(&created);

    let patched = owner.patch(&path, json!({"category": "Living"})).await;
    assert_eq!(patched.expect(200)["category"], "Living");

    let cleared = owner.patch(&path, json!({"category": null})).await;
    assert_eq!(cleared.expect(200)["category"], json!(null));
}

#[actix_web::test]
async fn test_delete_unused_sku_returns_204_then_get_404() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let path = sku_path(&sku("VEL-DEL-001").create(&owner).await);
    assert_eq!(owner.delete(&path).await.status(), 204);
    assert_eq!(owner.get(&path).await.status(), 404);
}

#[actix_web::test]
async fn test_blank_barcode_is_generated_without_changing_existing() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    ensure_category(&app, "Dining Room");
    let existing = sku("KEEP-REF")
        .with("our_barcode", "csv:NEW-CHAIR")
        .with("name", "Existing chair")
        .with("design", "Keep design")
        .with("fabric", "Keep fabric")
        .create(&owner)
        .await;

    let created = owner
        .post(
            "/api/v1/skus",
            json!({
                "our_ref": "NEW-CHAIR",
                "name": "Moseli Dining Chair 58*54*79 cm",
                "design": "Dining Chair",
                "fabric": "Teddy - C01",
                "supplier_ref": "DC-23-11G",
                "category": "Dining Room",
                "carton_count": 1,
            }),
        )
        .await
        .expect(201);
    assert_eq!(created["our_barcode"], "csv:NEW-CHAIR-2");
    assert_eq!(created["supplier_ref"], "DC-23-11G");

    let again = owner.get(&sku_path(&existing)).await.expect(200);
    assert_eq!(again["our_barcode"], "csv:NEW-CHAIR");
    assert_eq!(again["our_ref"], "KEEP-REF");
}

#[actix_web::test]
async fn test_unreadable_photo_returns_400() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let created = sku("PHOTO-BAD").create(&owner).await;
    let photo = owner
        .request(Method::POST, &format!("{}/photo", sku_path(&created)))
        .multipart(
            &[],
            &[("photo", "notes.txt", "text/plain", b"not an image")],
        )
        .send()
        .await;
    assert_eq!(photo.status(), 400, "{}", photo.text());
    assert!(photo.detail().to_lowercase().contains("image"));
}
