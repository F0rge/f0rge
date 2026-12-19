//! Archived catalogue entries keep physical records but cannot start new business.

use actix_web::http::Method;
use serde_json::{Value, json};

use crate::support::{
    TestApp,
    factories::{
        customers::retail_customer,
        laybys::layby_payload,
        purchasing::create_supplier,
        rows::insert,
        skus::{archive_row, id, opening_sku, priced_sku, put_bom, sku, sku_path},
        storefront::{feed, shop},
    },
    row,
};

#[actix_web::test]
async fn test_archived_sku_cannot_start_new_business() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sku = priced_sku(&owner, "ARC-NEW", "1000").await;
    let customer = retail_customer(&owner, "Archived business buyer").await;
    let supplier = create_supplier(&owner, "Archived business vendor").await;
    let location = app.location_id(&owner, "Bedfordview").await;
    archive_row(&app, &sku);
    let line = json!({"sku_id": sku["id"], "qty": 1});
    let mut layby = layby_payload(&customer, &location, id(&sku), "500.00");
    layby["hold_stock"] = json!(false);
    let mut ordered = line.clone();
    ordered["factory_unit_amount"] = json!("10");
    for (path, body) in [
        ("/quotes", json!({"customer_id": customer, "lines": [line]})),
        ("/laybys", layby),
        (
            "/purchase-orders",
            json!({"supplier_id": supplier, "lines": [ordered]}),
        ),
        ("/picks", line.clone()),
        (
            "/till/sales",
            json!({"location_id": location, "tender": "cash", "lines": [line]}),
        ),
    ] {
        let refused = owner.post(&format!("/api/v1{path}"), body).await;
        assert_eq!(refused.status(), 400, "{path}: {}", refused.text());
        assert!(refused.text().contains("Restore SKU"), "{path}");
    }
}

#[actix_web::test]
async fn test_existing_archived_quote_can_finish_without_increase_or_copy() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sku = priced_sku(&owner, "ARC-QUOTE", "1000").await;
    let customer = retail_customer(&owner, "Archived quote buyer").await;
    let lines = |quantity: i64| json!([{"sku_id": sku["id"], "qty": quantity}]);
    let payload = json!({"customer_id": customer, "lines": lines(2)});
    let quote = owner.post("/api/v1/quotes", payload.clone()).await;
    let path = format!("/api/v1/quotes/{}", id(&quote.expect(201)));
    archive_row(&app, &sku);

    let kept = owner.patch(&path, json!({"lines": lines(2)})).await;
    kept.expect(200);
    let increase = owner.patch(&path, json!({"lines": lines(3)})).await;
    assert_eq!(increase.status(), 400);
    assert!(increase.text().contains("increasing"));
    let copied = owner.post("/api/v1/quotes", payload).await;
    assert_eq!(copied.status(), 400);
    let accepted = owner
        .post(&format!("{path}/accept"), json!({"hold_stock": false}))
        .await
        .expect(200);
    assert_eq!(accepted["lines"][0]["qty"], 2.0);
    let pick = json!({"sales_order_line_id": accepted["lines"][0]["id"]});
    owner.post("/api/v1/picks", pick).await.expect(201);
}

#[actix_web::test]
async fn test_archived_pending_po_keeps_its_existing_line_only() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sku = sku("ARC-PO").create(&owner).await;
    let supplier = create_supplier(&owner, "Archived pending vendor").await;
    let new_line = json!({"sku_id": sku["id"], "qty": 2, "factory_unit_amount": "10"});
    let order = owner
        .post(
            "/api/v1/purchase-orders",
            json!({"supplier_id": supplier, "submit_for_approval": true, "lines": [new_line]}),
        )
        .await
        .expect(201);
    let path = format!("/api/v1/purchase-orders/{}", id(&order));
    archive_row(&app, &sku);

    let mut line = new_line.clone();
    line["id"] = order["lines"][0]["id"].clone();
    let kept = owner.patch(&path, json!({"lines": [line]})).await;
    kept.expect(200);
    line["qty"] = json!(3);
    let increase = owner.patch(&path, json!({"lines": [line]})).await;
    assert_eq!(increase.status(), 400, "{}", increase.text());
    assert!(increase.text().contains("Restore SKU"));
    let reassigned = owner.patch(&path, json!({"lines": [new_line]})).await;
    assert_eq!(reassigned.status(), 400, "{}", reassigned.text());
    for step in ["approve", "on-water"] {
        let next = owner.post(&format!("{path}/{step}"), Value::Null).await;
        next.expect(200);
    }
    let current = owner.get(&sku_path(&sku)).await.json();
    assert_eq!(current["is_archived"], true);
}

