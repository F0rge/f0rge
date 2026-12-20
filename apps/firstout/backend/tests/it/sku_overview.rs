//! SKU overview, supplier price rows, and the catalogue workspace's new fields.

use chrono::{NaiveDateTime, TimeDelta, Utc};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, TestApp,
    factories::{
        catalogue::{ensure_category, ensure_material},
        purchasing::create_supplier,
        record_workspace::query,
        roles::create_role,
        rows::{insert, owner_id},
        skus::{archive_row, id, put_bom, sku, sku_path},
        values::{dec, decimal},
    },
    row,
};

async fn order(
    owner: &Client,
    supplier_id: &str,
    sku: &Value,
    quantity: i64,
    amount: &str,
) -> Value {
    let line = json!({"sku_id": sku["id"], "qty": quantity, "factory_unit_amount": amount});
    let body = json!({"supplier_id": supplier_id, "lines": [line]});
    let order = owner.post("/api/v1/purchase-orders", body).await;
    order.expect(201)
}

/// Documents that hold the SKU, some that no longer do, and a live till reservation.
fn documents_holding(app: &TestApp, sku_id: &str, location_id: &str) {
    let customer = insert(
        app,
        "customers",
        json!({"name": "Overview customer", "customer_type": "retail"}),
    );
    let with_totals = |mut document: Value| {
        for amount in [
            "subtotal_ex_vat",
            "vat_amount",
            "total_inc_vat",
            "amount_paid",
        ] {
            document[amount] = json!(0);
        }
        document["customer_id"] = json!(customer);
        document["vat_rate"] = json!("0.15");
        document
    };
    for (number, status, quantity, held) in
        [("SO-OVR-1", "open", 3, 2), ("SO-OVR-2", "cancelled", 5, 5)]
    {
        let order = json!({"so_number": number, "status": status, "hold_stock": false, "awaiting_stock": false});
        let order = insert(app, "sales_orders", with_totals(order));
        let line = json!({
            "sales_order_id": order,
            "sku_id": sku_id,
            "qty": quantity,
            "held_qty": held,
            "unit_ex_vat": 1,
            "description": "x",
        });
        insert(app, "sales_order_lines", line);
    }
    for (number, hold_stock, quantity) in [("LB-OVR-1", true, 1), ("LB-OVR-2", false, 4)] {
        let layby = json!({
            "layby_number": number,
            "location_id": location_id,
            "due_date": Utc::now().date_naive(),
            "hold_stock": hold_stock,
            "status": "open",
            "created_by_user_id": owner_id(app),
        });
        let layby = insert(app, "laybys", with_totals(layby));
        let line = json!({"layby_id": layby, "sku_id": sku_id, "qty": quantity, "unit_ex_vat": 1});
        insert(app, "layby_lines", line);
    }
    // A live till reservation lowers availability, not on-hand.
    app.sql(
        "INSERT INTO stock_reservations (id, sku_id, qty, holder_kind, holder_id, location_id)
         VALUES (gen_random_uuid(), $1::uuid, 2, 'basket', gen_random_uuid(), $2::uuid)",
        &[sku_id, location_id],
    );
}

