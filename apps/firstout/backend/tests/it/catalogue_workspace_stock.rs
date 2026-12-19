//! Stock figures of the catalogue workspace, in full and as the compact catalogue page.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::support::{
    TestApp,
    factories::{
        record_workspace::{execute, prepare, query},
        rows::pick,
        skus::{id, sku},
        workspace_data::{add_rows, merged},
    },
};

/// The whole row, and the staff catalogue's compact one.
fn projections() -> [Value; 2] {
    [json!({}), json!({"projection": "catalogue"})]
}

fn ids_and_stock(page: &Value) -> Vec<[&Value; 2]> {
    let rows = page["items"].as_array().unwrap().iter();
    rows.map(|row| [&row["id"], &row["on_hand"]]).collect()
}

#[actix_web::test]
async fn test_catalogue_stock_totals_filters_and_numeric_sort_before_pagination() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let empty = sku("WORKSPACE-STOCK-EMPTY").create(&owner).await;
    let fractional = sku("WORKSPACE-STOCK-FRACTIONAL").create(&owner).await;
    let large = sku("WORKSPACE-STOCK-LARGE").create(&owner).await;
    let bedfordview = app.location_id(&owner, "Bedfordview").await;
    let kramerville = app.location_id(&owner, "Kramerville").await;
    add_rows(
        &app,
        "location_stock",
        vec![
            json!({"sku_id": fractional["id"], "location_id": bedfordview, "on_hand": "1.1250",
                   "unit_cost_zar": "12.50"}),
            json!({"sku_id": fractional["id"], "location_id": kramerville, "on_hand": "0.8751"}),
            json!({"sku_id": large["id"], "location_id": bedfordview, "on_hand": 11}),
        ],
    );
    let on_order = json!({"sku_id": fractional["id"], "on_order": "3.5000"});
    add_rows(&app, "sku_stock", vec![on_order]);
    let warehouse = app
        .staff("catalogue-stock-warehouse@example.com", "warehouse")
        .await;

    for projection in projections() {
        let compact = projection != json!({});
        let ask = async |body: Value| query(&warehouse, "skus", merged(body, &projection)).await;
        let search = json!({"q": "WORKSPACE-STOCK", "sort": {"field": "on_hand"}, "limit": 1});
        let first = ask(search.clone()).await;
        assert_eq!(first["total"], 3);
        assert_eq!(ids_and_stock(&first), [[&empty["id"], &json!("0")]]);
        let zero = &first["items"][0];
        if !compact {
            assert_eq!(zero["on_order"], "0");
            assert_eq!(zero["stock_locations"], json!([]));
        }

        let next = ask(merged(search, &json!({"offset": 1}))).await;
        assert_eq!(
            ids_and_stock(&next),
            [[&fractional["id"], &json!("2.0001")]]
        );
        let next_row = &next["items"][0];
        if compact {
            assert_eq!(next_row.get("stock_locations"), None);
            assert_eq!(next_row.get("average_unit_cost_zar"), None);
        } else {
            assert_eq!(next_row["on_order"], "3.5");
            assert_eq!(next_row.get("average_unit_cost_zar"), Some(&Value::Null));
            assert_eq!(
                next_row["stock_locations"],
                json!([
                    {"location_id": bedfordview, "location_name": "Bedfordview", "on_hand": "1.125"},
                    {"location_id": kramerville, "location_name": "Kramerville", "on_hand": "0.8751"},
                ])
            );
        }
        let descending = ask(json!({
            "q": "WORKSPACE-STOCK",
            "sort": {"field": "on_hand", "direction": "desc"},
            "filters": [{"field": "is_sellable", "operator": "eq", "value": true}],
            "limit": 2,
        }))
        .await;
        assert_eq!(
            ids_and_stock(&descending),
            [
                [&large["id"], &json!("11")],
                [&fractional["id"], &json!("2.0001")]
            ]
        );
        let ordinary = ask(json!({"q": "WORKSPACE-STOCK-FRACTIONAL"})).await;
        assert_eq!(ordinary["items"], json!([next_row]));
        let filters = json!([{"field": "on_hand", "operator": "gte", "value": "2.0001"}]);
        let filtered = ask(json!({"q": "WORKSPACE-STOCK", "filters": filters})).await;
        let found: BTreeSet<&str> = filtered["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(id)
            .collect();
        assert_eq!(found, BTreeSet::from([id(&fractional), id(&large)]));
    }
}

