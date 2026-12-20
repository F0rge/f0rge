//! V2-S12 reorder minimum and draft PO creation.

use rust_decimal::Decimal;
use serde_json::{Value, json};

use crate::support::{
    Client, Response, TestApp,
    factories::{
        ledger::{id_of, list},
        parties::create_zar_supplier,
        purchase_orders::{order_line, order_path, raise_order, ship_order},
        purchasing::create_supplier,
        reorder::{low_sku, reorder_item},
        roles::create_role,
        rows::{insert, owner_id},
        values::{dec, decimal, text},
    },
    pdf, row,
};

const COST: &str = "stock.cost.view";

async fn draft_orders(client: &Client, sku_ids: &[&str], amounts: Value) -> Response {
    let body = json!({"sku_ids": sku_ids, "factory_unit_amounts": amounts});
    client.post("/api/v1/reorder/draft-po", body).await
}

/// Draft orders without typed prices: the field is not sent at all.
async fn draft_without_amounts(client: &Client, sku_ids: &[&str]) -> Response {
    let body = json!({"sku_ids": sku_ids});
    client.post("/api/v1/reorder/draft-po", body).await
}

/// The SKU's row, which must be on the list.
async fn listed(client: &Client, sku_id: &str) -> Value {
    let item = reorder_item(client, sku_id).await;
    item.unwrap_or_else(|| panic!("{sku_id} is not on the reorder list"))
}

#[actix_web::test]
async fn test_sku_at_or_above_min_and_null_reorder_min_not_listed() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_supplier(&owner, "Reorder Supplier B").await;
    let supplier = Some(supplier.as_str());
    let at_min = low_sku(&app, &owner, "RO-S12-AT-MIN", 5, Some(5), supplier).await;
    let above_min = low_sku(&app, &owner, "RO-S12-ABOVE", 8, Some(5), supplier).await;
    let no_min = low_sku(&app, &owner, "RO-S12-NO-MIN", 1, None, None).await;

    for item in [at_min, above_min, no_min] {
        assert_eq!(reorder_item(&owner, id_of(&item)).await, None);
    }
}

#[actix_web::test]
async fn test_open_po_qty_counts_as_on_order() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_supplier(&owner, "Reorder Supplier C").await;
    let item = low_sku(&app, &owner, "RO-S12-OPEN-PO", 2, Some(10), Some(&supplier)).await;

    let before = listed(&owner, id_of(&item)).await;
    assert_eq!(before["suggested_qty"].as_f64(), Some(8.0));

    raise_order(&owner, &supplier, json!([order_line(&item, 5, "50.00")])).await;

    let after = listed(&owner, id_of(&item)).await;
    assert_eq!(after["on_order"].as_f64(), Some(5.0));
    assert_eq!(after["suggested_qty"].as_f64(), Some(3.0));
}

#[actix_web::test]
async fn test_reorder_landed_cost_requires_stock_cost_view() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_supplier(&owner, "Reorder Cost Supplier").await;
    let item = low_sku(&app, &owner, "RO-S12-COST", 3, Some(10), Some(&supplier)).await;
    let sku_id = id_of(&item);
    insert(
        &app,
        "unit_cost_audit",
        json!({"sku_id": sku_id, "changed_by_user_id": owner_id(&app), "source": "land",
               "new_cost_zar": "123.45"}),
    );
    let role = create_role(&owner, "Reorder cost reader", &[COST]).await;

    let reader = app
        .staff("cost-reader-reorder@example.com", text(&role["slug"]))
        .await;
    let person = reader.get("/api/v1/auth/me").await.expect(200);
    assert!(list(&person["permissions"]).contains(&json!(COST)));
    let visible = listed(&reader, sku_id).await;
    assert_eq!(decimal(&visible["last_landed_cost_zar"]), dec("123.45"));
    assert_eq!(visible["suggested_qty"].as_f64(), Some(7.0));
    assert_eq!(visible["preferred_supplier_name"], "Reorder Cost Supplier");

    let mut masked = visible.clone();
    masked["last_landed_cost_zar"] = Value::Null;
    for role in ["warehouse", "till"] {
        let restricted = app
            .staff(&format!("{role}-reorder@example.com"), role)
            .await;
        let person = restricted.get("/api/v1/auth/me").await.expect(200);
        assert!(!list(&person["permissions"]).contains(&json!(COST)));
        assert_eq!(listed(&restricted, sku_id).await, masked, "{role}");
    }
}