#[actix_web::test]
async fn test_overview_stock_kits_prices_and_activity() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let kramerville = app.location_id(&owner, "Kramerville").await;
    let item = sku("OVR-1")
        .with("opening_location_id", kramerville.as_str())
        .with("opening_qty", 10)
        .with("opening_unit_cost_zar", "100.00")
        .create(&owner)
        .await;
    let path = sku_path(&item);
    let supplier_id = create_supplier(&owner, "Overview Supplier").await;
    owner
        .patch(
            &path,
            json!({"preferred_supplier_id": supplier_id, "lead_time_days": 30}),
        )
        .await
        .expect(200);
    let po = order(&owner, &supplier_id, &item, 3, "10.00").await;
    let kit = sku("OVR-KIT").create(&owner).await;
    put_bom(&owner, id(&kit), &[(id(&item), 2)]).await;
    let prices = json!({"rows": [{
        "supplier_id": supplier_id,
        "supplier_sku": "OV-1",
        "latest_price": "12.5",
        "min_order_qty": 6,
        "pack_multiple": 3,
    }]});
    owner
        .put(&format!("{path}/supplier-prices"), prices)
        .await
        .expect(200);
    documents_holding(&app, id(&item), &kramerville);

    let overview = owner.get(&format!("{path}/overview")).await.expect(200);
    assert_eq!(overview["sku"]["our_ref"], "OVR-1");
    let stock = &overview["stock"];
    assert_eq!(stock["on_hand"], 10.0);
    assert_eq!(stock["held"], 3.0);
    let held = stock["held_documents"].as_array().unwrap();
    let held: Vec<(&str, &str, f64)> = held
        .iter()
        .map(|document| {
            let text = |name: &str| document[name].as_str().unwrap();
            (
                text("kind"),
                text("number"),
                document["qty"].as_f64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        held,
        [("sales_order", "SO-OVR-1", 2.0), ("layby", "LB-OVR-1", 1.0)]
    );
    assert_eq!(stock["available"], 8.0); // 10 at Kramerville minus the live reservation of 2
    assert_eq!(stock["on_order"], 3.0);
    let arrival = &stock["next_arrival"];
    assert_eq!(arrival["po_number"], po["po_number"]);
    assert_eq!(arrival["status"], "open");
    assert_eq!(arrival["qty"], 3.0);
    // The shop's day is two hours ahead of UTC.
    let ordered = po["ordered_at"].as_str().unwrap().trim_end_matches('Z');
    let ordered: NaiveDateTime = ordered.parse().unwrap();
    let expected = (ordered + TimeDelta::hours(2)).date() + TimeDelta::days(30);
    assert_eq!(arrival["expected_on"], expected.to_string());
    assert_eq!(arrival["expected_on_basis"], "planned_lead_time");
    assert!(!stock["unit_cost_zar"].is_null());
    assert_eq!(stock["locations"][0]["location_name"], "Kramerville");
    assert!(!stock["locations"][0]["unit_cost_zar"].is_null());
    assert_eq!(stock["locations"][0]["bins"][0]["code"], "FLOOR");
    assert_eq!(overview["is_kit"], false);
    assert_eq!(
        overview["used_in_kits"],
        json!([{
            "parent_sku_id": kit["id"],
            "our_ref": "OVR-KIT",
            "name": "Item OVR-KIT",
            "qty": 2.0,
            "parent_is_archived": false,
        }])
    );
    let [price] = &overview["supplier_prices"].as_array().unwrap()[..] else {
        panic!("one price row expected: {overview}");
    };
    assert_eq!(price["is_preferred"], true);
    assert_eq!(price["min_order_qty"], 6);
    assert_eq!(price["pack_multiple"], 3);
    assert_eq!(decimal(&price["latest_price"]), dec("12.5"));
    let [opening] = &overview["activity"].as_array().unwrap()[..] else {
        panic!("one activity expected: {overview}");
    };
    assert_eq!(opening["source"], "opening");
    assert_eq!(opening["source_label"], "Opening stock");
    assert_eq!(opening["location_name"], "Kramerville");
    assert!(!opening["new_cost_zar"].is_null());
    assert_eq!(opening.get("qty"), None);

    // The catalogue row and the overview agree on "on order" and "available".
    let rows = query(&owner, "skus", json!({"q": "OVR-1"})).await;
    let listed = row(&rows["items"], "id", id(&item));
    assert_eq!(quantity(&listed["on_order"]), 3.0);
    assert_eq!(quantity(&listed["available"]), 8.0);

    // Without stock.cost.view: costs are masked, everything else stays.
    let warehouse = app.sign_in("warehouse@example.com").await;
    let masked = warehouse.get(&format!("{path}/overview")).await.expect(200);
    for cost in [
        &masked["stock"].as_object().unwrap()["unit_cost_zar"],
        &masked["stock"]["locations"][0].as_object().unwrap()["unit_cost_zar"],
        &masked["supplier_prices"][0].as_object().unwrap()["latest_price"],
        &masked["activity"][0].as_object().unwrap()["new_cost_zar"],
    ] {
        assert_eq!(cost, &Value::Null);
    }
    assert_eq!(masked["supplier_prices"][0]["min_order_qty"], 6);
    assert_eq!(masked["stock"]["held"], 3.0);
}

/// Python compares `Decimal(value)`, which takes a number and a string.
fn quantity(value: &Value) -> f64 {
    let number = value.as_f64();
    number.unwrap_or_else(|| value.as_str().unwrap().parse().unwrap())
}

#[actix_web::test]
async fn known_zero_and_large_costs_match_on_detail_and_overview() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location = app.location_id(&owner, "Kramerville").await;
    for (reference, quantity, cost, expected) in [
        ("KNOWN-ZERO", "1.0000", "0.0000", "0.0000"),
        (
            "LARGE-AVERAGE",
            "2000000000.0011",
            "99999999999.9999",
            "99999999999.99990000000000000",
        ),
    ] {
        let item = sku(reference).create(&owner).await;
        insert(
            &app,
            "location_stock",
            json!({
                "sku_id": item["id"], "location_id": location, "on_hand": quantity, "unit_cost_zar": cost,
            }),
        );
        let path = sku_path(&item);
        assert_eq!(
            owner.get(&path).await.expect(200)["average_unit_cost_zar"],
            expected
        );
        let overview = owner.get(&format!("{path}/overview")).await.expect(200);
        assert_eq!(overview["stock"]["unit_cost_zar"], expected);
    }
}

