//! S2 locations API tests.

use serde_json::json;

use crate::support::{TestApp, factories::locations::location};

#[actix_web::test]
async fn test_create_invalid_type_returns_422() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let resp = owner
        .post(
            "/api/v1/locations",
            json!({"name": "Invalid type", "type": "depot"}),
        )
        .await;
    assert_eq!(resp.status(), 422);
}

#[actix_web::test]
async fn test_rename_location() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let created = location("Rename me").create(&owner).await;
    let path = format!("/api/v1/locations/{}", created["id"].as_str().unwrap());
    let renamed = owner
        .patch(&path, json!({"name": "Renamed warehouse"}))
        .await
        .expect(200);
    assert_eq!(renamed["name"], "Renamed warehouse");
}

#[actix_web::test]
async fn test_duplicate_active_name_returns_409() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    location("Unique Place").showroom().create(&owner).await;
    let duplicate = owner
        .post(
            "/api/v1/locations",
            json!({"name": "unique place", "type": "warehouse"}),
        )
        .await;
    assert_eq!(duplicate.status(), 409);
}

#[actix_web::test]
async fn test_reuse_name_after_archive_succeeds() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let created = location("Reusable Name").create(&owner).await;
    let path = format!("/api/v1/locations/{}", created["id"].as_str().unwrap());
    owner
        .patch(&path, json!({"is_archived": true}))
        .await
        .expect(200);

    let recreated = location("Reusable Name").showroom().create(&owner).await;
    assert_eq!(recreated["name"], "Reusable Name");
    assert_eq!(recreated["type"], "showroom");
    assert_eq!(recreated["is_archived"], false);
}