#[actix_web::test]
async fn test_reorder_requires_explicit_factory_amount_without_trustworthy_history() {
    for legacy_placeholder in [false, true] {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let supplier = create_supplier(&owner, "Reorder Supplier D").await;
        let item = low_sku(&app, &owner, "RO-S12-DRAFT", 4, Some(10), Some(&supplier)).await;
        let sku_id = id_of(&item);
        if legacy_placeholder {
            raise_order(&owner, &supplier, json!([order_line(&item, 1, "1")])).await;
        }

        let missing = draft_without_amounts(&owner, &[sku_id]).await;
        assert_eq!(missing.status(), 400, "{}", missing.text());
        assert!(missing.detail().contains("RO-S12-DRAFT"));
        let waiting = listed(&owner, sku_id).await;
        let on_order = if legacy_placeholder { 1.0 } else { 0.0 };
        assert_eq!(waiting["on_order"].as_f64(), Some(on_order));
        assert_eq!(waiting["requires_factory_unit_amount"], true);

        let amounts = json!({sku_id: {"supplier_id": supplier, "amount": "74.25"}});
        let drafted = draft_orders(&owner, &[sku_id], amounts).await.expect(201);
        let orders = list(&drafted["purchase_orders"]);
        assert_eq!(orders.len(), 1);
        let order = &orders[0];
        assert_eq!(order["status"], "open");
        assert_eq!(order["supplier_id"], supplier);
        assert_eq!(list(&order["lines"]).len(), 1);
        let line = &order["lines"][0];
        assert_eq!(line["sku_id"], sku_id);
        assert_eq!(line["qty"].as_f64(), Some(6.0 - on_order));
        assert_eq!(decimal(&line["factory_unit_amount"]), dec("74.25"));
        let printed = owner.get(&format!("{}/pdf", order_path(order))).await;
        assert_eq!(printed.status(), 200, "{}", printed.text());
        assert!(pdf::text(printed.bytes()).contains("74.25"));
    }
}

#[actix_web::test]
async fn test_reorder_only_reuses_history_from_the_preferred_supplier() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let preferred = create_zar_supplier(&owner, "Preferred Factory").await;
    let other = create_zar_supplier(&owner, "Other Factory").await;
    let known = low_sku(&app, &owner, "RO-KNOWN", 1, Some(5), Some(&other)).await;
    let unknown = low_sku(&app, &owner, "RO-OTHER-PRICE", 1, Some(5), Some(&preferred)).await;
    let lines = json!([
        order_line(&known, 1, "27.20"),
        order_line(&unknown, 1, "2.50")
    ]);
    raise_order(&owner, &other, lines).await;
    let (known, unknown) = (id_of(&known), id_of(&unknown));
    let item = listed(&owner, known).await;
    assert_eq!(item["requires_factory_unit_amount"], false);
    let item = listed(&owner, unknown).await;
    assert_eq!(item["requires_factory_unit_amount"], true);

    let missing = draft_without_amounts(&owner, &[known, unknown]).await;
    assert_eq!(missing.status(), 400, "{}", missing.text());
    assert!(missing.detail().contains("RO-OTHER-PRICE"));
    let item = listed(&owner, known).await;
    assert_eq!(item["on_order"].as_f64(), Some(1.0));

    let amount = |supplier: &str| json!({unknown: {"supplier_id": supplier, "amount": "55"}});
    let stale = draft_orders(&owner, &[known, unknown], amount(&other)).await;
    assert_eq!(stale.status(), 400, "{}", stale.text());
    assert!(stale.detail().contains("preferred supplier"));

    let limit = json!({"po_approval_threshold_zar": "100"});
    owner.patch("/api/v1/settings", limit).await.expect(200);
    let buyer = app.staff("buyer-s12-ro@example.com", "buyer").await;
    let drafted = draft_orders(&buyer, &[known, unknown], amount(&preferred)).await;
    let drafted = drafted.expect(201);
    for (supplier, amount, status) in [
        (&other, "27.20", "open"),
        (&preferred, "55", "pending_approval"),
    ] {
        let order = row(&drafted["purchase_orders"], "supplier_id", supplier);
        let price = &order["lines"][0]["factory_unit_amount"];
        assert_eq!(decimal(price), dec(amount));
        assert_eq!(order["status"], status);
    }
}

