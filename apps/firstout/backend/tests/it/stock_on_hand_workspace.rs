//! The SKU workspace fields behind the Stock on hand page: `held`, `stocked_at`,
//! `below_reorder_min`.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{
        record_workspace::query,
        rows::{insert, owner_id},
        skus::{id, insert_sku, opening_sku, sku, sku_path},
        values::{day, dec, decimal},
        workspace_data::{add_rows, merged},
    },
};

fn ids(rows: &Value) -> BTreeSet<String> {
    let rows = rows["items"].as_array().unwrap().iter();
    rows.map(|row| id(row).to_owned()).collect()
}

fn set(skus: &[&Value]) -> BTreeSet<String> {
    skus.iter().map(|sku| id(sku).to_owned()).collect()
}

fn stock(sku: &Value, location_id: &str, on_hand: i64) -> Value {
    json!({"sku_id": sku["id"], "location_id": location_id, "on_hand": on_hand})
}

/// One sales order or layby with one line for a SKU. `hold` is the order line's held
/// quantity, or whether the layby holds its stock.
struct Holding<'a> {
    kind: &'a str,
    number: &'a str,
    status: &'a str,
    qty: i64,
    hold: Value,
}

fn add_holding(app: &TestApp, customer: &str, location: &str, sku_id: &str, document: &Holding) {
    let totals = json!({
        "customer_id": customer, "subtotal_ex_vat": 0, "vat_amount": 0, "total_inc_vat": 0,
        "amount_paid": 0, "vat_rate": "0.15", "status": document.status,
    });
    let line = json!({"sku_id": sku_id, "qty": document.qty, "unit_ex_vat": 1});
    if document.kind == "sales_order" {
        let order =
            json!({"so_number": document.number, "hold_stock": false, "awaiting_stock": false});
        let order = insert(app, "sales_orders", merged(totals, &order));
        let held = json!({"sales_order_id": order, "held_qty": document.hold, "description": "x"});
        insert(app, "sales_order_lines", merged(line, &held));
    } else {
        let layby = json!({
            "layby_number": document.number,
            "location_id": location,
            "due_date": day(0),
            "hold_stock": document.hold,
            "created_by_user_id": owner_id(app),
        });
        let layby = insert(app, "laybys", merged(totals, &layby));
        insert(
            app,
            "layby_lines",
            merged(line, &json!({"layby_id": layby})),
        );
    }
}

