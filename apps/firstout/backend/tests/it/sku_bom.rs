//! #573 F1 carton_count (A) and virtual kit BOM (B).

use serde_json::{Value, json};

use crate::support::{
    TestApp,
    factories::{
        skus::{id, opening_sku, priced_sku, put_bom, sku},
        stock::on_hand,
    },
    row,
};

#[actix_web::test]
async fn test_kit_till_consumes_components_one_parent_invoice_line() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let bedford = app.location_id(&owner, "Bedfordview").await;
    let frame = opening_sku(&owner, "KIT-TILL-FRAME", &bedford, 2, "1000.00", None).await;
    let cushion = opening_sku(&owner, "KIT-TILL-CUSHION", &bedford, 4, "200.00", None).await;
    let parent = priced_sku(&owner, "KIT-TILL-PARENT", "4000.00").await;
    put_bom(&owner, id(&parent), &[(id(&frame), 1), (id(&cushion), 2)]).await;

    let till = app.staff("till-po@example.com", "till").await;
    let sale = till
        .post(
            "/api/v1/till/sales",
            json!({
                "location_id": bedford,
                "lines": [{"sku_id": parent["id"], "qty": 1}],
                "tender": "cash",
            }),
        )
        .await
        .expect(201);
    assert_eq!(sale["subtotal_ex_vat"], "4000.00");
    let lines = sale["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["sku_id"], parent["id"]);
    assert_eq!(lines[0]["description"], parent["name"]);
    assert_eq!(lines[0]["qty"], 1.0);

    let invoice = format!("/api/v1/invoices/{}", sale["invoice_id"].as_str().unwrap());
    let invoice = owner.get(&invoice).await.expect(200);
    let lines = invoice["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["sku_id"], parent["id"]);

    assert_eq!(on_hand(&owner, id(&frame), &bedford).await, 1.0);
    assert_eq!(on_hand(&owner, id(&cushion), &bedford).await, 2.0);
    let inventory = owner.get("/api/v1/inventory").await.expect(200);
    let find = |rows: &Value, field: &str, wanted: &str| {
        let rows = rows.as_array().unwrap();
        rows.iter().find(|row| row[field] == wanted).cloned()
    };
    let place = find(&inventory, "sku_id", id(&parent))
        .and_then(|kit| find(&kit["locations"], "location_id", &bedford));
    if let Some(place) = place {
        assert_eq!(place["on_hand"], 0.0);
    }
}

#[actix_web::test]
async fn test_kit_till_short_component_returns_409() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let bedford = app.location_id(&owner, "Bedfordview").await;
    let frame = opening_sku(&owner, "KIT-SHORT-FRAME", &bedford, 1, "1000.00", None).await;
    let cushion = sku("KIT-SHORT-CUSHION").create(&owner).await;
    let parent = priced_sku(&owner, "KIT-SHORT-PARENT", "4000.00").await;
    put_bom(&owner, id(&parent), &[(id(&frame), 1), (id(&cushion), 1)]).await;

    let till = app.staff("till-po@example.com", "till").await;
    let sale = till
        .post(
            "/api/v1/till/sales",
            json!({
                "location_id": bedford,
                "lines": [{"sku_id": parent["id"], "qty": 1}],
                "tender": "cash",
            }),
        )
        .await
        .expect(409);
    let detail = &sale["detail"];
    assert_eq!(detail["code"], "kit_requires_pick");
    assert_eq!(detail["kits"].as_array().unwrap().len(), 1);
    let block = row(&detail["kits"], "sku_id", id(&parent));
    assert_eq!(block["sku_code"], parent["our_ref"]);
    assert_eq!(block["sku_name"], parent["name"]);
    assert_eq!(block["location_name"], "Bedfordview");
    assert_eq!(block["reason"], "missing_parts");
    let message = block["message"].as_str().unwrap();
    assert!(message.contains(parent["name"].as_str().unwrap()));
    assert!(message.contains(parent["our_ref"].as_str().unwrap()));
    assert!(message.contains("Bedfordview"));
    assert_eq!(detail["message"], block["message"]);

    let invoices = owner.get("/api/v1/invoices").await.expect(200);
    assert_eq!(invoices["items"], json!([]));
    assert_eq!(invoices["total"], 0);
    assert_eq!(on_hand(&owner, id(&frame), &bedford).await, 1.0);
}
