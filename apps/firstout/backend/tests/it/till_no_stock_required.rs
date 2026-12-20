//! Opt-in service lines have their own till and returns stock behavior.

use rust_decimal::Decimal;
use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{
        accounts::balance,
        skus::{id, opening_sku, sku, sku_path, stocked_kit},
        stock::on_hand,
        till::SALES,
        till_baskets::return_of,
        values::{dec, decimal, text},
    },
};

/// What the inventory and cost-of-goods accounts hold.
async fn inventory_accounts(client: &Client) -> (Decimal, Decimal) {
    (balance(client, "1300").await, balance(client, "5000").await)
}

async fn edit(client: &Client, sku: &Value, changes: Value) -> Value {
    client.patch(&sku_path(sku), changes).await.expect(200)
}

async fn complete_return(client: &Client, body: Value) -> Value {
    let created = client.post("/api/v1/returns", body).await.expect(201);
    let path = format!("/api/v1/returns/{}/complete", id(&created));
    client.post(&path, Value::Null).await.expect(200)
}

#[actix_web::test]
async fn test_non_stock_service_requires_opt_in_and_price_and_credits_without_restock() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let service = sku("TILL-DELIVERY-SERVICE").create(&owner).await;
    let checkout = json!({
        "location_id": showroom,
        "lines": [{"sku_id": service["id"], "qty": 2}],
        "tender": "cash",
    });
    assert_eq!(service["till_no_stock_required"], false);
    let opted_in = edit(&owner, &service, json!({"till_no_stock_required": true})).await;
    assert_eq!(opted_in["till_no_stock_required"], true);
    let unpriced = owner.post(SALES, checkout.clone()).await;
    unpriced.expect(400);
    assert!(unpriced.detail().contains("no retail price"));

    let priced = json!({"retail_ex_vat": "100.00", "till_no_stock_required": false});
    edit(&owner, &service, priced).await;
    let no_stock = owner.post(SALES, checkout.clone()).await;
    no_stock.expect(409);
    assert!(no_stock.detail().contains("Insufficient on-hand quantity"));

    let disabled = json!({"till_no_stock_required": true, "is_sellable": false});
    edit(&owner, &service, disabled).await;
    let unsellable = owner.post(SALES, checkout.clone()).await;
    unsellable.expect(400);
    assert!(unsellable.detail().contains("not available for new sales"));
    edit(&owner, &service, json!({"is_sellable": true})).await;

    let before = inventory_accounts(&owner).await;
    let sale = owner.post(SALES, checkout).await.expect(201);
    assert_eq!(decimal(&sale["total_inc_vat"]), dec("230.00"));
    assert_eq!(sale["lines"][0]["till_no_stock_required"], true);
    assert_eq!(inventory_accounts(&owner).await, before);

    edit(&owner, &service, json!({"till_no_stock_required": false})).await;
    let invoice = format!("/api/v1/invoices/{}", text(&sale["invoice_id"]));
    let invoice = owner.get(&invoice).await.expect(200);
    assert_eq!(invoice["lines"][0]["till_no_stock_required"], true);

    let restock = return_of(&sale, &showroom, "restock");
    let refused = owner.post("/api/v1/returns", restock).await;
    refused.expect(400);
    assert!(
        refused
            .detail()
            .contains("Non-stock till services cannot be restocked")
    );
    let done = complete_return(&owner, return_of(&sale, &showroom, "write_off")).await;
    assert!(done["credit_note_id"].is_string());
    assert_eq!(inventory_accounts(&owner).await, before);
    let inventory = owner.get("/api/v1/inventory").await.expect(200);
    let mut lines = inventory.as_array().unwrap().iter();
    assert!(lines.all(|line| line["sku_id"] != service["id"]));
}

