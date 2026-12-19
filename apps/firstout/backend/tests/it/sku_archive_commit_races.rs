//! A SKU archived while a purchase order is being written must not get onto it.
//!
//! Python pauses the request at one of its commits and archives the SKU there. Here a row
//! lock stops the request at the same place: after that commit, before it locks the SKU.

use futures_util::future::join;
use serde_json::{Value, json};

use crate::support::{
    TestApp,
    factories::{
        concurrency::RowLock,
        purchasing::create_supplier,
        rows::column,
        skus::{archive_row, id, sku},
    },
};

const SETTINGS: &str = "SELECT count(*) FROM team_settings WHERE team_id = $1::uuid";
const ORDERS: &str = "SELECT count(*) FROM purchase_orders WHERE team_id = $1::uuid";

fn count(app: &TestApp, query: &str) -> Value {
    app.rows(query, &[&app.team_id().to_string()])[0]["count"].clone()
}

// Invoices no longer create team settings on first use (pricing reads them), so only a
// purchase order commits settings before its SKU validation.
#[actix_web::test]
async fn test_first_settings_commit_precedes_archived_sku_validation() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_supplier(&owner, "Archive race supplier").await;
    let sku = sku("RACE-EXISTING").create(&owner).await;
    app.sql("DELETE FROM team_settings", &[]);

    let mut archiving = RowLock::hold(&app, "SELECT id FROM skus WHERE id = $1::uuid", id(&sku));
    let order = async {
        let lines = json!([{"sku_id": sku["id"], "qty": 1, "factory_unit_amount": "10"}]);
        let body = json!({"supplier_id": supplier, "lines": lines});
        owner.post("/api/v1/purchase-orders", body).await
    };
    let archive = async {
        archiving.wait_for_waiting(1).await;
        // The request committed the settings before it came to the SKU.
        assert_eq!(count(&app, SETTINGS), 1);
        archiving.change(
            "UPDATE skus SET is_archived = true, archived_at = now() AT TIME ZONE 'UTC' WHERE id = $1::uuid",
            id(&sku),
        );
        archiving.release();
    };
    let (refused, ()) = join(order, archive).await;
    assert_eq!(refused.status(), 400, "{}", refused.text());
    assert!(refused.detail().contains("Restore SKU"));
    assert_eq!(column(&app, "skus", "is_archived", id(&sku)), "true");
    assert_eq!(count(&app, SETTINGS), 1);
    assert_eq!(count(&app, ORDERS), 0);
}

#[actix_web::test]
async fn test_new_po_sku_is_revalidated_after_creation_commit() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_supplier(&owner, "Archive race supplier").await;
    let lines =
        json!([{"description": "Unmatched product", "qty": 1, "factory_unit_amount": "10"}]);
    let pending = owner
        .post(
            "/api/v1/purchase-orders",
            json!({"supplier_id": supplier, "submit_for_approval": true, "lines": lines}),
        )
        .await
        .expect(201);
    let line_id = id(&pending["lines"][0]);
    let path = format!(
        "/api/v1/purchase-orders/{}/lines/{line_id}/sku",
        id(&pending)
    );

    // Adding a SKU passes this lock on the business. Locking SKUs for an order does not.
    let mut team = RowLock::hold_as_written(
        &app,
        "SELECT id FROM teams WHERE id = $1::uuid FOR KEY SHARE",
        &app.team_id().to_string(),
    );
    let attach = async {
        let body = json!({
            "our_ref": "RACE-NEW-ATTACHMENT",
            "our_barcode": "RACE-NEW-ATTACHMENT",
            "name": "New archived product",
            "design": "NEW-RACE",
            "fabric": "-",
        });
        owner.post(&path, body).await
    };
    let archive = async {
        team.wait_for_waiting(1).await;
        let created = app.value(
            "SELECT jsonb_build_object('id', id) AS value FROM skus WHERE our_ref = 'RACE-NEW-ATTACHMENT'",
            &[],
        );
        assert!(created.is_object(), "the new SKU is not committed yet");
        archive_row(&app, &created);
        team.release();
        created
    };
    let (refused, created) = join(attach, archive).await;
    assert_eq!(refused.status(), 400, "{}", refused.text());
    assert!(refused.detail().contains("Restore SKU"));
    assert_eq!(column(&app, "po_lines", "sku_id", line_id), Value::Null);
    let sku_id = id(&created);
    assert_eq!(column(&app, "skus", "is_archived", sku_id), "true");
    let preferred = column(&app, "skus", "preferred_supplier_id", sku_id);
    assert_eq!(preferred, Value::Null);
    let prices = app.rows(
        "SELECT id FROM sku_supplier_prices WHERE sku_id = $1::uuid",
        &[sku_id],
    );
    assert!(prices.is_empty());
}