#[actix_web::test]
async fn test_draft_po_missing_preferred_supplier_returns_400() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let item = low_sku(&app, &owner, "RO-S12-NO-SUP", 1, Some(5), None).await;

    let refused = draft_without_amounts(&owner, &[id_of(&item)]).await;
    assert_eq!(refused.status(), 400, "{}", refused.text());
    assert_eq!(refused.json()["detail"], "Preferred supplier is required");
}

/// What a supplier asks for, beside the SKU and the supplier.
fn supply(app: &TestApp, sku_id: &str, supplier_id: &str, terms: Value) {
    let mut price = terms;
    price["sku_id"] = json!(sku_id);
    price["supplier_id"] = json!(supplier_id);
    insert(app, "sku_supplier_prices", price);
}

fn order_up_to(app: &TestApp, sku_id: &str, level: i64) {
    let changed = app.sql(
        "UPDATE skus SET order_up_to = $2::int WHERE id = $1::uuid",
        &[sku_id, &level.to_string()],
    );
    assert_eq!(changed, 1);
}

#[actix_web::test]
async fn test_order_up_to_and_supplier_rounding_shape_the_suggestion() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_supplier(&owner, "Reorder Supplier Packs").await;
    let other = create_supplier(&owner, "Reorder Supplier Other").await;
    let low = async |our_ref: &str, opening: i64| {
        let item = low_sku(&app, &owner, our_ref, opening, Some(10), Some(&supplier)).await;
        id_of(&item).to_owned()
    };

    // Below the minimum without order-up-to: need = reorder_min - stock.
    let plain = low("RO-PLAIN", 3).await;
    // With order-up-to: need = order_up_to - stock.
    let up_to = low("RO-UPTO", 3).await;
    order_up_to(&app, &up_to, 20);
    let packed = low("RO-PACK", 3).await;
    supply(&app, &packed, &supplier, json!({"pack_multiple": 4}));
    let minimum = low("RO-MOQ", 8).await;
    supply(&app, &minimum, &supplier, json!({"min_order_qty": 10}));
    let both = low("RO-BOTH", 8).await;
    order_up_to(&app, &both, 12);
    supply(
        &app,
        &both,
        &supplier,
        json!({"min_order_qty": 5, "pack_multiple": 4}),
    );
    // A price row for another supplier does not apply.
    let elsewhere = low("RO-ELSEWHERE", 3).await;
    supply(&app, &elsewhere, &other, json!({"pack_multiple": 50}));
    let stopped = low("RO-STOPPED", 3).await;
    let changed = app.sql(
        "UPDATE skus SET do_not_reorder = true WHERE id = $1::uuid",
        &[&stopped],
    );
    assert_eq!(changed, 1);

    for (sku_id, shape) in [
        (&plain, [None, Some(7), None, None, Some(7)]),
        (&up_to, [Some(20), Some(17), None, None, Some(17)]),
        (&packed, [None, Some(7), None, Some(4), Some(8)]),
        (&minimum, [None, Some(2), Some(10), None, Some(10)]),
        (&both, [Some(12), Some(4), Some(5), Some(4), Some(8)]),
        (&elsewhere, [None, Some(7), None, None, Some(7)]),
    ] {
        let item = listed(&owner, sku_id).await;
        let fields = [
            "order_up_to",
            "need_qty",
            "min_order_qty",
            "pack_multiple",
            "suggested_qty",
        ];
        let found = fields.map(|field| {
            let value = item.get(field).unwrap_or_else(|| panic!("no {field}"));
            assert!(value.is_null() || value.is_number(), "{field}: {value}");
            value.as_f64()
        });
        assert_eq!(found, shape.map(|part| part.map(f64::from)), "{item}");
    }
    // Do not reorder: still sells, never listed.
    assert_eq!(reorder_item(&owner, &stopped).await, None);

    let wanted = [
        (&plain, 7.0),
        (&up_to, 17.0),
        (&packed, 8.0),
        (&minimum, 10.0),
        (&both, 8.0),
    ];
    let sku_ids = wanted.map(|(sku_id, _)| sku_id.as_str());
    let mut amounts = json!({});
    for sku_id in sku_ids {
        amounts[sku_id] = json!({"supplier_id": supplier, "amount": "50"});
    }
    let drafted = draft_orders(&owner, &sku_ids, amounts).await.expect(201);
    let orders = list(&drafted["purchase_orders"]);
    assert_eq!(orders.len(), 1);
    assert_eq!(list(&orders[0]["lines"]).len(), wanted.len());
    for (sku_id, quantity) in wanted {
        let line = row(&orders[0]["lines"], "sku_id", sku_id);
        assert_eq!(line["qty"].as_f64(), Some(quantity), "{line}");
    }
    let refused = draft_without_amounts(&owner, &[&stopped]).await;
    assert_eq!(refused.status(), 400, "{}", refused.text());
}

