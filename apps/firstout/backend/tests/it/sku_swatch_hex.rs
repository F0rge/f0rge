//! SKU finish colour: validated on the catalogue API and offered to the shop feed on request.

use serde_json::{Value, json};

use crate::support::{
    TestApp,
    factories::{
        skus::{id, sku, sku_path},
        storefront::{feed, shop},
    },
    row,
};

#[actix_web::test]
async fn test_swatch_hex_is_normalised_validated_and_cleared() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let plain = sku("SWATCH-001").create(&owner).await;
    assert_eq!(plain.get("swatch_hex"), Some(&Value::Null));

    let created = sku("SWATCH-002").with("swatch_hex", "#9B9592");
    let created = created.create(&owner).await;
    assert_eq!(created["swatch_hex"], "#9b9592");
    let path = sku_path(&created);
    assert_eq!(owner.get(&path).await.json()["swatch_hex"], "#9b9592");

    for invalid in [
        json!("9b9592"),
        json!("#9b959"),
        json!("#9b95921"),
        json!("#ggggggg"),
        json!("#gggggg"),
        json!("red"),
        json!(123),
    ] {
        let rejected = owner.patch(&path, json!({"swatch_hex": invalid})).await;
        assert_eq!(rejected.status(), 422, "{invalid}");
    }
    let bad_create = owner
        .post(
            "/api/v1/skus",
            json!({
                "our_ref": "SWATCH-BAD",
                "name": "x",
                "design": "x",
                "fabric": "x",
                "swatch_hex": "#12",
            }),
        )
        .await;
    assert_eq!(bad_create.status(), 422);

    let changed = owner.patch(&path, json!({"swatch_hex": " #A1B2C3 "}));
    assert_eq!(changed.await.expect(200)["swatch_hex"], "#a1b2c3");

    // Other edits leave the colour alone.
    let renamed = owner.patch(&path, json!({"name": "Arc sofa, sand"})).await;
    assert_eq!(renamed.json()["swatch_hex"], "#a1b2c3");

    let blank = owner.patch(&path, json!({"swatch_hex": ""})).await;
    assert_eq!(blank.expect(200).get("swatch_hex"), Some(&Value::Null));

    owner.patch(&path, json!({"swatch_hex": "#a1b2c3"})).await;
    let cleared = owner.patch(&path, json!({"swatch_hex": null})).await;
    assert_eq!(cleared.json().get("swatch_hex"), Some(&Value::Null));
}

#[actix_web::test]
async fn test_feed_sends_swatch_hex_only_when_requested() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let shop = shop(&app, false).await;
    let created = sku("SWATCH-FEED").with("swatch_hex", "#9B9592");
    let created = created.create(&owner).await;
    let path = sku_path(&created);
    let price = json!({"retail_inc_vat": "11500.00"});
    owner.patch(&path, price).await.expect(200);
    app.sql(
        "UPDATE skus SET storefront_published = true WHERE id = $1::uuid",
        &[id(&created)],
    );
    let feed_row = async |query: &str| {
        let products = feed(&shop, query).await["products"].clone();
        row(&products, "source_sku_id", id(&created)).clone()
    };

    // Absent by default: an older strict commerce contract rejects unknown keys.
    assert_eq!(feed_row("").await.get("swatch_hex"), None);
    let asked = feed_row("?include_swatch=true").await;
    assert_eq!(asked["swatch_hex"], "#9b9592");

    owner.patch(&path, json!({"swatch_hex": null})).await;
    let asked = feed_row("?include_swatch=true").await;
    assert_eq!(asked.get("swatch_hex"), Some(&Value::Null));
}
