//! Purchase orders can wait for SKUs, then be approved.

use serde_json::{Value, json};

use crate::support::{
    Client, Response, TestApp,
    factories::{
        document_intake::confirm_proforma,
        ledger::{list, post_empty},
        locations::location,
        parties::create_zar_supplier,
        purchase_orders::{
            ORDERS, land_order, landing_form, loose_line, order_line, order_path, raise_order,
            receive_order,
        },
        purchasing::create_supplier,
        skus::sku,
        values::{dec, decimal, text},
    },
    row,
};

/// The order's only line without a SKU.
#[track_caller]
fn line_without_sku(order: &Value) -> &Value {
    let mut waiting = list(&order["lines"])
        .iter()
        .filter(|line| line["needs_sku"] == true);
    waiting
        .next()
        .unwrap_or_else(|| panic!("every line has a SKU: {order}"))
}

async fn approve(client: &Client, order: &Value) -> Response {
    post_empty(client, &format!("{}/approve", order_path(order))).await
}

#[actix_web::test]
async fn test_unmatched_line_forces_pending_and_blocks_approve() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier_id = create_supplier(&owner, "Unmatched Supplier").await;
    let item = sku("UNM-1").create(&owner).await;
    let mut loose = loose_line("Loose cushion", 3, "20.00");
    loose["supplier_code"] = json!("LOOSE-1");
    loose["notes"] = json!("colour tbc");
    let lines = json!([order_line(&item, 1, "10.00"), loose]);
    let order = raise_order(&owner, &supplier_id, lines).await;
    assert_eq!(order["status"], "pending_approval");
    assert_eq!(order["needs_sku_count"], 1);
    let missing = line_without_sku(&order);
    assert_eq!(missing.get("sku_id"), Some(&Value::Null));
    assert_eq!(missing["description"], "Loose cushion");
    assert_eq!(missing["supplier_code"], "LOOSE-1");

    let refused = approve(&owner, &order).await;
    assert_eq!(refused.status(), 400, "{}", refused.text());
    for part in ["1 line without a SKU", "before approving"] {
        assert!(refused.detail().contains(part), "{}", refused.text());
    }
    let stored = owner.get(&order_path(&order)).await.json();
    assert_eq!(stored["status"], "pending_approval");
}

#[actix_web::test]
async fn test_duplicate_sku_rejected_and_two_blank_lines_allowed() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier_id = create_supplier(&owner, "Dup Supplier").await;
    let item = sku("DUP-1").create(&owner).await;
    let lines = [order_line(&item, 1, "10.00"), order_line(&item, 2, "10.00")];
    let body = json!({"supplier_id": supplier_id, "lines": lines});
    let duplicate = owner.post(ORDERS, body).await;
    assert_eq!(duplicate.status(), 400, "{}", duplicate.text());
    assert!(duplicate.detail().contains("Duplicate SKU"));

    let lines = json!([
        loose_line("First unknown", 1, "5.00"),
        loose_line("Second unknown", 1, "6.00")
    ]);
    let blank = raise_order(&owner, &supplier_id, lines).await;
    assert_eq!(blank["needs_sku_count"], 2);
    assert_eq!(blank["status"], "pending_approval");
}