#[actix_web::test]
async fn test_held_matches_the_overview_and_filters_and_sorts() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let kramerville = app.location_id(&owner, "Kramerville").await;
    let held = opening_sku(&owner, "SOH-HELD", &kramerville, 10, "1.00", None).await;
    let plain = sku("SOH-PLAIN").create(&owner).await;
    // An open sales order holding 2 and a stock-holding layby of 1, and documents that do not
    // count. Python's `_documents_holding`.
    let customer = insert(&app, "customers", json!({"name": "Overview customer"}));
    for (kind, number, status, qty, hold) in [
        ("sales_order", "SO-OVR-1", "open", 3, json!(2)),
        ("sales_order", "SO-OVR-2", "cancelled", 5, json!(5)),
        ("layby", "LB-OVR-1", "open", 1, json!(true)),
        ("layby", "LB-OVR-2", "open", 4, json!(false)),
    ] {
        let document = Holding {
            kind,
            number,
            status,
            qty,
            hold,
        };
        add_holding(&app, &customer, &kramerville, id(&held), &document);
    }
    app.sql(
        "INSERT INTO stock_reservations (id, sku_id, qty, holder_kind, holder_id, location_id)
         VALUES (gen_random_uuid(), $1::uuid, 2, 'basket', gen_random_uuid(), $2::uuid)",
        &[id(&held), &kramerville],
    );

    let overview = owner.get(&format!("{}/overview", sku_path(&held))).await;
    let overview = &overview.expect(200)["stock"];
    let kinds: Vec<&Value> = overview["held_documents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|document| &document["kind"])
        .collect();
    assert_eq!(kinds, ["sales_order", "layby"]);
    let sort = json!({"field": "held", "direction": "desc"});
    let rows = query(&owner, "skus", json!({"q": "SOH-", "sort": sort})).await;
    let found: Vec<[&Value; 2]> = rows["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| [&row["id"], &row["held"]])
        .collect();
    assert_eq!(
        found,
        [[&held["id"], &json!("3")], [&plain["id"], &json!("0")]]
    );
    let total = overview["held"].as_f64().unwrap();
    assert_eq!(decimal(&rows["items"][0]["held"]), dec(&total.to_string()));
    let some = json!([{"field": "held", "operator": "gt", "value": 0}]);
    let filtered = query(&owner, "skus", json!({"q": "SOH-", "filters": some})).await;
    assert_eq!(filtered["items"].as_array().unwrap().len(), 1);
    assert_eq!(ids(&filtered), set(&[&held]));
}

#[actix_web::test]
async fn test_stocked_at_matches_stock_above_zero_by_location_name() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let bedfordview = app.location_id(&owner, "Bedfordview").await;
    let kramerville = app.location_id(&owner, "Kramerville").await;
    let old = json!({"name": "SOH Old Store", "type": "warehouse", "is_archived": true});
    let old = insert(&app, "locations", old);
    let both = sku("SOH-AT-BOTH").create(&owner).await;
    let zero = sku("SOH-AT-ZERO").create(&owner).await;
    let archived = sku("SOH-AT-OLD").create(&owner).await;
    let nowhere = sku("SOH-AT-NONE").create(&owner).await;
    add_rows(
        &app,
        "location_stock",
        vec![
            stock(&both, &bedfordview, 4),
            stock(&both, &kramerville, 10),
            // A zero row at Bedfordview is not stock there.
            stock(&zero, &bedfordview, 0),
            stock(&zero, &kramerville, 1),
            // Stock still sitting at an archived location counts, like the By location column.
            stock(&archived, &old, 2),
        ],
    );

    let at = async |operator: &str, value: &str| {
        let filters = json!([{"field": "stocked_at", "operator": operator, "value": value}]);
        ids(&query(&owner, "skus", json!({"q": "SOH-AT-", "filters": filters})).await)
    };
    assert_eq!(at("eq", "bedfordview").await, set(&[&both]));
    assert_eq!(at("eq", "Kramerville").await, set(&[&both, &zero]));
    assert_eq!(at("eq", "soh old store").await, set(&[&archived]));
    assert_eq!(
        at("ne", "BEDFORDVIEW").await,
        set(&[&zero, &archived, &nowhere])
    );
    // Values are not trimmed (like the material filter); the page sends names from a list.
    assert_eq!(at("eq", " Bedfordview ").await, BTreeSet::new());
    let rows = query(&owner, "skus", json!({"q": "SOH-AT-BOTH"})).await;
    let places: Vec<&Value> = rows["items"][0]["stock_locations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|place| &place["location_name"])
        .collect();
    assert_eq!(places, ["Bedfordview", "Kramerville"]);
}

#[actix_web::test]
async fn test_below_reorder_min_is_the_reorder_lists_condition() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let kramerville = app.location_id(&owner, "Kramerville").await;
    // Python's `_sku_with_opening`.
    let opening = async |our_ref: &str, quantity: i64, minimum: Option<i64>| {
        let created = sku(our_ref)
            .opening(&kramerville, quantity)
            .create(&owner)
            .await;
        if let Some(minimum) = minimum {
            let body = json!({"reorder_min": minimum});
            owner.patch(&sku_path(&created), body).await.expect(200);
        }
        created
    };
    let below = opening("SOH-RO-BELOW", 3, Some(10)).await;
    let covered = opening("SOH-RO-COVERED", 3, Some(10)).await;
    // 3 + 7 is not below 10. Opening stock may have written the row already.
    app.sql(
        "INSERT INTO sku_stock (id, sku_id, on_order, created_at, updated_at)
         VALUES (gen_random_uuid(), $1::uuid, 7, now(), now())
         ON CONFLICT (team_id, sku_id) DO UPDATE SET on_order = 7",
        &[id(&covered)],
    );
    opening("SOH-RO-AT", 10, Some(10)).await;
    opening("SOH-RO-NOMIN", 1, None).await;

    let flagged = async || {
        let filters = json!([{"field": "below_reorder_min", "operator": "eq", "value": true}]);
        let rows = query(&owner, "skus", json!({"q": "SOH-RO-", "filters": filters})).await;
        for row in rows["items"].as_array().unwrap() {
            assert_eq!(row["below_reorder_min"], true);
        }
        ids(&rows)
    };
    let reorder_list = async || -> BTreeSet<String> {
        let rows = owner.get("/api/v1/reorder").await.expect(200);
        let rows = rows.as_array().unwrap().iter();
        rows.filter(|row| row["our_ref"].as_str().unwrap().starts_with("SOH-RO-"))
            .map(|row| row["sku_id"].as_str().unwrap().to_owned())
            .collect()
    };

    // No SKU is do-not-reorder: the flag and the reorder list pick the same SKUs.
    assert_eq!(flagged().await, set(&[&below]));
    assert_eq!(reorder_list().await, set(&[&below]));
    let on_order = query(&owner, "skus", json!({"q": "SOH-RO-COVERED"})).await;
    assert_eq!(on_order["items"][0]["on_order"], "7");
    assert_eq!(on_order["items"][0]["below_reorder_min"], false);

    // Do not reorder takes the SKU off the reorder list; the flag still describes its stock.
    app.sql(
        "UPDATE skus SET do_not_reorder = true WHERE id = $1::uuid",
        &[id(&below)],
    );
    assert_eq!(reorder_list().await, BTreeSet::new());
    assert_eq!(flagged().await, set(&[&below]));
}

