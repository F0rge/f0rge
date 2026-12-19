//! Named price lists and customer price resolution.

use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, TestApp,
    factories::{
        invoices::issue_invoice,
        parties::create_party,
        purchasing::receive,
        transfers::complete_transfer,
        values::{dec, decimal, text},
    },
};

const LISTS: &str = "/api/v1/price-lists";

/// Three of a new SKU at Bedfordview, at 1 000.00 retail and 800.00 wholesale.
async fn stock_sku_at_bedford(app: &TestApp, owner: &Client, our_ref: &str) -> String {
    let sku = receive(app, owner, our_ref, 3, "Kramerville").await;
    let sku_id = text(&sku["id"]).to_owned();
    let prices = json!({"retail_ex_vat": "1000.00", "wholesale_ex_vat": "800.00"});
    owner.patch(&format!("/api/v1/skus/{sku_id}"), prices).await;
    let kramerville = app.location_id(owner, "Kramerville").await;
    let bedford = app.location_id(owner, "Bedfordview").await;
    complete_transfer(owner, &kramerville, &bedford, &sku_id, 3).await;
    sku_id
}

async fn price_list(client: &Client, name: &str) -> String {
    let created = client.post(LISTS, json!({"name": name})).await.expect(201);
    text(&created["id"]).to_owned()
}

#[actix_web::test]
async fn test_customer_price_list_id_unknown_404_valid_get() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let body = json!({"name": "List Customer", "price_list_id": Uuid::new_v4()});
    let created = owner.post("/api/v1/customers", body).await;
    assert_eq!(created.status(), 404);

    let list_id = price_list(&owner, "Trade list").await;
    let body = json!({
        "name": "Assigned Customer",
        "customer_type": "trade",
        "price_list_id": list_id,
    });
    let customer = create_party(&owner, "customers", body).await;

    let path = format!("/api/v1/customers/{}", text(&customer["id"]));
    let fetched = owner.get(&path).await.expect(200);
    assert_eq!(fetched["price_list_id"], list_id);
}

#[actix_web::test]
async fn test_books_invoice_resolves_price_list() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sku_id = stock_sku_at_bedford(&app, &owner, "PL-BOOKS").await;

    let list_id = price_list(&owner, "Books list").await;
    let item = json!({"sku_id": sku_id, "unit_ex_vat": "900.00"});
    owner.put(&format!("{LISTS}/{list_id}/items"), item).await;

    let body = json!({
        "name": "Books trade list",
        "customer_type": "trade",
        "price_list_id": list_id,
    });
    let customer = create_party(&owner, "customers", body).await;

    let lines = json!([{"description": "Listed", "qty": 1, "sku_id": sku_id}]);
    let invoice = issue_invoice(&owner, text(&customer["id"]), "2026-09-01", lines).await;
    assert_eq!(decimal(&invoice["lines"][0]["unit_ex_vat"]), dec("900.00"));
}

#[actix_web::test]
async fn test_delete_preserves_assigned_price_list_until_explicitly_unassigned() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let list_id = price_list(&owner, "Protected assigned list").await;
    let list_path = format!("{LISTS}/{list_id}");
    let body = json!({"name": "Protected list customer", "price_list_id": list_id});
    let customer = create_party(&owner, "customers", body).await;
    let customer_path = format!("/api/v1/customers/{}", text(&customer["id"]));

    let blocked = owner.delete(&list_path).await;
    assert_eq!(blocked.status(), 409);
    assert!(blocked.text().contains("archive it instead"));
    assert_eq!(owner.get(&list_path).await.status(), 200);
    let kept = owner.get(&customer_path).await.expect(200);
    assert_eq!(kept["price_list_id"], list_id);

    let archived = owner
        .patch(
            &format!("{customer_path}/archive"),
            json!({"is_archived": true}),
        )
        .await;
    assert_eq!(archived.status(), 200);
    assert_eq!(owner.delete(&list_path).await.status(), 409);

    let unassigned = owner
        .patch(&customer_path, json!({"price_list_id": null}))
        .await
        .expect(200);
    assert_eq!(unassigned.get("price_list_id"), Some(&Value::Null));
    assert_eq!(owner.delete(&list_path).await.status(), 204);
    assert_eq!(owner.get(&list_path).await.status(), 404);
}
