//! Two submissions of one document at the same moment apply it once.

use std::time::Duration;

use actix_web::http::Method;
use serde_json::{Value, json};

use crate::support::{
    Client, Response, TestApp,
    factories::{
        concurrency::RowLock,
        rows::{create, insert},
        skus::sku,
        stock::inventory_row,
    },
};

/// A document one step away from moving stock.
struct Document {
    id: String,
    line_id: Option<String>,
    /// The request that moves the stock.
    action: String,
    payload: Value,
}

async fn prepare(
    app: &TestApp,
    client: &Client,
    kind: &str,
    sku_id: &str,
    location_id: &str,
) -> Document {
    if kind == "purchase-orders" {
        let supplier = create(client, "suppliers", json!({"name": "W4 Supplier"})).await;
        let order = json!({
            "supplier_id": supplier,
            "lines": [{"sku_id": sku_id, "qty": 2, "factory_unit_amount": "100"}],
        });
        let id = create(client, kind, order).await;
        // Start from a landed order. Leave another order's worth on order so the
        // on-order validation alone cannot stop a duplicate receipt.
        app.sql(
            "UPDATE purchase_orders SET status = 'landed' WHERE id = $1::uuid",
            &[&id],
        );
        app.sql(
            "UPDATE po_lines SET unit_cost_zar = 100 WHERE po_id = $1::uuid",
            &[&id],
        );
        insert(app, "sku_stock", json!({"sku_id": sku_id, "on_order": 4}));
        return Document {
            payload: json!({"purchase_order_id": id, "location_id": location_id}),
            action: "/api/v1/receive".into(),
            line_id: None,
            id,
        };
    }
    let mut draft = json!({"location_id": location_id});
    if kind == "adjustments" {
        draft["reason"] = json!("opening");
    }
    let path = format!("/api/v1/{kind}");
    let document = client.post(&path, draft).await.expect(201);
    let id = document["id"].as_str().unwrap().to_owned();
    let line = if kind == "adjustments" {
        let line = json!({"sku_id": sku_id, "qty_delta": 2, "unit_cost_zar": "100"});
        client
            .post(&format!("{path}/{id}/lines"), line)
            .await
            .expect(201)
    } else {
        let line = document["lines"][0]["id"].as_str().unwrap();
        client
            .patch(
                &format!("{path}/{id}/lines/{line}"),
                json!({"counted_qty": 7}),
            )
            .await
            .expect(200)
    };
    Document {
        action: format!("{path}/{id}/complete"),
        payload: Value::Null,
        line_id: Some(line["id"].as_str().unwrap().to_owned()),
        id,
    }
}

fn spawn(
    client: &Client,
    method: Method,
    path: &str,
    body: Value,
) -> actix_web::rt::task::JoinHandle<Response> {
    let request = client.request(method, path).json(body);
    actix_web::rt::spawn(request.send())
}