#[actix_web::test]
async fn test_small_weighted_cost_keeps_python_significant_digits() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let item = sku("TINY-AVERAGE").create(&owner).await;
    for (name, quantity, cost) in [("Kramerville", 1, "0.0100"), ("Bedfordview", 2, "0.0200")] {
        let location = app.location_id(&owner, name).await;
        insert(
            &app,
            "location_stock",
            json!({
                "sku_id": item["id"], "location_id": location, "on_hand": quantity, "unit_cost_zar": cost,
            }),
        );
    }
    let path = sku_path(&item);
    let overview = format!("{path}/overview");
    let expected = "0.01666666666666666666666666667";
    assert_eq!(
        owner.get(&path).await.expect(200)["average_unit_cost_zar"],
        expected
    );
    assert_eq!(
        owner.get(&overview).await.expect(200)["stock"]["unit_cost_zar"],
        expected
    );
    let warehouse = app.staff("tiny-cost@example.com", "warehouse").await;
    assert_eq!(
        warehouse.get(&path).await.expect(200)["average_unit_cost_zar"],
        Value::Null
    );
    assert_eq!(
        warehouse.get(&overview).await.expect(200)["stock"]["unit_cost_zar"],
        Value::Null
    );
}

#[actix_web::test]
async fn test_overview_next_arrival_without_a_derivable_date() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let item = sku("OVR-NODATE").create(&owner).await;
    let overview = format!("{}/overview", sku_path(&item));
    let before = owner.get(&overview).await.expect(200);
    assert_eq!(before["stock"].get("next_arrival"), Some(&Value::Null));
    let supplier_id = create_supplier(&owner, "No lead time supplier").await;
    order(&owner, &supplier_id, &item, 1, "5.00").await;
    let after = owner.get(&overview).await.expect(200);
    let arrival = after["stock"]["next_arrival"].as_object().unwrap();
    // No planned lead time on the SKU: no date is invented.
    assert_eq!(arrival["expected_on"], Value::Null);
    assert_eq!(arrival["expected_on_basis"], Value::Null);
}

#[actix_web::test]
async fn test_overview_archived_foreign_and_anonymous() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let item = sku("OVR-ARCH").create(&owner).await;
    archive_row(&app, &item);
    let other = app.add_team("overview-other-org");
    let foreign = insert(
        &app,
        "skus",
        json!({
            "team_id": other,
            "our_ref": "OVR-FOREIGN",
            "our_barcode": "OVR-FOREIGN",
            "name": "Foreign",
            "design": "Foreign",
            "fabric": "-",
        }),
    );

    let path = sku_path(&item);
    let archived = owner.get(&format!("{path}/overview")).await.expect(200);
    assert_eq!(archived["sku"]["is_archived"], true);
    let anonymous = app.anonymous();
    for page in ["overview", "supplier-prices"] {
        let hidden = owner.get(&format!("/api/v1/skus/{foreign}/{page}")).await;
        assert_eq!(hidden.status(), 404, "{page}");
        let unsigned = anonymous.get(&format!("{path}/{page}")).await;
        assert_eq!(unsigned.status(), 401, "{page}");
    }
}

