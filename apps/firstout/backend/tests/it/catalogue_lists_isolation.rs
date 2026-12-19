//! Categories and materials are isolated by row-level security.

use serde_json::json;

use crate::support::{
    TestApp,
    factories::rows::{business_with_owner, create},
};

#[actix_web::test]
async fn test_second_tenant_cannot_see_or_change_lists() {
    let app = TestApp::new().await;
    let (_, first) = business_with_owner(&app, "proof-a");
    let (_, second) = business_with_owner(&app, "proof-b");
    let category = create(&first, "categories", json!({"name": "Shared name"})).await;
    let shared = json!({"name": "Shared name", "family": "other"});
    let material = create(&first, "materials", shared).await;

    let seen = second.get("/api/v1/categories?lifecycle=all").await;
    assert_eq!(seen.status(), 200);
    assert!(!seen.text().contains(&category));
    let seen = second.get("/api/v1/materials?lifecycle=all").await;
    assert_eq!(seen.status(), 200);
    assert!(!seen.text().contains(&material));
    for path in [
        format!("/api/v1/categories/{category}"),
        format!("/api/v1/materials/{material}"),
    ] {
        second
            .patch(&path, json!({"name": "Taken"}))
            .await
            .expect(404);
    }
    let child = json!({"name": "Child", "parent_id": category});
    let child = second.post("/api/v1/categories", child).await;
    assert_eq!(child.status(), 404);

    // Names are unique per business only: the other one's row does not block this one.
    create(&second, "categories", json!({"name": "shared NAME"})).await;
    let own = json!({"name": "Shared name", "family": "wood"});
    create(&second, "materials", own).await;

    let mine = first.get("/api/v1/categories").await.expect(200);
    let names: Vec<_> = mine["categories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Shared name"]);
}