#[actix_web::test]
async fn test_mixed_sale_and_restock_only_move_the_items_that_used_stock() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let stocked = async |our_ref: &str, quantity: i64, cost: &str, price: &str| {
        opening_sku(&owner, our_ref, &showroom, quantity, cost, Some(price)).await
    };
    let furniture = stocked("TILL-SERVICE-CHAIR", 2, "110.00", "500.00").await;
    let service = stocked("TILL-INSTALLATION-SERVICE", 1, "30.00", "100.00").await;
    edit(&owner, &service, json!({"till_no_stock_required": true})).await;

    let (inventory_before, cogs_before) = inventory_accounts(&owner).await;
    let body = json!({
        "location_id": showroom,
        "lines": [{"sku_id": furniture["id"], "qty": 1}, {"sku_id": service["id"], "qty": 1}],
        "tender": "cash",
    });
    let sale = owner.post(SALES, body).await.expect(201);
    let lines = sale["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0]["till_no_stock_required"], false);
    assert_eq!(lines[1]["till_no_stock_required"], true);
    assert_eq!(decimal(&sale["total_inc_vat"]), dec("690.00"));
    assert_eq!(on_hand(&owner, id(&furniture), &showroom).await, 1.0);
    assert_eq!(on_hand(&owner, id(&service), &showroom).await, 1.0);
    assert_eq!(
        inventory_accounts(&owner).await,
        (
            inventory_before - dec("110.00"),
            cogs_before + dec("110.00")
        )
    );

    // A subsequent catalogue change does not turn a stocked sale into a service.
    edit(&owner, &furniture, json!({"till_no_stock_required": true})).await;

    let mut both = return_of(&sale, &showroom, "restock");
    let second = json!({"invoice_line_id": lines[1]["id"], "qty": 1});
    both["lines"].as_array_mut().unwrap().push(second);
    let done = complete_return(&owner, both).await;
    assert_eq!(on_hand(&owner, id(&furniture), &showroom).await, 2.0);
    assert_eq!(on_hand(&owner, id(&service), &showroom).await, 1.0);
    assert_eq!(
        inventory_accounts(&owner).await,
        (inventory_before, cogs_before)
    );
    let credit = format!("/api/v1/credit-notes/{}", text(&done["credit_note_id"]));
    let credit = owner.get(&credit).await.expect(200);
    assert_eq!(decimal(&credit["total_inc_vat"]), dec("690.00"));
}

#[actix_web::test]
async fn test_non_stock_service_cannot_be_made_a_kit() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    // Without a barcode, as Python sends it.
    let parent = json!({
        "our_ref": "SERVICE-KIT",
        "name": "Service kit",
        "design": "Service kit",
        "fabric": "-",
        "till_no_stock_required": true,
    });
    let parent = owner.post("/api/v1/skus", parent).await.expect(201);
    assert_eq!(parent["till_no_stock_required"], true);
    let component = sku("SERVICE-KIT-COMPONENT").create(&owner).await;
    let recipe = json!({"lines": [{"component_sku_id": component["id"], "qty": 1}]});
    let bom = format!("{}/bom", sku_path(&parent));
    assert_eq!(owner.put(&bom, recipe.clone()).await.status(), 409);
    edit(&owner, &parent, json!({"till_no_stock_required": false})).await;
    owner.put(&bom, recipe).await.expect(200);
    let back = json!({"till_no_stock_required": true});
    let refused = owner.patch(&sku_path(&parent), back).await;
    assert_eq!(refused.status(), 409);
}

/// Python remembers the opted-in SKUs, not the lines: a line finished from a pick is marked
/// too when the same SKU is also sold without one.
#[actix_web::test]
async fn test_no_stock_mark_covers_every_line_of_the_sku() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let warehouse = app.location_id(&owner, "Kramerville").await;
    let kit = stocked_kit(&owner, "NO-STOCK-MARK", (&warehouse, 1), (&warehouse, 4)).await;
    let body = json!({"sku_id": kit.parent, "qty": 1});
    let pick = owner.post("/api/v1/picks", body).await.expect(201);
    let confirm = format!("/api/v1/picks/{}/confirm", id(&pick));
    owner.post(&confirm, json!({})).await.expect(200);
    // The recipe goes and the SKU becomes a service while its pick is still open.
    app.sql(
        "DELETE FROM sku_bom_lines WHERE parent_sku_id = $1::uuid",
        &[&kit.parent],
    );
    app.sql(
        "UPDATE skus SET till_no_stock_required = true WHERE id = $1::uuid",
        &[&kit.parent],
    );
    let sale = json!({
        "location_id": showroom,
        "lines": [{"sku_id": kit.parent, "qty": 1}, {"sku_id": kit.parent, "qty": 2}],
        "pick_ids": [pick["id"]],
        "tender": "cash",
    });
    let sale = owner.post(SALES, sale).await.expect(201);
    assert_eq!(sale["lines"][0]["till_no_stock_required"], true);
    assert_eq!(sale["lines"][1]["till_no_stock_required"], true);
    // So the kit's parts cannot come back into stock through this line.
    let refused = owner
        .post("/api/v1/returns", return_of(&sale, &showroom, "restock"))
        .await;
    refused.expect(400);
    let message = "Non-stock till services cannot be restocked";
    assert!(refused.detail().contains(message), "{}", refused.text());
}