#[actix_web::test]
async fn test_archived_stock_remains_visible_and_countable() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location = app.location_id(&owner, "Kramerville").await;
    let stocked = opening_sku(&owner, "ARC-STOCK", &location, 2, "100", None).await;
    let empty = sku("ARC-EMPTY").create(&owner).await;
    archive_row(&app, &stocked);
    archive_row(&app, &empty);

    let search = owner.get("/api/v1/search?q=ARC-STOCK").await.expect(200);
    assert_eq!(search["skus"], json!([]));
    let inventory = owner.get("/api/v1/inventory").await.json();
    let item = row(&inventory, "sku_id", id(&stocked));
    assert_eq!(item["is_archived"], true);
    assert_eq!(item["sellable"], false);
    assert_eq!(item["on_hand"], 2.0);
    let bins = owner.get("/api/v1/stock/by-bin").await.json();
    let in_bin = row(&bins["items"], "sku_id", id(&stocked));
    assert_eq!(in_bin["is_archived"], true);

    let started = owner
        .post("/api/v1/stocktakes", json!({"location_id": location}))
        .await
        .expect(201);
    let lines = started["lines"].as_array().unwrap();
    assert!(lines.iter().all(|line| line["sku_id"] != empty["id"]));
    let line = row(&started["lines"], "sku_id", id(&stocked));
    let path = format!("/api/v1/stocktakes/{}", id(&started));
    // A count may discover additional physical units; archive does not cap stock.
    owner
        .patch(
            &format!("{path}/lines/{}", id(line)),
            json!({"counted_qty": "2.5"}),
        )
        .await
        .expect(200);
    owner
        .post(&format!("{path}/complete"), Value::Null)
        .await
        .expect(200);
    let current = owner.get(&sku_path(&stocked)).await.json();
    assert_eq!(current["is_archived"], true);
}

#[actix_web::test]
async fn test_csv_import_requires_restore_before_editing_archived_sku() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sku = sku("ARC-CSV").create(&owner).await;
    archive_row(&app, &sku);
    let csv = "our_ref,name,category,retail_inc_vat\nARC-CSV,Changed,Lighting,1150\n";
    let preview = owner
        .request(Method::POST, "/api/v1/imports/preview")
        .multipart(
            &[],
            &[("inventory", "inventory.csv", "text/csv", csv.as_bytes())],
        )
        .send()
        .await
        .expect(200);
    assert_eq!(preview["ok"], false);
    assert!(preview["errors"].to_string().contains("Restore SKU"));
}

#[actix_web::test]
async fn test_prearchive_till_pick_completes_once_for_exact_quantity() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let warehouse = app.location_id(&owner, "Kramerville").await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let price = Some("1000");
    let stock = opening_sku(&owner, "ARC-PICK-PART", &warehouse, 2, "100", price).await;
    let product = priced_sku(&owner, "ARC-PICK-KIT", "1000").await;
    put_bom(&owner, id(&product), &[(id(&stock), 1)]).await;
    let pick = json!({"sku_id": product["id"], "qty": 1});
    let picked = owner.post("/api/v1/picks", pick).await.expect(201);
    let pick_path = format!("/api/v1/picks/{}", id(&picked));
    let confirm = format!("{pick_path}/confirm");
    owner.post(&confirm, json!({})).await.expect(200);
    archive_row(&app, &product);
    archive_row(&app, &stock);

    let sell = async |quantities: &[i64]| {
        let lines: Vec<Value> = quantities
            .iter()
            .map(|quantity| json!({"sku_id": product["id"], "qty": quantity}))
            .collect();
        let sale = json!({
            "location_id": showroom,
            "tender": "cash",
            "pick_id": picked["id"],
            "lines": lines,
        });
        owner.post("/api/v1/till/sales", sale).await
    };
    let increased = sell(&[2]).await;
    assert_eq!(increased.status(), 400, "{}", increased.text());
    let duplicated = sell(&[1, 1]).await;
    assert_eq!(duplicated.status(), 400, "{}", duplicated.text());
    sell(&[1]).await.expect(201);
    let repeated = sell(&[1]).await;
    assert_eq!(repeated.status(), 400, "{}", repeated.text());
    let cancel = format!("{pick_path}/cancel");
    let cancelled = owner.post(&cancel, Value::Null).await;
    assert_eq!(cancelled.status(), 409, "{}", cancelled.text());
    let current = owner.get(&sku_path(&product)).await.json();
    assert_eq!(current["is_archived"], true);
}

/// Python asks the two CRUDs; here their routes do: the shop's feed and the reorder list.
#[actix_web::test]
async fn test_archived_skus_are_absent_from_reorder_and_whole_public_group() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let shop = shop(&app, false).await;
    let products = [
        priced_sku(&owner, "ARC-FEED-0", "1000").await,
        priced_sku(&owner, "ARC-FEED-1", "1000").await,
    ];
    let group = insert(
        &app,
        "product_groups",
        json!({
            "title": "Archive test group",
            "options": {"Colour": ["A", "B"]},
            "storefront_published": true,
        }),
    );
    for (index, sku) in products.iter().enumerate() {
        app.sql(
            "UPDATE skus SET storefront_published = true, reorder_min = 10 WHERE id = $1::uuid",
            &[id(sku)],
        );
        insert(
            &app,
            "product_group_variants",
            json!({
                "product_group_id": group,
                "source_sku_id": sku["id"],
                "options": {"Colour": index.to_string()},
                "option_signature": index.to_string(),
            }),
        );
    }
    let published = feed(&shop, "").await;
    assert_eq!(published["products"].as_array().unwrap().len(), 2);
    archive_row(&app, &products[0]);
    // Keep a broken legacy publication group out as a whole; no partial variants.
    assert_eq!(feed(&shop, "").await["products"], json!([]));
    let reorders = owner.get("/api/v1/reorder").await.expect(200);
    let listed = |sku: &Value| {
        let rows = reorders.as_array().unwrap();
        rows.iter().any(|row| row["sku_id"] == sku["id"])
    };
    assert!(!listed(&products[0]));
    assert!(listed(&products[1]));
}