#[actix_web::test]
async fn test_supplier_price_rows_replace_and_validate() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let item = sku("OVR-SP").create(&owner).await;
    let path = sku_path(&item);
    let url = format!("{path}/supplier-prices");
    let first = create_supplier(&owner, "SP First").await;
    let second = create_supplier(&owner, "SP Second").await;
    let preferred = json!({"preferred_supplier_id": second});
    owner.patch(&path, preferred).await.expect(200);
    let replace = async |rows: Value| owner.put(&url, json!({"rows": rows})).await;

    let saved = replace(json!([
        {"supplier_id": first, "latest_price": "10", "fixed_price": "9"},
        {"supplier_id": second, "min_order_qty": 4, "pack_multiple": 2},
    ]))
    .await
    .expect(200);
    // Preferred supplier first: that row is what reorder reads.
    let saved: Vec<_> = saved
        .as_array()
        .unwrap()
        .iter()
        .map(|row| (&row["supplier_name"], &row["is_preferred"]))
        .collect();
    assert_eq!(
        saved,
        [
            (&json!("SP Second"), &json!(true)),
            (&json!("SP First"), &json!(false)),
        ]
    );
    let replaced = replace(json!([{"supplier_id": second}])).await.expect(200);
    assert_eq!(replaced.as_array().unwrap().len(), 1);
    assert_eq!(replaced[0]["supplier_id"], second);
    assert_eq!(replaced[0].get("min_order_qty"), Some(&Value::Null));
    assert_eq!(owner.get(&url).await.json(), replaced);

    let twice = replace(json!([{"supplier_id": first}, {"supplier_id": first}])).await;
    let twice = twice.expect(422);
    assert_eq!(twice["detail"][0]["loc"], json!(["body", "rows"]));
    let unknown = replace(json!([{"supplier_id": Uuid::new_v4()}])).await;
    let unknown = unknown.expect(422);
    assert_eq!(
        unknown["detail"][0]["loc"],
        json!(["body", "rows", 0, "supplier_id"])
    );
    let zero = replace(json!([{"supplier_id": first, "pack_multiple": 0}])).await;
    assert_eq!(zero.status(), 422);
    let negative = replace(json!([{"supplier_id": first, "latest_price": "-1"}])).await;
    assert_eq!(negative.status(), 422);
}

#[actix_web::test]
async fn test_supplier_prices_use_full_unicode_casefold_after_preferred() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let item = sku("FOLD-PRICES").create(&owner).await;
    let path = sku_path(&item);
    let url = format!("{path}/supplier-prices");
    let first = create_supplier(&owner, "Straße").await;
    let second = create_supplier(&owner, "Strassey").await;
    let preferred = create_supplier(&owner, "ZZ Preferred").await;
    owner
        .patch(&path, json!({"preferred_supplier_id": preferred}))
        .await
        .expect(200);
    let rows = json!({"rows": [
        {"supplier_id": second}, {"supplier_id": first}, {"supplier_id": preferred},
    ]});
    let expected = ["ZZ Preferred", "Straße", "Strassey"];
    for response in [owner.put(&url, rows).await, owner.get(&url).await] {
        let response = response.expect(200);
        let names: Vec<_> = response
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["supplier_name"].as_str().unwrap())
            .collect();
        assert_eq!(names, expected);
    }
}

#[actix_web::test]
async fn test_supplier_prices_without_cost_view() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let item = sku("OVR-SP-COST").create(&owner).await;
    let url = format!("{}/supplier-prices", sku_path(&item));
    let supplier = create_supplier(&owner, "SP Cost").await;
    let other = create_supplier(&owner, "SP Cost Other").await;
    let rows = json!({"rows": [{"supplier_id": supplier, "latest_price": "50"}]});
    owner.put(&url, rows).await.expect(200);

    // catalogue.mutate without stock.cost.view (a custom role).
    let role = create_role(&owner, "Catalogue clerk", &["catalogue.mutate"]).await;
    let clerk = app.staff("clerk@example.com", role["slug"].as_str().unwrap());
    let clerk = clerk.await;
    let rows = clerk.get(&url).await.expect(200);
    assert_eq!(rows[0].get("latest_price"), Some(&Value::Null));
    // Quantities are editable; null prices keep the stored ones.
    let replace = async |row: Value| clerk.put(&url, json!({"rows": [row]})).await;
    let quantities = json!({"supplier_id": supplier, "min_order_qty": 2, "pack_multiple": 2});
    replace(quantities).await.expect(200);
    let priced = replace(json!({"supplier_id": supplier, "latest_price": "1"})).await;
    assert_eq!(priced.status(), 403);
    let dropped = replace(json!({"supplier_id": other})).await;
    assert_eq!(dropped.status(), 403);

    let warehouse = app.sign_in("warehouse@example.com").await;
    let emptied = warehouse.put(&url, json!({"rows": []})).await;
    assert_eq!(emptied.status(), 403);

    let kept = owner.get(&url).await.expect(200)[0].clone();
    assert_eq!(decimal(&kept["latest_price"]), dec("50"));
    assert_eq!(kept["min_order_qty"], 2);
    assert_eq!(kept["pack_multiple"], 2);
}