/// Python also asks the three stock lookups directly. Here the other business has stock and
/// orders, and neither its SKU nor its figures reach any answer.
#[actix_web::test]
async fn test_catalogue_stock_scope_and_bulk_revisions() {
    for projection in projections() {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let own = sku("WORKSPACE-STOCK-SCOPE-OWN").create(&owner).await;
        let other = app.add_team("catalogue-stock-other-org");
        let foreign = json!({
            "team_id": other,
            "our_ref": "WORKSPACE-STOCK-SCOPE-FOREIGN",
            "our_barcode": "WORKSPACE-STOCK-SCOPE-FOREIGN",
            "name": "Foreign catalogue SKU",
            "design": "Foreign design",
            "fabric": "Foreign fabric",
        });
        let foreign = add_rows(&app, "skus", vec![foreign]).remove(0);
        let location = json!({"team_id": other, "name": "Foreign warehouse", "type": "warehouse"});
        let location = add_rows(&app, "locations", vec![location]).remove(0);
        let stock =
            json!({"team_id": other, "sku_id": foreign, "location_id": location, "on_hand": 88});
        add_rows(&app, "location_stock", vec![stock]);
        let on_order = json!({"team_id": other, "sku_id": foreign, "on_order": 99});
        add_rows(&app, "sku_stock", vec![on_order]);

        let ask = async |body: Value| query(&owner, "skus", merged(body, &projection)).await;
        let search = json!({"q": "WORKSPACE-STOCK-SCOPE", "sort": {"field": "on_hand"}});
        let selected = ask(search).await;
        assert_eq!(ids_and_stock(&selected), [[&own["id"], &json!("0")]]);
        if projection == json!({}) {
            let row = &selected["items"][0];
            assert_eq!(row["on_order"], "0");
            assert_eq!(row["stock_locations"], json!([]));
        }
        assert_eq!(selected["selection_ids"], json!([own["id"]]));
        for (field, value) in [("on_hand", 88), ("on_order", 99)] {
            let filters = json!([{"field": field, "operator": "eq", "value": value}]);
            let found = ask(json!({"lifecycle": "all", "filters": filters})).await;
            assert_eq!(found["total"], 0, "{field}");
        }
        let overview = format!("/api/v1/skus/{foreign}/overview");
        owner.get(&overview).await.expect(404);

        let explicit =
            json!({"action": "archive", "ids": [own["id"]], "revisions": selected["revisions"]});
        let explicit = prepare(&owner, "skus", explicit).await;
        assert_eq!(explicit["eligible_count"], 1);
        let frozen = json!({"action": "archive", "selection_token": selected["selection_token"]});
        let frozen = prepare(&owner, "skus", frozen).await;
        assert_eq!(frozen["eligible_count"], 1);
        let outcome = execute(&owner, "skus", &frozen).await;
        assert_eq!(outcome["succeeded"], json!([own["id"]]));
        let past = ask(json!({"q": "WORKSPACE-STOCK-SCOPE", "lifecycle": "archived"})).await;
        assert_eq!(ids_and_stock(&past), [[&own["id"], &json!("0")]]);
    }
}

#[actix_web::test]
async fn test_compact_catalogue_page_wire_size_fields_and_frozen_revisions() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location = app.location_id(&owner, "Kramerville").await;
    let rows = (0..25).map(|i| {
        json!({
            "our_ref": format!("SMALL-PAGE-{i:02}"),
            "our_barcode": format!("SMALL-BAR-{i:02}"),
            "name": format!("Catalogue chair {i:02}"),
            "design": format!("Chair {i:02}"),
            "fabric": "Linen",
            "retail_ex_vat": "1000.00",
            "photo_storage_key": format!("chair-{i}.jpg"),
        })
    });
    let skus = add_rows(&app, "skus", rows.collect());
    let stock = skus.iter().map(|sku_id| {
        json!({"sku_id": sku_id, "location_id": location, "on_hand": 3, "unit_cost_zar": "52.30"})
    });
    add_rows(&app, "location_stock", stock.collect());
    let path = "/api/v1/record-workspaces/skus/query";
    let payload = json!({"q": "SMALL-PAGE-", "sort": {"field": "name"}});
    let compactly = json!({"projection": "catalogue"});
    app.take_statements();
    let full = owner.post(path, payload.clone()).await;
    let full_queries = app.take_statements().len();
    let compact = owner.post(path, merged(payload, &compactly)).await;
    let compact_queries = app.take_statements().len();
    let (before, after) = (full.expect(200), compact.expect(200));
    let rows = before["items"].as_array().unwrap();
    assert_eq!(rows.len(), 25);
    let fields = [
        "id",
        "name",
        "our_ref",
        "category",
        "subcategory",
        "preferred_supplier_name",
        "is_kit",
        "retail_inc_vat",
        "on_hand",
        "photo_version",
    ];
    let expected: Vec<Value> = rows.iter().map(|row| pick(row, &fields)).collect();
    assert_eq!(after["items"], json!(expected));
    for row in after["items"].as_array().unwrap() {
        assert!(!row["photo_version"].as_str().unwrap().is_empty());
    }
    for key in [
        "total",
        "counts",
        "revisions",
        "selection_ids",
        "selection_count",
        "bulk_available",
    ] {
        assert_eq!(after[key], before[key], "{key}");
    }
    let sizes = (full.bytes().len(), compact.bytes().len());
    assert!(2 * sizes.1 < sizes.0, "{sizes:?}");
    assert!(
        0 < compact_queries && compact_queries < full_queries,
        "{full_queries} then {compact_queries} statements"
    );

    // An edit invisible on this screen still invalidates both kinds of compact-page selection.
    let first = &after["items"][0]["id"];
    assert_eq!(first, &json!(skus[0]));
    app.sql(
        "UPDATE skus SET fabric = 'Velvet', updated_at = now() AT TIME ZONE 'UTC' WHERE id = $1::uuid",
        &[&skus[0]],
    );
    let others = &after["selection_ids"].as_array().unwrap()[1..];
    for selection in [
        json!({"ids": [first], "revisions": after["revisions"]}),
        json!({"selection_token": after["selection_token"], "excluded_ids": others}),
    ] {
        let body = merged(selection, &json!({"action": "archive"}));
        let result = prepare(&owner, "skus", body).await;
        assert_eq!(&result["blocked"][0]["id"], first);
        let reason = result["blocked"][0]["reason"].as_str().unwrap();
        assert!(reason.contains("changed since selection"), "{reason}");
    }
}
