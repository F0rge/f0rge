//! Warehouse record workspaces: the list endpoints' rows and fields, plus derived columns.

use std::collections::BTreeMap;

use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, TestApp,
    factories::{
        fulfilment::{invoice_delivery, paid_till_sale},
        ledger::{id_of, list, post_empty},
        purchasing::{create_supplier, receive},
        record_workspace::query,
        rows::create,
        skus::stocked_kit,
    },
};

/// Columns the workspace adds to each list endpoint's own response model.
const DERIVED: [(&str, &[&str]); 4] = [
    ("transfers", &["line_count", "total_qty", "is_closed"]),
    ("picks", &["is_closed", "item_label"]),
    ("deliveries", &["is_closed", "source_number"]),
    ("inbound-orders", &["is_received"]),
];

type Rows = BTreeMap<String, Value>;

fn by_id(rows: &[Value]) -> Rows {
    rows.iter()
        .map(|row| (id_of(row).to_owned(), row.clone()))
        .collect()
}

/// Python's `_ok`: an empty object when there is nothing to send.
async fn post(client: &Client, path: &str, body: Value, status: u16) -> Value {
    let path = format!("/api/v1/{path}");
    client.post(&path, body).await.expect(status)
}

/// What the list endpoint returns for the records the workspace lists.
async fn endpoint_rows(client: &Client, resource: &str) -> Rows {
    let path = match resource {
        "transfers" | "picks" => {
            let rows = client.get(&format!("/api/v1/{resource}")).await.expect(200);
            return by_id(list(&rows));
        }
        "deliveries" => "/api/v1/deliveries?limit=100",
        _ => "/api/v1/purchase-orders?limit=100",
    };
    let page = client.get(path).await.expect(200);
    assert!(page["total"].as_i64().unwrap() <= 100);
    let mut rows = by_id(list(&page["items"]));
    if resource == "inbound-orders" {
        rows.retain(|_, row| {
            let status = row["status"].as_str().unwrap();
            ["on_water", "landed", "received"].contains(&status) && row["is_archive"] == false
        });
    }
    rows
}

async fn workspace_rows(client: &Client, resource: &str) -> Rows {
    let everything = json!({"lifecycle": "all", "limit": 100});
    let result = query(client, resource, everything).await;
    let items = list(&result["items"]);
    assert_eq!(result["total"], items.len());
    by_id(items)
}

async fn counts(client: &Client, resource: &str) -> (i64, i64) {
    let counts = query(client, resource, json!({})).await["counts"].clone();
    assert_eq!(counts.as_object().unwrap().len(), 2, "{counts}");
    let of = |lifecycle: &str| counts[lifecycle].as_i64().unwrap();
    (of("active"), of("archived"))
}

fn ids(result: &Value) -> Vec<&str> {
    list(&result["items"]).iter().map(id_of).collect()
}

