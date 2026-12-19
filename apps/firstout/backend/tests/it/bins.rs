//! F0 warehouse bins (#572).

use rust_decimal::Decimal;
use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{
        accounts::decimal,
        purchasing::{LANDING, create_supplier, landed_order},
        rows::create,
        skus::sku,
        stock::inventory_location,
    },
    row,
};

async fn bins(client: &Client, location_id: &str) -> Value {
    client
        .get(&format!("/api/v1/locations/{location_id}/bins"))
        .await
        .expect(200)
}

async fn land_and_receive(
    owner: &Client,
    our_ref: &str,
    quantity: i64,
    location_id: &str,
    bin_id: Option<&str>,
) -> String {
    let supplier_id = create_supplier(owner, &format!("Bin Supplier {our_ref}")).await;
    let item = sku(our_ref)
        .with("name", format!("Bin {our_ref}"))
        .with("design", "Bin Design")
        .with("fabric", "Bin Fabric")
        .create(owner)
        .await;
    let sku_id = item["id"].as_str().unwrap();
    let order_id = landed_order(owner, &supplier_id, sku_id, quantity, "100.00", &LANDING).await;
    let mut receipt = json!({"purchase_order_id": order_id, "location_id": location_id});
    if let Some(bin_id) = bin_id {
        receipt["bin_id"] = json!(bin_id);
    }
    owner.post("/api/v1/receive", receipt).await.expect(200);
    sku_id.to_owned()
}

#[actix_web::test]
async fn test_grid_generate_unique_codes_and_idempotent() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location_id = app.location_id(&owner, "Kramerville").await;
    let path = format!("/api/v1/locations/{location_id}/bins/grid");
    let grid = json!({"rows": ["A", "B"], "bays": 2, "levels": 2});
    let first = owner.post(&path, grid.clone()).await.expect(200);
    let first = first.as_array().unwrap();
    for code in [
        "FLOOR", "A-01-1", "A-01-2", "A-02-1", "A-02-2", "B-01-1", "B-01-2", "B-02-1", "B-02-2",
    ] {
        assert!(first.iter().any(|bin| bin["code"] == code), "{code}");
    }

    let second = owner.post(&path, grid).await.expect(200);
    assert_eq!(second.as_array().unwrap().len(), first.len());
}

#[actix_web::test]
async fn test_unique_code_and_slot_conflict() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let place = json!({"name": "Bin unique loc", "type": "warehouse"});
    let location_id = create(&owner, "locations", place).await;
    let path = format!("/api/v1/locations/{location_id}/bins");
    let slot = |row: &str| json!({"row_code": row, "bay": 1, "level": 1});
    let first = owner.post(&path, slot("A")).await.expect(201);
    assert_eq!(first["code"], "A-01-1");

    assert_eq!(owner.post(&path, slot("a")).await.status(), 409);
    // The FLOOR bin is row F, bay 1, level 1.
    assert_eq!(owner.post(&path, slot("F")).await.status(), 409);
}

#[actix_web::test]
async fn test_receive_default_bin_rollup_and_location_cost() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location_id = app.location_id(&owner, "Kramerville").await;
    let sku_id = land_and_receive(&owner, "BIN-ROLL", 2, &location_id, None).await;
    let place = inventory_location(&owner, &sku_id, &location_id).await;
    assert_eq!(place["on_hand"].as_f64(), Some(2.0));
    assert!(place["unit_cost_zar"].is_string());
    let in_bins = place["bins"].as_array().unwrap().iter();
    let total: f64 = in_bins.map(|bin| bin["on_hand"].as_f64().unwrap()).sum();
    assert_eq!(place["on_hand"].as_f64(), Some(total));
    assert_eq!(
        row(&place["bins"], "code", "FLOOR")["on_hand"].as_f64(),
        Some(2.0)
    );
}