#[actix_web::test]
async fn test_buyer_edits_lines_and_warehouse_cannot() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier_id = create_supplier(&owner, "Edit Supplier").await;
    let first = sku("EDT-1").create(&owner).await;
    let second = sku("EDT-2").create(&owner).await;
    let (first_id, second_id) = (text(&first["id"]), text(&second["id"]));
    let mut keep = order_line(&first, 1, "10.00");
    keep["description"] = json!("Keep me");
    let mut fill = loose_line("Fill me", 2, "15.00");
    fill["supplier_code"] = json!("FILL");
    let lines = json!([keep, fill, loose_line("Drop me", 1, "8.00")]);
    let order = raise_order(&owner, &supplier_id, lines).await;
    let path = order_path(&order);
    let kept = row(&order["lines"], "sku_id", first_id);
    let fill = row(&order["lines"], "description", "Fill me");

    let buyer = app.staff("buyer-pending-sku@example.com", "buyer").await;
    let changes = json!({
        "supplier_ref": "INV-44",
        "notes": "Cindy filled the SKU",
        "lines": [
            {
                "id": kept["id"],
                "sku_id": first_id,
                "description": "Keep me",
                "qty": 4,
                "factory_unit_amount": "11.50",
            },
            {
                "id": fill["id"],
                "sku_id": second_id,
                "supplier_code": "FILL",
                "description": "Filled from the catalogue",
                "qty": 6,
                "factory_unit_amount": "18.00",
            },
            loose_line("Added while pending", 1, "9.00"),
        ],
    });
    let edited = buyer.patch(&path, changes).await.expect(200);
    assert_eq!(edited["supplier_ref"], "INV-44");
    assert_eq!(edited["needs_sku_count"], 1);
    assert_eq!(list(&edited["lines"]).len(), 3);
    let updated_kept = row(&edited["lines"], "sku_id", first_id);
    assert_eq!(updated_kept["qty"].as_f64(), Some(4.0));
    assert_eq!(decimal(&updated_kept["factory_unit_amount"]), dec("11.50"));
    let filled = row(&edited["lines"], "sku_id", second_id);
    assert_eq!(filled["description"], "Filled from the catalogue");
    let added = line_without_sku(&edited);

    let changes = json!({
        "lines": [
            {
                "id": updated_kept["id"],
                "sku_id": first_id,
                "qty": 4,
                "factory_unit_amount": "11.50",
                "description": "Keep me",
            },
            {
                "id": filled["id"],
                "sku_id": second_id,
                "qty": 6,
                "factory_unit_amount": "18.00",
                "description": "Filled from the catalogue",
            },
        ],
    });
    let removed = buyer.patch(&path, changes).await.expect(200);
    assert_eq!(removed["needs_sku_count"], 0, "{removed}");
    for line in list(&removed["lines"]) {
        assert_ne!(line["id"], added["id"]);
    }

    let approved = approve(&owner, &order).await.expect(200);
    assert_eq!(approved["status"], "open");

    let late = json!({
        "lines": [{
            "id": updated_kept["id"],
            "sku_id": first_id,
            "qty": 1,
            "factory_unit_amount": "11.50",
            "description": "Too late",
        }],
    });
    let locked = buyer.patch(&path, late).await;
    assert_eq!(locked.status(), 409, "{}", locked.text());

    let warehouse = app
        .staff("warehouse-pending-sku@example.com", "warehouse")
        .await;
    let change = json!({"lines": [loose_line("Warehouse should not edit this", 1, "1.00")]});
    let forbidden = warehouse.patch(&path, change).await;
    assert_eq!(forbidden.status(), 403, "{}", forbidden.text());
}

#[actix_web::test]
async fn test_inline_sku_create_then_approve() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier_id = create_supplier(&owner, "Inline Supplier").await;
    let mut loose = loose_line("Navy square cushion", 5, "42.50");
    loose["supplier_code"] = json!("NAV-SQ");
    let order = raise_order(&owner, &supplier_id, json!([loose])).await;
    let line_id = text(&order["lines"][0]["id"]);
    let path = format!("{}/lines/{line_id}/sku", order_path(&order));
    let new_sku = |our_ref: &str, name: &str| {
        json!({
            "our_ref": our_ref,
            "our_barcode": format!("csv:{our_ref}"),
            "name": name,
            "design": format!("csv:{our_ref}"),
            "fabric": "-",
        })
    };
    let buyer = app.staff("buyer-inline-sku@example.com", "buyer").await;
    let created = buyer
        .post(&path, new_sku("NAV-SQ", "Navy square cushion"))
        .await
        .expect(200);
    let line = &created["lines"][0];
    assert_eq!(line["needs_sku"], false);
    assert_eq!(line["our_ref"], "NAV-SQ");
    assert_eq!(line["our_barcode"], "csv:NAV-SQ");
    assert_eq!(created["needs_sku_count"], 0);

    let sku_id = text(&line["sku_id"]);
    let item = owner
        .get(&format!("/api/v1/skus/{sku_id}"))
        .await
        .expect(200);
    assert_eq!(item["preferred_supplier_id"], supplier_id);

    let prices = app.rows(
        "SELECT supplier_sku, latest_price::text AS latest_price FROM sku_supplier_prices
         WHERE sku_id = $1::uuid",
        &[sku_id],
    );
    assert_eq!(prices.len(), 1, "{prices:?}");
    assert_eq!(prices[0]["supplier_sku"], "NAV-SQ");
    assert_eq!(decimal(&prices[0]["latest_price"]), dec("42.50"));

    let again = buyer.post(&path, new_sku("NAV-SQ-2", "Duplicate")).await;
    assert_eq!(again.status(), 409, "{}", again.text());

    let approved = approve(&owner, &order).await.expect(200);
    assert_eq!(approved["status"], "open");
}