#[actix_web::test]
async fn test_warehouse_workspaces_derive_columns_and_lifecycles() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sale = paid_till_sale(&app, &owner, "WWS").await;
    let (sku_id, bedford) = (&sale.sku_id, &sale.location_id);
    let kramerville = app.location_id(&owner, "Kramerville").await;

    // A received transfer (from the sale's setup) and an open draft.
    let draft = json!({
        "from_location_id": bedford,
        "to_location_id": kramerville,
        "lines": [{"sku_id": sku_id, "qty": 1}],
    });
    let draft = create(&owner, "transfers", draft).await;
    let transfers = workspace_rows(&owner, "transfers").await;
    let received = transfers
        .values()
        .find(|transfer| transfer["status"] == "received")
        .unwrap();
    assert_eq!(received["line_count"], 1);
    assert_eq!(received["total_qty"], "2");
    assert_eq!(received["is_closed"], true);
    assert_eq!(transfers[&draft]["total_qty"], "1");
    assert_eq!(transfers[&draft]["is_closed"], false);
    let received = id_of(received);
    let active = query(&owner, "transfers", json!({})).await;
    let listed = ids(&active);
    assert!(listed.contains(&draft.as_str()) && !listed.contains(&received));
    assert_eq!(active["counts"], json!({"active": 1, "archived": 1}));
    // Derived columns filter and sort over HTTP like stored ones.
    let sorted = json!({
        "lifecycle": "all",
        "sort": {"field": "total_qty", "direction": "desc"},
    });
    let sorted = query(&owner, "transfers", sorted).await;
    assert_eq!(ids(&sorted), [received, draft.as_str()]);
    let over_one = json!({
        "lifecycle": "all",
        "filters": [{"field": "total_qty", "operator": "gt", "value": 1}],
    });
    let over_one = query(&owner, "transfers", over_one).await;
    assert_eq!(ids(&over_one), [received]);

    // Cancelled and staged picks are closed, a draft is open; all labelled by their kit.
    let place = kramerville.as_str();
    let kit = stocked_kit(&owner, "WWS-KIT", (place, 1), (place, 4)).await;
    owner
        .patch(
            &format!("/api/v1/skus/{}", kit.parent),
            json!({"name": "WWS dining set"}),
        )
        .await
        .expect(200);
    let pick = json!({"sku_id": kit.parent, "qty": 1});
    let cancelled = create(&owner, "picks", pick.clone()).await;
    let cancel = format!("picks/{cancelled}/cancel");
    post(&owner, &cancel, json!({}), 200).await;
    let staged = create(&owner, "picks", pick.clone()).await;
    let split = json!({"confirm_split": true});
    post(&owner, &format!("picks/{staged}/confirm"), split, 200).await;
    let completed = post(&owner, &format!("picks/{staged}/complete"), json!({}), 200).await;
    assert_eq!(completed["status"], "staged");
    let open = create(&owner, "picks", pick).await;
    let picks = workspace_rows(&owner, "picks").await;
    assert_eq!(picks[&cancelled]["is_closed"], true);
    assert_eq!(picks[&staged]["is_closed"], true);
    assert_eq!(picks[&open]["is_closed"], false);
    assert_eq!(picks[&open]["item_label"], "WWS-KIT-SET — WWS dining set");
    assert_eq!(counts(&owner, "picks").await, (1, 2));

    // A cancelled delivery, then an open one that is delivered; both numbered by their invoice.
    let payload = invoice_delivery(&sale.invoice_id, bedford);
    let first = create(&owner, "deliveries", payload.clone()).await;
    let cancel = format!("deliveries/{first}/cancel");
    post(&owner, &cancel, json!({}), 200).await;
    let delivery = post(&owner, "deliveries", payload, 201).await;
    let second = id_of(&delivery);
    let deliveries = workspace_rows(&owner, "deliveries").await;
    assert_eq!(deliveries[&first]["is_closed"], true);
    assert_eq!(deliveries[second]["is_closed"], false);
    assert_ne!(delivery["invoice_number"], Value::Null);
    assert_eq!(
        deliveries[second]["source_number"],
        delivery["invoice_number"]
    );
    assert_labelled_by_delivery_number(&app, &owner, &first, second).await;
    assert_eq!(counts(&owner, "deliveries").await, (1, 1));
    for step in ["pack", "complete"] {
        let path = format!("deliveries/{second}/{step}");
        post(&owner, &path, json!({}), 200).await;
    }
    assert_eq!(counts(&owner, "deliveries").await, (0, 2));

    // Inbound orders: on the water and received; open purchase orders stay out.
    let supplier = create_supplier(&owner, "WWS Supplier").await;
    let order = json!({
        "supplier_id": supplier,
        "lines": [{"sku_id": sku_id, "qty": 1, "factory_unit_amount": "100.00"}],
    });
    let open_order = create(&owner, "purchase-orders", order.clone()).await;
    let on_water = create(&owner, "purchase-orders", order).await;
    let ship = format!("purchase-orders/{on_water}/on-water");
    post(&owner, &ship, json!({}), 200).await;
    let inbound = workspace_rows(&owner, "inbound-orders").await;
    assert!(!inbound.contains_key(&open_order));
    assert_eq!(inbound[&on_water]["is_received"], false);
    let received: Vec<&Value> = inbound
        .values()
        .filter(|row| row["status"] == "received")
        .map(|row| &row["is_received"])
        .collect();
    assert_eq!(received, [&json!(true)]);

    // Read-only: every bulk action is refused before any record is touched.
    for (resource, _) in DERIVED {
        let path = format!("/api/v1/record-workspaces/{resource}/preflight");
        let body = json!({"ids": [Uuid::new_v4()], "action": "archive"});
        let refused = owner.post(&path, body).await;
        assert_eq!(refused.status(), 400, "{resource}: {}", refused.text());
    }

    // No read gate beyond membership, as on the list endpoints: Books holds none of the warehouse
    // keys and Warehouse cannot see costs, yet each sees exactly what its list endpoint returns.
    for role in ["books", "warehouse"] {
        let colleague = app.staff(&format!("wws-{role}@example.com"), role).await;
        for (resource, derived) in DERIVED {
            let listed = endpoint_rows(&colleague, resource).await;
            assert!(!listed.is_empty(), "{resource}");
            let mut rows = workspace_rows(&colleague, resource).await;
            for row in rows.values_mut() {
                let fields = row.as_object_mut().unwrap();
                fields.retain(|key, _| !derived.contains(&key.as_str()));
            }
            assert_eq!(rows, listed, "{role}, {resource}");
        }
    }
}