/// Python calls `on_order_by_sku_id`. The SKU overview prints its answer.
async fn shared_on_order(client: &Client, sku_id: &str) -> Decimal {
    let path = format!("/api/v1/skus/{sku_id}/overview");
    let overview = client.get(&path).await.expect(200);
    dec(&overview["stock"]["on_order"].to_string())
}

/// Pins the two "on order" definitions together: the reorder list's own SQL, and the figure
/// the catalogue table and the SKU overview read. A change to either side alone fails here.
#[actix_web::test]
async fn test_reorder_on_order_matches_the_shared_on_order_figure() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_supplier(&owner, "Reorder Supplier On Order").await;
    let mut skus = Vec::new();
    for index in 0..4 {
        let our_ref = format!("RO-ONORDER-{index}");
        skus.push(low_sku(&app, &owner, &our_ref, 1, Some(1000), Some(&supplier)).await);
    }
    let [on_water, open_line, archived, mixed] = &skus[..] else {
        unreachable!()
    };
    let order = async |item: &Value, quantity: i64| {
        let lines = json!([order_line(item, quantity, "10.00")]);
        raise_order(&owner, &supplier, lines).await
    };
    // On the water: counted through sku_stock.on_order.
    let shipped = order(on_water, 7).await;
    ship_order(&owner, &shipped).await;
    // An open purchase order line.
    order(open_line, 5).await;
    // An archived open purchase order, and a landed one, count nothing extra.
    let hidden = order(archived, 4).await;
    let landed = order(mixed, 6).await;
    for (change, order) in [("is_archive = true", hidden), ("status = 'landed'", landed)] {
        let update = format!("UPDATE purchase_orders SET {change} WHERE id = $1::uuid");
        assert_eq!(app.sql(&update, &[id_of(&order)]), 1);
    }
    // Both sources at once.
    order(mixed, 3).await;
    let update = "UPDATE sku_stock SET on_order = 2 WHERE sku_id = $1::uuid";
    if app.sql(update, &[id_of(mixed)]) == 0 {
        let stock = json!({"sku_id": mixed["id"], "on_order": 2});
        insert(&app, "sku_stock", stock);
    }

    for (item, expected) in [
        (on_water, "7"),
        (open_line, "5"),
        (archived, "0"),
        (mixed, "5"),
    ] {
        let shared = shared_on_order(&owner, id_of(item)).await;
        let on_list = listed(&owner, id_of(item)).await;
        assert_eq!(dec(&on_list["on_order"].to_string()), shared, "{on_list}");
        assert_eq!(shared, dec(expected), "{on_list}");
    }
}

#[actix_web::test]
async fn test_reorder_validates_every_line_before_creating_supplier_drafts() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let first = create_supplier(&owner, "First preflight supplier").await;
    let second = create_supplier(&owner, "Second preflight supplier").await;
    let valid = low_sku(&app, &owner, "RO-PREFLIGHT-GOOD", 5, Some(10), Some(&first)).await;
    let stale = low_sku(
        &app,
        &owner,
        "RO-PREFLIGHT-STALE",
        5,
        Some(10),
        Some(&second),
    )
    .await;
    let (a, b) = (id_of(&valid), id_of(&stale));
    app.sql("UPDATE skus SET order_up_to = 5 WHERE id = $1::uuid", &[b]);
    assert_eq!(listed(&owner, b).await["suggested_qty"].as_f64(), Some(0.0));

    let prices = json!({a: {"supplier_id": first, "amount": "10"},
                        b: {"supplier_id": second, "amount": "12"}});
    let failed = draft_orders(&owner, &[a, b], prices.clone()).await;
    assert_eq!(failed.status(), 500, "{}", failed.text());
    assert!(app.rows("SELECT id FROM purchase_orders", &[]).is_empty());

    app.sql("UPDATE skus SET order_up_to = 10 WHERE id = $1::uuid", &[b]);
    app.sql(
        "UPDATE suppliers SET is_archived = true WHERE id = $1::uuid",
        &[&second],
    );
    let failed = draft_orders(&owner, &[a, b], prices).await;
    assert_eq!(failed.status(), 400, "{}", failed.text());
    let drafts = app.rows("SELECT supplier_id, status FROM purchase_orders", &[]);
    assert_eq!(drafts, [json!({"supplier_id": first, "status": "open"})]);
}