#[actix_web::test]
async fn test_downstream_steps_refuse_a_line_without_a_sku() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier_id = create_supplier(&owner, "Downstream Supplier").await;
    let item = sku("DWN-1").create(&owner).await;
    let sku_id = text(&item["id"]);
    let lines = json!([
        order_line(&item, 2, "10.00"),
        loose_line("No code yet", 1, "12.00")
    ]);
    let order = raise_order(&owner, &supplier_id, lines).await;
    let path = order_path(&order);

    let on_water = post_empty(&owner, &format!("{path}/on-water")).await;
    assert!(
        on_water.detail().contains("before this step"),
        "{}",
        on_water.text()
    );
    let sheet = owner.get(&format!("{path}/packing-sheet")).await;
    let place = location("Pending SKU bay").create(&owner).await;
    let received = receive_order(&owner, &order, text(&place["id"])).await;
    let form = landing_form(
        "1.00",
        ["FAC", "10.00", "ZAR"],
        ["FRE", "1.00", "ZAR"],
        ["CLR", "1.00", "ZAR"],
    );
    let landed = land_order(&owner, &order, &form).await;
    for (step, refused) in [
        ("on-water", on_water),
        ("packing sheet", sheet),
        ("receive", received),
        ("land", landed),
    ] {
        assert_eq!(refused.status(), 400, "{step}: {}", refused.text());
        assert!(
            refused.detail().contains("without a SKU"),
            "{step}: {}",
            refused.text()
        );
    }

    let inventory = owner.get("/api/v1/inventory").await.json();
    for stock in list(&inventory) {
        if stock["sku_id"] == sku_id {
            assert_eq!(stock["on_order"].as_f64(), Some(0.0));
        }
    }

    let minimum = json!({"reorder_min": 5});
    owner
        .patch(&format!("/api/v1/skus/{sku_id}"), minimum)
        .await
        .expect(200);
    let reorder = owner.get("/api/v1/reorder").await.expect(200);
    let listed = row(&reorder, "sku_id", sku_id);
    assert_eq!(listed["on_order"].as_f64(), Some(0.0));
    for line in list(&reorder) {
        assert!(!text(&line["sku_id"]).is_empty() && !text(&line["our_ref"]).is_empty());
    }

    let stored = owner.get(&path).await.json();
    assert_eq!(stored["status"], "pending_approval");
}

#[actix_web::test]
async fn test_needs_skus_filter() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier_id = create_supplier(&owner, "Filter Supplier").await;
    let item = sku("FLT-1").create(&owner).await;
    let lines = json!([order_line(&item, 1, "10.00")]);
    let complete = raise_order(&owner, &supplier_id, lines).await;
    let lines = json!([loose_line("Still blank", 1, "10.00")]);
    let waiting = raise_order(&owner, &supplier_id, lines).await;

    let listed = owner
        .get(&format!("{ORDERS}?needs_skus=true&limit=50"))
        .await
        .expect(200);
    let found = row(&listed["items"], "id", text(&waiting["id"]));
    assert_eq!(found["needs_sku_count"], 1);
    for order in list(&listed["items"]) {
        assert_ne!(order["id"], complete["id"]);
    }
}