/// Labelled (and sorted by default) by delivery number, not the invoice number it also carries.
/// Python asks the internal `label` function; over HTTP the label shows only as the default
/// order. Both deliveries are of one invoice, and rows with equal labels are in the order of
/// their IDs, so the later ID gets the lower number: only the number can put it first.
async fn assert_labelled_by_delivery_number(app: &TestApp, owner: &Client, a: &str, b: &str) {
    let (low, high) = if a < b { (a, b) } else { (b, a) };
    let changed = app.sql(
        "UPDATE deliveries SET delivery_number = 'DLV-0000' WHERE id = $1::uuid",
        &[high],
    );
    assert_eq!(changed, 1);
    let sorted = query(owner, "deliveries", json!({"lifecycle": "all"})).await;
    assert_eq!(ids(&sorted), [high, low]);
}

#[actix_web::test]
async fn test_transfer_workspace_hides_line_cost_without_stock_cost_view() {
    async fn costs(client: &Client, transfer: &str) -> Vec<Value> {
        let rows = workspace_rows(client, "transfers").await;
        list(&rows[transfer]["lines"])
            .iter()
            .map(|line| {
                line.get("unit_cost_zar")
                    .expect("unit_cost_zar is present")
                    .clone()
            })
            .collect()
    }
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sku = receive(&app, &owner, "WWS-COST", 1, "Kramerville").await;
    let draft = json!({
        "from_location_id": app.location_id(&owner, "Kramerville").await,
        "to_location_id": app.location_id(&owner, "Bedfordview").await,
        "lines": [{"sku_id": sku["id"], "qty": 1}],
    });
    let draft = create(&owner, "transfers", draft).await;
    post_empty(&owner, &format!("/api/v1/transfers/{draft}/dispatch"))
        .await
        .expect(200);

    let shown = costs(&owner, &draft).await;
    assert!(!shown.is_empty());
    for cost in &shown {
        assert!(
            cost.as_str().unwrap().parse::<f64>().unwrap() > 0.0,
            "{cost}"
        );
    }
    // No stock.cost.view.
    let warehouse = app.staff("warehouse-po@example.com", "warehouse").await;
    assert_eq!(
        costs(&warehouse, &draft).await,
        vec![Value::Null; shown.len()]
    );
}