#[actix_web::test]
async fn test_workspace_filters_and_sorts_new_fields() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sofas = ensure_category(&app, "WS Sofas");
    let corner = json!({"name": "WS Corner", "parent_id": sofas});
    let corner = insert(&app, "sku_categories", corner);
    let linen = ensure_material(&app, "WS Linen", "fabric");
    let oak = ensure_material(&app, "WS Oak", "wood");
    let create = async |our_ref: &str, extra: Value| {
        let mut body =
            json!({"our_ref": our_ref, "name": format!("Item {our_ref}"), "design": our_ref});
        for (field, value) in extra.as_object().unwrap() {
            body[field] = value.clone();
        }
        let created = owner.post("/api/v1/skus", body).await.expect(201);
        id(&created).to_owned()
    };
    let first = create(
        "WSF-1",
        json!({
            "category_id": sofas,
            "subcategory_id": corner,
            "colour_name": "Oat",
            "main_material_id": linen,
            "other_material_ids": [oak],
            "do_not_reorder": true,
        }),
    )
    .await;
    let second = create("WSF-2", json!({"main_material_id": oak})).await;
    let third = create("WSF-3", json!({})).await;

    let ids = async |search: Value| {
        let found = query(&owner, "skus", search).await;
        let rows = found["items"].as_array().unwrap();
        let ids = rows.iter().map(|row| id(row).to_owned());
        ids.collect::<Vec<_>>()
    };
    let matching = async |field: &str, operator: &str, value: Value| {
        let filter = json!({"field": field, "operator": operator, "value": value});
        ids(json!({"q": "WSF-", "filters": [filter]})).await
    };
    let sorted = |mut ids: Vec<String>| {
        ids.sort();
        ids
    };

    // Material matches the main material or any other material.
    let with_oak = matching("material", "eq", json!("ws oak")).await;
    assert_eq!(
        sorted(with_oak),
        sorted(vec![first.clone(), second.clone()])
    );
    let without_oak = matching("material", "ne", json!("WS Oak")).await;
    assert_eq!(without_oak, [third.as_str()]);
    for (field, operator, value, expected) in [
        ("main_material", "eq", json!("WS Linen"), &first),
        ("material_family", "eq", json!("wood"), &second),
        ("subcategory", "eq", json!("WS Corner"), &first),
        ("colour_name", "contains", json!("oa"), &first),
        ("do_not_reorder", "eq", json!(true), &first),
    ] {
        let found = matching(field, operator, value).await;
        assert_eq!(found, [expected.as_str()], "{field}");
    }
    let none_available = matching("available", "lte", json!(0)).await;
    let all = vec![first.clone(), second.clone(), third.clone()];
    assert_eq!(sorted(none_available), sorted(all.clone()));
    let by_material = json!({"field": "main_material", "direction": "asc"});
    let by_material = ids(json!({"q": "WSF-", "filters": [], "sort": by_material})).await;
    assert_eq!(by_material, all);
    // Free text finds the main material by name.
    assert_eq!(ids(json!({"q": "WS Linen"})).await, [first]);
}

/// Not in the Python tests; seen on the Python app. Rows that were there before and the last one
/// sent are answered as they were typed, the others as stored.
#[actix_web::test]
async fn supplier_prices_answer_as_typed_or_as_stored() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let path = format!(
        "{}/supplier-prices",
        sku_path(&sku("TYPED").create(&owner).await)
    );
    let first = create_supplier(&owner, "First").await;
    let second = create_supplier(&owner, "Second").await;
    let price = |supplier: &str| json!({"supplier_id": supplier, "latest_price": "12.5"});
    let rows = json!({"rows": [price(&first), price(&second)]});
    let new = owner.put(&path, rows.clone()).await.expect(200);
    let shown = |rows: &Value| [0, 1].map(|row| rows[row]["latest_price"].clone());
    assert_eq!(shown(&new), [json!("12.5000"), json!("12.5")]);
    let again = owner.put(&path, rows).await.expect(200);
    assert_eq!(shown(&again), [json!("12.5"), json!("12.5")]);
    let stored = owner.get(&path).await.expect(200);
    assert_eq!(shown(&stored), [json!("12.5000"), json!("12.5000")]);
}
