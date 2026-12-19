//! S2 stocktake by location.

use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{
        catalogue::ensure_category,
        rows::create,
        skus::{NewSku, sku},
        stock::on_hand_at,
    },
    row,
};

/// Python's `_managed_categories` fixture runs for every test of the file.
async fn app_with_categories() -> TestApp {
    let app = TestApp::new().await;
    for name in ["Sofas", "Dining"] {
        ensure_category(&app, name);
    }
    app
}

fn stocked(suffix: &str, location_id: &str, quantity: i64) -> NewSku {
    sku(&format!("STK-{suffix}-REF")).opening(location_id, quantity)
}

async fn start(client: &Client, location_id: &str) -> Value {
    client
        .post("/api/v1/stocktakes", json!({"location_id": location_id}))
        .await
        .expect(201)
}

fn path_of(stocktake: &Value) -> String {
    format!("/api/v1/stocktakes/{}", stocktake["id"].as_str().unwrap())
}

fn line_path(stocktake: &Value, sku: &Value) -> String {
    let line = line_for(stocktake, sku)["id"].as_str().unwrap();
    format!("{}/lines/{line}", path_of(stocktake))
}

fn line_for<'a>(stocktake: &'a Value, sku: &Value) -> &'a Value {
    row(&stocktake["lines"], "sku_id", sku["id"].as_str().unwrap())
}

#[actix_web::test]
async fn test_complete_adjusts_on_hand_and_releases_lock() {
    let app = app_with_categories().await;
    let owner = app.owner().await;
    let location_id = app.location_id(&owner, "Kramerville").await;
    let item = stocked("DONE", &location_id, 5).create(&owner).await;
    let sku_id = item["id"].as_str().unwrap();

    let started = start(&owner, &location_id).await;
    let patched = owner
        .patch(&line_path(&started, &item), json!({"counted_qty": 3}))
        .await
        .expect(200);
    assert_eq!(patched["sku_id"], item["id"]);
    assert_eq!(patched["variance"].as_f64(), Some(-2.0));

    let completed = owner
        .post(&format!("{}/complete", path_of(&started)), Value::Null)
        .await
        .expect(200);
    assert_eq!(completed["status"], "completed");
    assert_eq!(on_hand_at(&owner, sku_id, &location_id).await, Some(3.0));

    let second = start(&owner, &location_id).await;
    assert_eq!(second["status"], "in_progress");
}

#[actix_web::test]
async fn test_complete_skips_cleared_count_and_applies_zero() {
    let app = app_with_categories().await;
    let owner = app.owner().await;
    let location_id = app.location_id(&owner, "Kramerville").await;
    let cleared_sku = stocked("CLEAR", &location_id, 5).create(&owner).await;
    let zero_sku = stocked("ZERO", &location_id, 4).create(&owner).await;

    let started = start(&owner, &location_id).await;
    let path = path_of(&started);
    let cleared_path = line_path(&started, &cleared_sku);
    let zero_path = line_path(&started, &zero_sku);

    let counted = owner
        .patch(&cleared_path, json!({"counted_qty": 2}))
        .await
        .expect(200);
    assert_eq!(counted["counted_qty"].as_f64(), Some(2.0));
    for invalid in [json!({}), json!({"counted_qty": -1})] {
        assert_eq!(owner.patch(&cleared_path, invalid).await.status(), 422);
    }

    let nothing = json!({"counted_qty": null});
    let cleared = owner
        .patch(&cleared_path, nothing.clone())
        .await
        .expect(200);
    let null_of = |line: &Value, name: &str| line.get(name) == Some(&Value::Null);
    assert!(null_of(&cleared, "counted_qty"), "{cleared}");
    assert!(null_of(&cleared, "variance"), "{cleared}");

    let reloaded = owner.get(&path).await.expect(200);
    assert!(null_of(line_for(&reloaded, &cleared_sku), "counted_qty"));

    let zero = owner
        .patch(&zero_path, json!({"counted_qty": 0}))
        .await
        .expect(200);
    assert_eq!(zero["counted_qty"].as_f64(), Some(0.0));
    let completed = owner
        .post(&format!("{path}/complete"), Value::Null)
        .await
        .expect(200);
    assert_eq!(completed["status"], "completed");
    let cleared_id = cleared_sku["id"].as_str().unwrap();
    assert_eq!(
        on_hand_at(&owner, cleared_id, &location_id).await,
        Some(5.0)
    );
    let zero_id = zero_sku["id"].as_str().unwrap();
    let overview = owner
        .get(&format!("/api/v1/skus/{zero_id}/overview"))
        .await
        .expect(200);
    assert_eq!(overview["stock"]["on_hand"].as_f64(), Some(0.0));

    assert_eq!(owner.patch(&zero_path, nothing).await.status(), 409);
}