/// Python holds the first request's transaction open until the second one waits for it.
/// Here the document's row is held until both requests are under way: the first in the
/// queue finishes first, and the second sees what it left.
#[actix_web::test]
async fn test_concurrent_stock_document_transition_applies_once() {
    let receiving = (
        "purchase-orders",
        "received",
        "Purchase order already received",
        "receive",
    );
    let adjusting = (
        "adjustments",
        "completed",
        "Adjustment is not a draft",
        "adjustment",
    );
    let counting = (
        "stocktakes",
        "completed",
        "Stocktake is not in progress",
        "stocktake",
    );
    for ((kind, status, conflict, source), competing) in [
        (receiving, "receive"),
        (adjusting, "complete"),
        (adjusting, "cancel"),
        (adjusting, "edit"),
        (counting, "complete"),
        (counting, "cancel"),
        (counting, "edit"),
    ] {
        let case = format!("{kind} {competing}");
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let locations = owner.get("/api/v1/locations").await.expect(200);
        let location_id = locations[0]["id"].as_str().unwrap();
        let item = sku("W4-SKU").opening(location_id, 5).create(&owner).await;
        let sku_id = item["id"].as_str().unwrap();
        let document = prepare(&app, &owner, kind, sku_id, location_id).await;

        let table = match kind {
            "purchase-orders" => "purchase_orders",
            "adjustments" => "stock_adjustments",
            _ => "stocktakes",
        };
        let row = format!("SELECT id FROM {table} WHERE id = $1::uuid");
        let mut lock = RowLock::hold(&app, &row, &document.id);
        let first = spawn(
            &owner,
            Method::POST,
            &document.action,
            document.payload.clone(),
        );
        lock.wait_for_waiting(1).await;
        let path = document.action.trim_end_matches("/complete");
        let second = match competing {
            "cancel" => spawn(&owner, Method::POST, &format!("{path}/cancel"), Value::Null),
            "edit" => {
                let change = if kind == "stocktakes" {
                    json!({"counted_qty": null})
                } else {
                    json!({"qty_delta": 8})
                };
                let line = document.line_id.as_deref().unwrap();
                spawn(
                    &owner,
                    Method::PATCH,
                    &format!("{path}/lines/{line}"),
                    change,
                )
            }
            _ => spawn(
                &owner,
                Method::POST,
                &document.action,
                document.payload.clone(),
            ),
        };
        lock.wait_for_waiting(2).await;
        lock.release();
        let (first, second) = actix_web::rt::time::timeout(Duration::from_secs(10), async {
            (first.await.unwrap(), second.await.unwrap())
        })
        .await
        .unwrap_or_else(|_| panic!("{case}: no answer"));

        assert_eq!(first.status(), 200, "{case}: {}", first.text());
        assert_eq!(first.json()["status"], status, "{case}");
        assert_eq!(second.status(), 409, "{case}: {}", second.text());
        assert_eq!(second.json()["detail"], conflict, "{case}");
        let stock = inventory_row(&owner, sku_id).await;
        assert_eq!(stock["on_hand"].as_f64(), Some(7.0), "{case}");
        let on_order = if kind == "purchase-orders" { 2.0 } else { 0.0 };
        assert_eq!(stock["on_order"].as_f64(), Some(on_order), "{case}");

        let audits = app.rows(
            "SELECT id FROM unit_cost_audit WHERE sku_id = $1::uuid AND source = $2",
            &[sku_id, source],
        );
        assert_eq!(audits.len(), 1, "{case}");
        if kind == "adjustments" {
            let journals = app.rows(
                "SELECT id FROM journal_entries WHERE document_id = $1::uuid AND document_type = 'stock_adjustment'",
                &[&document.id],
            );
            assert_eq!(journals.len(), 1, "{case}");
        }
    }
}

#[actix_web::test]
async fn test_distinct_po_receipts_take_the_python_stock_advisory_lock_before_the_counter() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let locations = owner.get("/api/v1/locations").await.expect(200);
    let location_id = locations[0]["id"].as_str().unwrap();
    let item = sku("PO-STOCK-LOCK")
        .opening(location_id, 5)
        .create(&owner)
        .await;
    let sku_id = item["id"].as_str().unwrap();
    let rust_order = prepare(&app, &owner, "purchase-orders", sku_id, location_id).await;
    let supplier = create(
        &owner,
        "suppliers",
        json!({"name": "Python Receipt Supplier"}),
    )
    .await;
    let python_id = create(
        &owner,
        "purchase-orders",
        json!({"supplier_id": supplier,
        "lines": [{"sku_id": sku_id, "qty": 2, "factory_unit_amount": "100"}]}),
    )
    .await;
    app.sql(
        "UPDATE purchase_orders SET status = 'landed' WHERE id = $1::uuid",
        &[&python_id],
    );
    app.sql(
        "UPDATE po_lines SET unit_cost_zar = 100 WHERE po_id = $1::uuid",
        &[&python_id],
    );

    // Reproduce the legacy receipt's locks on the second PO and the shared stock key.
    let mut python = RowLock::hold(
        &app,
        "SELECT id FROM purchase_orders WHERE id = $1::uuid",
        &python_id,
    );
    python.change(
        "SELECT pg_advisory_xact_lock(hashtextextended($1, 0))",
        &format!("firstout:stock:{location_id}:{sku_id}"),
    );
    let receiving = spawn(&owner, Method::POST, &rust_order.action, rust_order.payload);
    python.wait_for_waiting(1).await;

    // Python can now flush its staged counter update without waiting on the Rust request.
    // NOWAIT fails immediately if Rust took the counter row before waiting on the advisory lock.
    python.change(
        "SELECT sku_id FROM sku_stock WHERE sku_id = $1::uuid FOR UPDATE NOWAIT",
        sku_id,
    );
    python.release();
    let response = actix_web::rt::time::timeout(Duration::from_secs(10), receiving)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(response.status(), 200, "{}", response.text());
    assert_eq!(response.json()["status"], "received");
    assert_eq!(
        inventory_row(&owner, sku_id).await["on_order"].as_f64(),
        Some(2.0)
    );
    assert_eq!(
        owner
            .get(&format!("/api/v1/purchase-orders/{python_id}"))
            .await
            .expect(200)["status"],
        "landed"
    );
}