#[actix_web::test]
async fn test_receive_into_non_default_bin() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location_id = app.location_id(&owner, "Kramerville").await;
    let created = owner
        .post(
            &format!("/api/v1/locations/{location_id}/bins"),
            json!({"row_code": "C", "bay": 3, "level": 2}),
        )
        .await
        .expect(201);
    assert_eq!(created["code"], "C-03-2");

    let bin_id = created["id"].as_str();
    let sku_id = land_and_receive(&owner, "BIN-NDEF", 1, &location_id, bin_id).await;
    let place = inventory_location(&owner, &sku_id, &location_id).await;
    assert_eq!(place["on_hand"].as_f64(), Some(1.0));
    assert_eq!(
        row(&place["bins"], "code", "C-03-2")["on_hand"].as_f64(),
        Some(1.0)
    );
    let bins = place["bins"].as_array().unwrap();
    assert!(bins.iter().all(|bin| bin["code"] != "FLOOR"));
    assert!(decimal(&place["unit_cost_zar"]) > Decimal::ZERO);
}

#[actix_web::test]
async fn test_transfer_from_bin_insufficient_returns_409() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let kramerville = app.location_id(&owner, "Kramerville").await;
    let bedford = app.location_id(&owner, "Bedfordview").await;
    let empty = create(
        &owner,
        &format!("locations/{kramerville}/bins"),
        json!({"row_code": "D", "bay": 1, "level": 1}),
    )
    .await;
    let sku_id = land_and_receive(&owner, "BIN-XINS", 2, &kramerville, None).await;
    let draft = create(
        &owner,
        "transfers",
        json!({
            "from_location_id": kramerville,
            "to_location_id": bedford,
            "lines": [{"sku_id": sku_id, "qty": 1, "from_bin_id": empty}],
        }),
    )
    .await;
    let dispatch = owner
        .post(&format!("/api/v1/transfers/{draft}/dispatch"), Value::Null)
        .await;
    assert_eq!(dispatch.status(), 409);
    let place = inventory_location(&owner, &sku_id, &kramerville).await;
    assert_eq!(place["on_hand"].as_f64(), Some(2.0));
}

#[actix_web::test]
async fn test_cannot_archive_last_default_without_assigning_another() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let place = json!({"name": "Bin archive default", "type": "warehouse"});
    let location_id = create(&owner, "locations", place).await;
    let path = format!("/api/v1/locations/{location_id}/bins");
    let listed = bins(&owner, &location_id).await;
    let floor = row(&listed, "code", "FLOOR")["id"].as_str().unwrap();
    let archive = json!({"is_archived": true});
    let blocked = owner
        .patch(&format!("{path}/{floor}"), archive.clone())
        .await;
    assert_eq!(blocked.status(), 409);

    let slot = json!({"row_code": "A", "bay": 1, "level": 1});
    let other = owner.post(&path, slot).await.expect(201);
    let promoted = owner
        .patch(
            &format!("{path}/{}", other["id"].as_str().unwrap()),
            json!({"is_default": true}),
        )
        .await
        .expect(200);
    assert_eq!(promoted["is_default"], true);

    let archived = owner
        .patch(&format!("{path}/{floor}"), archive)
        .await
        .expect(200);
    assert_eq!(archived["is_archived"], true);
    assert_eq!(archived["is_default"], false);
}

#[actix_web::test]
async fn test_archived_bin_cannot_receive() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location_id = app.location_id(&owner, "Kramerville").await;
    let bins = format!("locations/{location_id}/bins");
    let slot = json!({"row_code": "E", "bay": 1, "level": 1});
    let bin_id = create(&owner, &bins, slot).await;
    owner
        .patch(
            &format!("/api/v1/{bins}/{bin_id}"),
            json!({"is_archived": true}),
        )
        .await
        .expect(200);

    let supplier_id = create_supplier(&owner, "Bin archived recv").await;
    let item = sku("BIN-ARCH").create(&owner).await;
    let mut landing = LANDING;
    for (name, value) in &mut landing {
        match *name {
            "factory_amount" => *value = "10.00",
            "freight_amount" | "clearance_amount" => *value = "1.00",
            _ => {}
        }
    }
    let sku_id = item["id"].as_str().unwrap();
    let order_id = landed_order(&owner, &supplier_id, sku_id, 1, "10.00", &landing).await;
    let receipt =
        json!({"purchase_order_id": order_id, "location_id": location_id, "bin_id": bin_id});
    assert_eq!(owner.post("/api/v1/receive", receipt).await.status(), 409);
}