#[actix_web::test]
async fn test_second_start_while_in_progress_returns_409() {
    let app = app_with_categories().await;
    let owner = app.owner().await;
    let location_id = app.location_id(&owner, "Kramerville").await;
    stocked("LOCK", &location_id, 2).create(&owner).await;
    start(&owner, &location_id).await;

    let second = owner
        .post("/api/v1/stocktakes", json!({"location_id": location_id}))
        .await;
    assert_eq!(second.status(), 409);
    assert_eq!(second.json()["detail"], "Location is locked for stocktake");
}

#[actix_web::test]
async fn test_transfer_from_locked_location_returns_409() {
    let app = app_with_categories().await;
    let owner = app.owner().await;
    let place = |name: &str| json!({"name": name, "type": "warehouse"});
    let from = create(&owner, "locations", place("STK Lock From")).await;
    let to = create(&owner, "locations", place("STK Lock To")).await;

    let item = stocked("XFER", &from, 4).create(&owner).await;
    start(&owner, &from).await;

    let draft = create(
        &owner,
        "transfers",
        json!({
            "from_location_id": from,
            "to_location_id": to,
            "lines": [{"sku_id": item["id"], "qty": 1}],
        }),
    )
    .await;
    let dispatch = owner
        .post(&format!("/api/v1/transfers/{draft}/dispatch"), Value::Null)
        .await;
    assert_eq!(dispatch.status(), 409);
    assert_eq!(
        dispatch.json()["detail"],
        "Location is locked for stocktake"
    );
}

#[actix_web::test]
async fn test_lookup_by_our_barcode_returns_line() {
    let app = app_with_categories().await;
    let owner = app.owner().await;
    let location_id = app.location_id(&owner, "Kramerville").await;
    let item = stocked("BAR", &location_id, 1).create(&owner).await;
    let started = start(&owner, &location_id).await;

    let found = owner
        .post(
            &format!("{}/lookup", path_of(&started)),
            json!({"barcode": item["our_barcode"]}),
        )
        .await
        .expect(200);
    assert_eq!(found["id"], line_for(&started, &item)["id"]);
    assert_eq!(found["sku_id"], item["id"]);
    assert_eq!(found["our_barcode"], item["our_barcode"]);
    assert!(found.get("category").is_some(), "{found}");
}

#[actix_web::test]
async fn test_category_stocktake_counts_and_posts_only_matching_skus() {
    let app = app_with_categories().await;
    let owner = app.owner().await;
    let location_id = app.location_id(&owner, "Kramerville").await;
    let sofa = stocked("SOFA", &location_id, 4)
        .with("category", "Sofas")
        .create(&owner)
        .await;
    let dining = stocked("DINE", &location_id, 7)
        .with("category", "Dining")
        .create(&owner)
        .await;
    let uncategorised = stocked("NONE", &location_id, 2).create(&owner).await;
    let begin = |category: &str| {
        owner.post(
            "/api/v1/stocktakes",
            json!({"location_id": location_id, "category": category}),
        )
    };

    let missing = begin("Chairs").await;
    assert_eq!(missing.status(), 409);
    assert_eq!(missing.json()["detail"], "No SKUs in that category");

    let body = begin("sofas").await.expect(201);
    assert_eq!(body["category"], "sofas");
    assert_eq!(body["status"], "in_progress");
    let counts = |stocktake: &Value, sku: &Value| {
        let lines = stocktake["lines"].as_array().unwrap();
        lines.iter().any(|line| line["sku_id"] == sku["id"])
    };
    assert!(counts(&body, &sofa));
    assert!(!counts(&body, &dining));
    assert!(!counts(&body, &uncategorised));
    for line in body["lines"].as_array().unwrap() {
        let category = line["category"].as_str().unwrap_or_default();
        assert_eq!(category.trim().to_lowercase(), "sofas");
    }

    let locked = begin("Dining").await;
    assert_eq!(locked.status(), 409);
    assert_eq!(locked.json()["detail"], "Location is locked for stocktake");

    let path = path_of(&body);
    let absent = owner
        .post(
            &format!("{path}/lookup"),
            json!({"barcode": dining["our_barcode"]}),
        )
        .await;
    assert_eq!(absent.status(), 404);

    owner
        .patch(&line_path(&body, &sofa), json!({"counted_qty": 1}))
        .await
        .expect(200);
    let completed = owner
        .post(&format!("{path}/complete"), Value::Null)
        .await
        .expect(200);
    assert_eq!(completed["category"], "sofas");
    assert!(counts(&completed, &sofa));
    assert!(!counts(&completed, &dining));
    for (item, expected) in [(&sofa, 1.0), (&dining, 7.0), (&uncategorised, 2.0)] {
        let sku_id = item["id"].as_str().unwrap();
        assert_eq!(
            on_hand_at(&owner, sku_id, &location_id).await,
            Some(expected)
        );
    }
}