/// Statements of one query for `limit` rows, as a colleague who may not see costs.
async fn statements(app: &TestApp, warehouse: &Client, limit: usize, body: &Value) -> usize {
    let page = json!({"q": "SOH-COUNT-", "limit": limit});
    app.take_statements();
    let result = query(warehouse, "skus", merged(page, body)).await;
    let mut statements = app.take_statements();
    // The settings of the transaction are not queries; Python's test database has none.
    statements.retain(|sql| {
        !["SELECT set_config", "SET ", "RESET ", "BEGIN", "COMMIT"]
            .iter()
            .any(|setting| sql.starts_with(setting))
    });
    let rows = result["items"].as_array().unwrap();
    assert_eq!(rows.len(), limit);
    // A staff member without stock.cost.view still sees no cost on any row.
    for row in rows {
        assert_eq!(row.get("average_unit_cost_zar"), Some(&Value::Null));
    }
    statements.len()
}

#[actix_web::test]
async fn test_page_of_25_issues_no_per_row_queries() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let kramerville = app.location_id(&owner, "Kramerville").await;
    for index in 0..26 {
        let our_ref = format!("SOH-COUNT-{index:02}");
        opening_sku(&owner, &our_ref, &kramerville, 1, "1.00", None).await;
    }
    let warehouse = app
        .staff("soh-count-warehouse@example.com", "warehouse")
        .await;

    // Plain page: figures fetched for the page in bulk. Python's ceiling for this dataset
    // (26 SKUs, all candidates) is 24 statements, with sign-in and permissions. A query per
    // candidate SKU would add at least 26.
    let none = json!({});
    let plain = statements(&app, &warehouse, 25, &none).await;
    assert!(0 < plain && plain <= 24, "{plain}");
    assert_eq!(statements(&app, &warehouse, 1, &none).await, plain);
    // Every new field used to filter and sort: fetched once for all rows.
    let filtered = json!({
        "filters": [
            {"field": "stocked_at", "operator": "eq", "value": "kramerville"},
            {"field": "held", "operator": "gte", "value": 0},
            {"field": "below_reorder_min", "operator": "eq", "value": false},
            {"field": "on_order", "operator": "gte", "value": 0},
        ],
        "sort": {"field": "held"},
    });
    let full = statements(&app, &warehouse, 25, &filtered).await;
    assert!(full <= 24, "{full}");
    assert_eq!(statements(&app, &warehouse, 1, &filtered).await, full);
}

/// Python asks `held_documents_by_sku_id`, per SKU and for the whole business. The SKU
/// overview shows the first, the workspace's `held` the sum of either: a page reads its own
/// SKUs, a filter on `held` reads every one.
#[actix_web::test]
async fn test_held_definition_over_every_document_state() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let kramerville = app.location_id(&owner, "Kramerville").await;
    let customer = insert(&app, "customers", json!({"name": "Held states customer"}));
    // Each case is one document on its own SKU: kind, status, quantity, hold, held.
    let mut cases: Vec<(&str, &str, i64, Value, i64)> = Vec::new();
    for (status, counted) in [
        ("draft", false),
        ("open", true),
        ("awaiting_stock", true),
        ("invoiced", false),
        ("cancelled", false),
    ] {
        // Full, partial, released.
        for held in [3, 2, 0] {
            let expected = if counted { held } else { 0 };
            cases.push(("sales_order", status, 3, json!(held), expected));
        }
    }
    for (status, counted) in [
        ("open", true),
        ("ready", true),
        ("completed", false),
        ("cancelled", false),
    ] {
        for hold in [true, false] {
            let expected = if counted && hold { 2 } else { 0 };
            cases.push(("layby", status, 2, json!(hold), expected));
        }
    }
    assert_eq!(cases.len(), 23);
    let mut expected = Vec::new();
    for (index, (kind, status, qty, hold, held)) in cases.into_iter().enumerate() {
        let sku_id = insert_sku(&app, &format!("HELD-STATE-{index:02}")).to_string();
        let number = format!("{kind}-{status}-{hold}-{index}");
        let document = Holding {
            kind,
            number: &number,
            status,
            qty,
            hold,
        };
        add_holding(&app, &customer, &kramerville, &sku_id, &document);
        expected.push((sku_id, kind, number, held));
    }

    let page = json!({"q": "HELD-STATE-", "limit": 100});
    let per_page = query(&owner, "skus", page.clone()).await;
    let any = json!({"filters": [{"field": "held", "operator": "gte", "value": 0}]});
    let everything = query(&owner, "skus", merged(page, &any)).await;
    for (sku_id, kind, number, held) in expected {
        let path = format!("/api/v1/skus/{sku_id}/overview");
        let overview = owner.get(&path).await.expect(200);
        let documents: Vec<[&Value; 2]> = overview["stock"]["held_documents"]
            .as_array()
            .unwrap()
            .iter()
            .map(|document| [&document["kind"], &document["number"]])
            .collect();
        let wanted = [&json!(kind), &json!(number)];
        let wanted = if held > 0 { vec![wanted] } else { vec![] };
        assert_eq!(documents, wanted, "{number}");
        let total: f64 = overview["stock"]["held_documents"]
            .as_array()
            .unwrap()
            .iter()
            .map(|document| document["qty"].as_f64().unwrap())
            .sum();
        assert_eq!(total, held as f64, "{number}");
        for rows in [&per_page, &everything] {
            let row = crate::support::row(&rows["items"], "id", &sku_id);
            assert_eq!(row["held"], held.to_string(), "{number}");
        }
    }
}
