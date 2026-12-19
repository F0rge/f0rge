//! Source non-sale products remain stocked and readable but cannot start new sales.

use chrono::Utc;
use serde_json::{Value, json};

use crate::support::{
    Client, Response, TestApp,
    factories::{
        customers::customer,
        portal::portal_client,
        skus::{id, sku, sku_path},
        stock::put_on_hand,
        storefront::{feed, paid_order, shop},
    },
    row,
};

/// Python's `fractional_sku`: a SKU with opening stock at a location, and the location's ID.
async fn fractional_sku(
    app: &TestApp,
    owner: &Client,
    suffix: &str,
    quantity: &str,
    location: &str,
) -> (Value, String) {
    let location_id = app.location_id(owner, location).await;
    let created = sku(&format!("FRACTION-{suffix}"))
        .with("opening_location_id", location_id.as_str())
        .with("opening_qty", quantity)
        .with("opening_unit_cost_zar", "100.00")
        .create(owner)
        .await;
    (created, location_id)
}

#[actix_web::test]
async fn test_sellability_create_patch_read_and_permissions() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let created = sku("CREATE-NONSALE").with("is_sellable", false);
    let created = created.create(&owner).await;
    assert_eq!(created["is_sellable"], false);
    let path = sku_path(&created);
    assert_eq!(owner.get(&path).await.json()["is_sellable"], false);
    let unset = owner.patch(&path, json!({"is_sellable": null})).await;
    assert_eq!(unset.status(), 400);
    let warehouse = app
        .staff("sellable-warehouse@example.com", "warehouse")
        .await;
    let refused = warehouse.patch(&path, json!({"is_sellable": true})).await;
    assert_eq!(refused.status(), 403);
    assert_eq!(warehouse.get(&path).await.json()["is_sellable"], false);
}

/// Python's last case calls `SalesOrdersService.create_draft`. The route that does is a trade
/// customer's own order.
#[actix_web::test]
async fn test_nonsale_sku_rejected_by_new_sales_even_with_valid_price() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (nonsale, location_id) = fractional_sku(&app, &owner, "NONSALE", "2", "Bedfordview").await;
    let patched = owner
        .patch(
            &sku_path(&nonsale),
            json!({"retail_inc_vat": "115", "is_sellable": false}),
        )
        .await
        .expect(200);
    assert_eq!(patched["is_sellable"], false);
    let customer_id = customer("Non-sale customer").create_id(&owner).await;
    let today = Utc::now().date_naive();
    let line = json!({"sku_id": nonsale["id"], "qty": 1});

    let refused = |document: &str, answer: Response| {
        let text = answer.text();
        assert_eq!(answer.status(), 400, "{document}: {text}");
        assert!(
            text.contains("not available for new sales"),
            "{document}: {text}"
        );
    };
    for (document, body) in [
        (
            "quotes",
            json!({"customer_id": customer_id, "lines": [line]}),
        ),
        (
            "invoices",
            json!({
                "customer_id": customer_id,
                "issue_date": today,
                "lines": [{"sku_id": nonsale["id"], "qty": 1, "description": "Non-sale product"}],
            }),
        ),
        (
            "till/sales",
            json!({
                "customer_id": customer_id,
                "location_id": location_id,
                "tender": "cash",
                "lines": [line],
            }),
        ),
        (
            "laybys",
            json!({
                "customer_id": customer_id,
                "location_id": location_id,
                "tender": "cash",
                "due_date": today,
                "hold_stock": false,
                "deposit_amount": "10",
                "lines": [line],
            }),
        ),
    ] {
        let answer = owner.post(&format!("/api/v1/{document}"), body).await;
        refused(document, answer);
    }

    let trade = customer("Non-sale trade customer").with("customer_type", "trade");
    let trade = trade.create_id(&owner).await;
    let portal = portal_client(&app, &owner, &trade, "user_nonsale", "nonsale@example.com").await;
    let order = portal.post("/api/v1/portal/orders", json!({"lines": [line]}));
    refused("portal order", order.await);
}

#[actix_web::test]
async fn test_existing_quote_continues_after_sku_becomes_nonsale() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (sku, location_id) = fractional_sku(&app, &owner, "STOCK", "2", "Kramerville").await;
    let path = sku_path(&sku);
    let price = json!({"retail_inc_vat": "115"});
    owner.patch(&path, price).await.expect(200);
    let customer_id = customer("Existing quote customer").create_id(&owner).await;
    let quote = owner
        .post(
            "/api/v1/quotes",
            json!({"customer_id": customer_id, "lines": [{"sku_id": sku["id"], "qty": 1}]}),
        )
        .await
        .expect(201);
    let nonsale = json!({"is_sellable": false});
    owner.patch(&path, nonsale).await.expect(200);
    let quote = format!("/api/v1/quotes/{}", id(&quote));
    let accepted = owner
        .post(
            &format!("{quote}/accept"),
            json!({"hold_stock": true, "location_id": location_id}),
        )
        .await
        .expect(200);
    assert_eq!(accepted["lines"][0]["held_qty"], 1.0);
    assert_eq!(owner.get(&format!("{quote}/pdf")).await.status(), 200);
}

#[actix_web::test]
async fn test_paid_storefront_handoff_preserves_existing_nonsale_commitment() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let shop = shop(&app, false).await;
    let (order, sku_id) = paid_order(&app, &owner, "nonsale").await;
    let path = format!("/api/v1/skus/{sku_id}");
    let nonsale = json!({"is_sellable": false});
    owner.patch(&path, nonsale).await.expect(200);
    let handoff = shop.post("/api/v1/ops-commerce/v1/orders", order).await;
    handoff.expect(201);
    assert_eq!(owner.get(&path).await.json()["is_sellable"], false);
}

#[actix_web::test]
async fn test_shop_feed_excludes_nonsale_and_does_not_sum_split_fractions() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let shop = shop(&app, false).await;
    let (sku, _) = fractional_sku(&app, &owner, "STOCK", "0.5", "Kramerville").await;
    let price = json!({"retail_inc_vat": "115"});
    owner.patch(&sku_path(&sku), price).await.expect(200);
    app.sql(
        "UPDATE skus SET storefront_published = true WHERE id = $1::uuid",
        &[id(&sku)],
    );
    put_on_hand(&app, id(&sku), "Bedfordview", "0.5", "100.00");
    let published = feed(&shop, "").await;
    let product = row(&published["products"], "source_sku_id", id(&sku));
    assert_eq!(product["available_quantity"], 0);
    app.sql(
        "UPDATE skus SET is_sellable = false WHERE id = $1::uuid",
        &[id(&sku)],
    );
    let published = feed(&shop, "").await;
    let products = published["products"].as_array().unwrap();
    assert!(products.iter().all(|row| row["source_sku_id"] != sku["id"]));
}