#[actix_web::test]
async fn test_reorder_stops_after_a_durable_draft_whose_reload_fails() {
    use crate::support::factories::purchase_orders::hide_after_commit;
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let first = create_supplier(&owner, "First reload supplier").await;
    let second = create_supplier(&owner, "Second reload supplier").await;
    let a = low_sku(&app, &owner, "RO-RELOAD-A", 2, Some(10), Some(&first)).await;
    let b = low_sku(&app, &owner, "RO-RELOAD-B", 2, Some(10), Some(&second)).await;
    hide_after_commit(
        &app,
        "purchase_orders",
        "purchase_orders",
        "id",
        &format!("NEW.supplier_id = '{first}'::uuid"),
    );
    let (a, b) = (id_of(&a), id_of(&b));
    let prices = json!({a: {"supplier_id": first, "amount": "10"},
                        b: {"supplier_id": second, "amount": "12"}});
    let failed = draft_orders(&owner, &[a, b], prices).await;
    assert_eq!(failed.status(), 404, "{}", failed.text());
    assert_eq!(failed.detail(), "Purchase order not found");
    let drafts = app.rows("SELECT supplier_id, status FROM purchase_orders", &[]);
    assert_eq!(drafts, [json!({"supplier_id": first, "status": "open"})]);
}

#[actix_web::test]
async fn reorder_post_keeps_the_final_explicit_price_per_supplier() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_zar_supplier(&owner, "Reorder explicit price supplier").await;
    let other = create_zar_supplier(&owner, "Reorder history price supplier").await;
    let history = low_sku(
        &app,
        &owner,
        "RO-WIRE-MIXED-HISTORY",
        1,
        Some(10),
        Some(&supplier),
    )
    .await;
    let explicit = low_sku(
        &app,
        &owner,
        "RO-WIRE-EXPLICIT",
        1,
        Some(10),
        Some(&supplier),
    )
    .await;
    let history_only = low_sku(
        &app,
        &owner,
        "RO-WIRE-HISTORY-ONLY",
        1,
        Some(10),
        Some(&other),
    )
    .await;
    raise_order(&owner, &supplier, json!([order_line(&history, 1, "12.3")])).await;
    raise_order(
        &owner,
        &other,
        json!([order_line(&history_only, 1, "74.25")]),
    )
    .await;
    let (history, explicit, history_only) =
        (id_of(&history), id_of(&explicit), id_of(&history_only));
    let drafted = draft_orders(
        &owner,
        &[history, history_only, explicit],
        json!({explicit: {"supplier_id":supplier, "amount":"74.25"}}),
    )
    .await
    .expect(201);
    assert_eq!(list(&drafted["purchase_orders"]).len(), 2);

    let mixed = row(&drafted["purchase_orders"], "supplier_id", &supplier);
    let read = owner.get(&order_path(mixed)).await.expect(200);
    for (state, expected) in [(mixed, "74.25"), (&read, "74.2500")] {
        assert_eq!(
            row(&state["lines"], "sku_id", explicit)["factory_unit_amount"],
            expected
        );
        assert_eq!(
            row(&state["lines"], "sku_id", history)["factory_unit_amount"],
            "12.3000"
        );
    }
    let history_order = row(&drafted["purchase_orders"], "supplier_id", &other);
    let read = owner.get(&order_path(history_order)).await.expect(200);
    for state in [history_order, &read] {
        assert_eq!(
            row(&state["lines"], "sku_id", history_only)["factory_unit_amount"],
            "74.2500"
        );
    }
}