#[actix_web::test]
async fn test_proforma_confirm_keeps_unmatched_lines_pending() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier_id = create_zar_supplier(&owner, "Proforma Wait Co").await;
    let item = sku("PFW-1").create(&owner).await;
    let payload = json!({
        "supplier_id": supplier_id,
        "document_number": "PF-WAIT-1",
        "document_date": "2026-03-01",
        "currency": "ZAR",
        "payment_terms": "Balance before dispatch",
        "lines": [
            {
                "supplier_code": "KNOWN",
                "description": "Known cushion",
                "qty": 2,
                "unit_price": "100.00",
                "sku_id": item["id"],
                "skip": false,
            },
            {
                "supplier_code": "UNKNOWN",
                "description": "Uncoded throw",
                "qty": 1,
                "unit_price": "80.00",
                "sku_id": null,
                "skip": false,
            },
        ],
    });
    let saved = confirm_proforma(&owner, &payload).await.expect(200);
    let order = &saved["purchase_order"];
    assert_eq!(order["status"], "pending_approval");
    assert_eq!(order["supplier_ref"], "PF-WAIT-1");
    assert_eq!(order["notes"], "Balance before dispatch");
    assert_eq!(order["needs_sku_count"], 1);
    let unmatched = line_without_sku(order);
    assert_eq!(unmatched.get("sku_id"), Some(&Value::Null));
    assert_eq!(unmatched["description"], "Uncoded throw");
    assert_eq!(unmatched["supplier_code"], "UNKNOWN");
}

#[actix_web::test]
async fn test_repeated_line_id_replaces_each_field_with_the_last_edit() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_supplier(&owner, "Repeated line supplier").await;
    let item = sku("REPEATED-PO-LINE").create(&owner).await;
    let order = raise_order(
        &owner,
        &supplier,
        json!([loose_line("Original", 2, "10.00")]),
    )
    .await;
    let id = &order["lines"][0]["id"];
    let saved = owner.patch(&order_path(&order), json!({
        "lines": [
            {"id": id, "sku_id": item["id"], "description": "Temporary", "qty": 3, "factory_unit_amount": "30.00"},
            {"id": id, "sku_id": null, "description": "Original", "qty": 2, "factory_unit_amount": "10.00"},
        ]
    })).await.expect(200);
    assert_eq!(saved["lines"], order["lines"]);
    assert_eq!(saved["needs_sku_count"], 1);
}

#[actix_web::test]
async fn test_pending_line_ids_are_resolved_before_flushing_the_batch() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_supplier(&owner, "Pending validation order").await;
    let order = raise_order(
        &owner,
        &supplier,
        json!([loose_line("Original", 2, "10.00")]),
    )
    .await;

    let changes = |with_insert: bool| {
        let edit = json!({"id": order["lines"][0]["id"], "description": "Too precise",
                          "qty": 2, "factory_unit_amount": "0.00001"});
        let unknown = json!({"id": "ffffffff-ffff-ffff-ffff-ffffffffffff", "description": "Unknown",
                             "qty": 1, "factory_unit_amount": "10"});
        let mut lines = vec![edit];
        if with_insert {
            lines.push(loose_line("Flush here", 1, "10"));
        }
        lines.push(unknown);
        json!({"notes": "Must roll back", "lines": lines})
    };
    let path = order_path(&order);
    let before = owner.get(&path).await.expect(200);
    let response = owner.patch(&path, changes(false)).await;
    assert_eq!(response.status(), 404, "{}", response.text());
    assert_eq!(response.detail(), "Purchase order line not found");
    let response = owner.patch(&path, changes(true)).await;
    assert_eq!(response.status(), 500, "{}", response.text());
    let stored = owner.get(&path).await.expect(200);
    assert_eq!(stored["lines"], before["lines"]);
    assert_eq!(stored["notes"], before["notes"]);
}
