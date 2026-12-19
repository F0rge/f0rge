//! Bills link to the purchase order whose goods or landing invoices they bill.

use std::collections::BTreeMap;

use actix_web::http::Method;
use serde_json::{Value, json};

use crate::support::{
    Client, Response, TestApp,
    factories::{
        purchasing::{LANDING_FILES, create_supplier},
        skus::sku,
        values::text,
    },
};

/// An order for two sofas, landed with the invoices `<ref>-F`, `<ref>-FR` and `<ref>-CL`.
async fn landed_po(client: &Client, supplier_id: &str, reference: &str) -> Value {
    let sofa = sku(reference)
        .with("name", format!("Sofa {reference}"))
        .with("design", "Design")
        .with("fabric", "Fabric")
        .create(client)
        .await;
    let lines = json!([{"sku_id": sofa["id"], "qty": 2, "factory_unit_amount": "100.00"}]);
    let po = client
        .post(
            "/api/v1/purchase-orders",
            json!({"supplier_id": supplier_id, "lines": lines}),
        )
        .await
        .expect(201);
    let path = po_path(&po);
    client.post(&format!("{path}/on-water"), Value::Null).await;
    let numbers = ["F", "FR", "CL"].map(|suffix| format!("{reference}-{suffix}"));
    let landing = [
        ("fx_to_zar", "18.50"),
        ("factory_invoice_number", &numbers[0]),
        ("factory_amount", "200.00"),
        ("factory_currency", "USD"),
        ("freight_invoice_number", &numbers[1]),
        ("freight_amount", "100.00"),
        ("freight_currency", "ZAR"),
        ("clearance_invoice_number", &numbers[2]),
        ("clearance_amount", "50.00"),
        ("clearance_currency", "ZAR"),
    ];
    let request = client
        .request(Method::POST, &format!("{path}/land"))
        .multipart(&landing, &LANDING_FILES);
    request.send().await.expect(200)
}

fn po_path(po: &Value) -> String {
    format!("/api/v1/purchase-orders/{}", text(&po["id"]))
}

/// Posts a draft rand bill of 100.00, with other fields of the request on top.
async fn bill(client: &Client, supplier_id: &str, reference: &str, more: Value) -> Response {
    let mut body = json!({
        "supplier_id": supplier_id,
        "supplier_ref": reference,
        "issue_date": "2026-09-01",
        "currency": "ZAR",
        "approval_status": "draft",
        "lines": [{"description": "Landing", "qty": 1, "unit_amount": "100.00"}],
    });
    body.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    client.post("/api/v1/bills", body).await
}

/// The bill of each landing invoice, by kind.
fn bills_by_kind(po: &Value) -> BTreeMap<&str, &Value> {
    let landings = po["bills"].as_array().unwrap().iter();
    landings
        .map(|landing| (text(&landing["kind"]), landing.get("bill_id").unwrap()))
        .collect()
}

#[actix_web::test]
async fn test_a_bill_links_to_its_purchase_order_and_the_po_shows_it() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let factory = create_supplier(&owner, "Link Factory").await;
    let shipper = create_supplier(&owner, "Link Shipper").await;
    let po = landed_po(&owner, &factory, "LNK").await;
    let before = owner.get(&po_path(&po)).await.expect(200);
    let landings = before["bills"].as_array().unwrap().iter();
    let bill_ids: Vec<_> = landings.map(|landing| landing.get("bill_id")).collect();
    assert_eq!(bill_ids, [Some(&Value::Null); 3]);

    let factory_bill = bill(
        &owner,
        &factory,
        "LNK-F",
        json!({"purchase_order_id": po["id"], "currency": "USD", "fx_to_zar": "18.5"}),
    )
    .await
    .expect(201);
    assert_eq!(factory_bill["purchase_order_id"], po["id"]);
    // A freight bill is from another supplier: it links through its landing invoice number.
    let link = json!({"purchase_order_id": po["id"]});
    let freight_bill = bill(&owner, &shipper, "lnk-fr", link).await.expect(201);

    let shown = owner.get(&po_path(&po)).await.expect(200);
    assert_eq!(
        bills_by_kind(&shown),
        BTreeMap::from([
            ("factory", &factory_bill["id"]),
            ("freight", &freight_bill["id"]),
            ("clearance", &Value::Null),
        ])
    );
    let linked = shown["linked_bills"].as_array().unwrap().iter();
    let linked: Vec<&str> = linked.map(|link| text(&link["bill_number"])).collect();
    let mut numbers = [&factory_bill, &freight_bill].map(|bill| text(&bill["bill_number"]));
    numbers.sort_unstable();
    assert_eq!(linked, numbers);

    // A discarded draft no longer counts, so the landing invoice offers a bill again.
    let path = format!("/api/v1/bills/{}", text(&freight_bill["id"]));
    assert_eq!(owner.delete(&path).await.status(), 204);
    let shown = owner.get(&po_path(&po)).await.expect(200);
    assert_eq!(bills_by_kind(&shown)["freight"], &Value::Null);
}

#[actix_web::test]
async fn test_a_bill_cannot_link_to_another_suppliers_purchase_order() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let factory = create_supplier(&owner, "Own Factory").await;
    let stranger = create_supplier(&owner, "Stranger").await;
    let po = landed_po(&owner, &factory, "OWN").await;
    let link = json!({"purchase_order_id": po["id"]});

    let refused = bill(&owner, &stranger, "RANDOM-1", link.clone()).await;
    assert_eq!(refused.status(), 400);
    assert!(refused.detail().contains("another supplier"));
    let nowhere = json!({"purchase_order_id": "00000000-0000-0000-0000-000000000000"});
    let missing = bill(&owner, &factory, "X-1", nowhere).await;
    assert_eq!(missing.status(), 404);

    // A draft can be linked and unlinked later; an approved bill cannot change its link.
    let draft = bill(&owner, &factory, "OWN-9", json!({})).await.expect(201);
    let path = format!("/api/v1/bills/{}", text(&draft["id"]));
    let linked = owner.patch(&path, link.clone()).await.expect(200);
    assert_eq!(linked["purchase_order_id"], po["id"]);
    let unlinked = owner
        .patch(&path, json!({"purchase_order_id": null}))
        .await
        .expect(200);
    assert_eq!(unlinked.get("purchase_order_id"), Some(&Value::Null));
    let approved = json!({"approval_status": "approved"});
    let approved = bill(&owner, &factory, "OWN-10", approved).await.expect(201);
    let path = format!("/api/v1/bills/{}", text(&approved["id"]));
    assert_eq!(owner.patch(&path, link).await.status(), 400);
}
