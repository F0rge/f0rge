//! The hand-written read actions: what they are called, who may use them and what they show.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    TestApp,
    factories::{
        customers::customer,
        ledger::{account_ids, id_of},
        mcp::{self, Listed, Mcp, issue},
        rows::{insert, owner_id},
        skus::priced_sku,
        stock::put_on_hand,
        values::{dec, decimal, text},
    },
};

/// Clients have these names in their prompts.
const READ_ACTIONS: &str = "
    accounts_find adjustments_find audit_events_find bank_unmatched_counts bills_find
    books_periods_list business_settings catalogue_search credit_notes_find current_business
    current_token customers_find deliveries_find document_number_formats home_summary
    inventory_import_check_csv invoices_find journals_find laybys_find location_bins_list
    locations_list my_permissions payments_find picks_find price_lists_find proformas_find
    purchase_orders_find quotes_find receiving_purchase_orders reorder_shortages
    repeating_invoices_find report_cash_summary returns_find roles_find sales_history_find
    sales_orders_find stock_by_bin stock_on_hand stocktakes_find suppliers_find
    team_members_find till_price_preview transfers_find transfers_get transit_purchase_orders
    vat201_periods_list";

#[actix_web::test]
async fn test_discovery_catalogue_matches_sidebar_and_rejects_unexpected_filters() {
    let app = TestApp::with_config(mcp::settings).await;
    let owner = app.owner().await;
    let (mcp, _) = mcp::connect(&app, &owner).await;
    let written_by_hand: Vec<Listed> = mcp
        .listed()
        .await
        .into_iter()
        .filter(|action| action.route().is_none() && action.name != "operations_lookup")
        .collect();
    let reads: Vec<&Listed> = written_by_hand
        .iter()
        .filter(|action| action.effect == "read")
        .collect();
    let mut names: Vec<&str> = reads.iter().map(|action| action.name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, READ_ACTIONS.split_whitespace().collect::<Vec<_>>());
    let domains: BTreeSet<&str> = reads
        .iter()
        .map(|action| action.tab.split(" / ").next().unwrap())
        .collect();
    assert_eq!(
        domains,
        BTreeSet::from([
            "Admin",
            "Books",
            "Catalogue",
            "Home",
            "Sales",
            "Stock",
            "Till",
            "Warehouse",
        ])
    );
    let permissions = mcp::action_permissions(&app).await;
    assert_eq!(permissions["roles_find"], BTreeSet::from(["users.manage"]));
    assert_eq!(
        permissions["till_price_preview"],
        BTreeSet::from(["till.sell"])
    );
    for (name, arguments) in [
        ("catalogue_search", json!({"query": "   "})),
        ("transfers_find", json!({"status": "invalid"})),
        ("sales_orders_find", json!({"limit": 26})),
        ("customers_find", json!({"fields": ["email"]})),
        ("my_permissions", json!({"user_id": Uuid::new_v4()})),
    ] {
        mcp.read_refused(name, arguments, "Invalid arguments").await;
    }
}

const STAMP: &str = "5a7b9c1d3e5f";

/// A transfer draft written as a row. Returns its ID.
fn draft(app: &TestApp, team_id: &str, from: &str, to: &str) -> String {
    insert(
        app,
        "transfers",
        json!({"team_id": team_id, "transfer_number": STAMP, "status": "draft",
               "from_location_id": from, "to_location_id": to,
               "created_by_user_id": owner_id(app)}),
    )
}

/// The read actions whose whole input is a page and a search text.
fn searches(offered: &BTreeMap<String, Value>) -> Vec<&String> {
    let is_search = |action: &Value| {
        let fields = action["inputSchema"]["properties"].as_object();
        let fields: BTreeSet<&str> = fields
            .into_iter()
            .flat_map(|it| it.keys())
            .map(|key| key.as_str())
            .collect();
        fields == BTreeSet::from(["limit", "offset", "query"])
    };
    offered
        .iter()
        .filter(|(name, action)| {
            READ_ACTIONS.split_whitespace().any(|read| read == *name)
                && name.as_str() != "catalogue_search"
                && is_search(action)
        })
        .map(|(name, _)| name)
        .collect()
}

#[actix_web::test]
async fn test_transfer_and_stocktake_wire_timestamps_match_legacy() {
    let app = TestApp::with_config(mcp::settings).await;
    let owner = app.owner().await;
    let (mcp, _) = mcp::connect(&app, &owner).await;
    let from = app.location_id(&owner, "Kramerville").await;
    let to = app.location_id(&owner, "Bedfordview").await;
    let transfer = draft(&app, &app.team_id().to_string(), &from, &to);
    app.sql(
        "UPDATE transfers SET dispatched_at = '2026-01-02 03:04:05.120000' WHERE id = $1::uuid",
        &[&transfer],
    );
    let list = mcp.read("transfers_find", json!({"query": STAMP})).await;
    let detail = mcp
        .read("transfers_get", json!({"transfer_id": transfer}))
        .await;
    for row in [&list["items"][0], &detail] {
        assert_eq!(row["dispatched_at"], "2026-01-02T03:04:05.120000");
        assert_eq!(row.get("received_at"), Some(&Value::Null));
    }

    let created = owner
        .post("/api/v1/stocktakes", json!({"location_id": from}))
        .await
        .expect(201);
    let stocktake = id_of(&created);
    app.sql(
        "UPDATE stocktakes SET started_at = '2026-01-02 03:04:05', completed_at = '2026-01-03 04:05:06.010000' WHERE id = $1::uuid",
        &[stocktake],
    );
    let list = mcp.read("stocktakes_find", json!({})).await;
    let row = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == stocktake)
        .unwrap();
    assert_eq!(row["started_at"], "2026-01-02T03:04:05");
    assert_eq!(row["completed_at"], "2026-01-03T04:05:06.010000");
}

#[actix_web::test]
async fn test_scoped_read_catalogue_and_safe_transfer_line_pagination() {
    let app = TestApp::with_config(mcp::settings).await;
    let owner = app.owner().await;
    let issued = issue(&owner, "Desk", 7).await.expect(201);
    let mcp = Mcp::new(app.anonymous(), text(&issued["secret"]));
    let team_id = app.team_id().to_string();
    let other_team = app.add_team("other-mcp").to_string();

    let item = priced_sku(&owner, &format!("MCP-{STAMP}"), "100.00").await;
    let sku_id = id_of(&item);
    let name = format!("Customer {STAMP}");
    let customer_id = customer(&name)
        .with("email", "private@example.com")
        .with("billing_address", "private address")
        .create_id(&owner)
        .await;
    let other_customer = insert(
        &app,
        "customers",
        json!({"team_id": other_team, "name": name, "email": "hidden@example.com"}),
    );
    let source = app.location_id(&owner, "Kramerville").await;
    let destination = app.location_id(&owner, "Bedfordview").await;
    put_on_hand(&app, sku_id, "Kramerville", "3.25", "1234");
    let transfer = draft(&app, &team_id, &source, &destination);
    for quantity in ["1.25", "2"] {
        insert(
            &app,
            "transfer_lines",
            json!({"transfer_id": transfer, "sku_id": sku_id, "qty_dispatched": quantity,
                   "unit_cost_zar": "1234"}),
        );
    }
    // The same number in the second business must never be found.
    let [from, to] = ["Other 0", "Other 1"].map(|name| {
        insert(
            &app,
            "locations",
            json!({"team_id": other_team, "name": name, "type": "warehouse"}),
        )
    });
    let foreign_transfer = draft(&app, &other_team, &from, &to);

    let found = mcp.read("customers_find", json!({"query": STAMP})).await;
    assert_eq!(found["items"], json!([{"id": customer_id, "name": name}]));
    let found = mcp
        .read("catalogue_search", json!({"query": item["our_ref"]}))
        .await;
    assert_eq!(found["items"][0]["id"], sku_id);
    let stock = mcp
        .read(
            "stock_on_hand",
            json!({"sku_id": sku_id, "location_id": source}),
        )
        .await["items"][0]
        .clone();
    assert_eq!(decimal(&stock["on_hand"]), dec("3.25"));
    assert_eq!(stock.get("unit_cost_zar"), None);
    let transfers = mcp.read("transfers_find", json!({"query": STAMP})).await;
    let transfers = transfers["items"].as_array().unwrap();
    assert_eq!(transfers.len(), 1);
    assert_eq!(transfers[0]["id"], transfer);
    mcp.read_refused(
        "transfers_get",
        json!({"transfer_id": foreign_transfer}),
        "Transfer not found",
    )
    .await;
    let first = mcp
        .read(
            "transfers_get",
            json!({"transfer_id": transfer, "limit": 1}),
        )
        .await;
    let second = mcp
        .read(
            "transfers_get",
            json!({"transfer_id": transfer, "limit": 1, "offset": first["next_offset"]}),
        )
        .await;
    assert_eq!(second.get("next_offset"), Some(&Value::Null));
    let lines: Vec<&Value> = [&first, &second]
        .iter()
        .flat_map(|page| page["lines"].as_array().unwrap())
        .collect();
    assert_eq!(lines.len(), 2);
    assert_ne!(lines[0]["line_id"], lines[1]["line_id"]);
    let quantities: BTreeSet<_> = lines
        .iter()
        .map(|line| decimal(&line["qty_dispatched"]))
        .collect();
    assert_eq!(quantities, BTreeSet::from([dec("1.25"), dec("2")]));
    assert!(lines.iter().all(|line| line.get("unit_cost_zar").is_none()));

    // A real query for each declared list. The projections must serialise even when a
    // business has not recorded anything for that tab yet.
    let offered = mcp.offered().await;
    let searches = searches(&offered);
    assert!(searches.len() > 20, "{searches:?}");
    for name in searches {
        let page = mcp.read(name, json!({"query": STAMP, "limit": 1})).await;
        assert!(page["items"].as_array().unwrap().len() <= 1, "{name}");
    }
    for name in [
        "reorder_shortages",
        "bank_unmatched_counts",
        "vat201_periods_list",
        "books_periods_list",
        "document_number_formats",
    ] {
        let page = mcp.read(name, json!({"limit": 1})).await;
        assert!(page["items"].is_array(), "{name}");
    }
    let history = mcp
        .read("sales_history_find", json!({"sku_id": sku_id}))
        .await;
    assert!(history["items"].is_array());
    let business = mcp.read("current_business", json!({})).await;
    assert_eq!(business["id"], team_id);
    let settings = mcp.read("business_settings", json!({})).await;
    assert!(settings.get("settings").is_some());
    let token = mcp.read("current_token", json!({})).await;
    assert_eq!(token["name"], "Desk");

    let csv = mcp
        .read(
            "inventory_import_check_csv",
            json!({"csv_text": "SKU,Name,Category,Price\nitem,Sofa,Seating,100"}),
        )
        .await;
    assert_eq!(
        csv,
        json!({"rows_checked": 1, "error_count": 0, "first_errors": []})
    );
    let invalid = mcp
        .read(
            "inventory_import_check_csv",
            json!({"csv_text": "SKU,Name\nitem,Sofa"}),
        )
        .await;
    assert!(invalid["error_count"].as_i64().unwrap() > 0);
    assert!(!invalid["first_errors"].as_array().unwrap().is_empty());

    let window = |account_id: &str| json!({"account_id": account_id, "from_date": "2026-11-01", "to_date": "2026-11-15"});
    let bank = account_ids(&owner).await["1100"].clone();
    let cash = mcp.read("report_cash_summary", window(&bank)).await;
    assert_eq!(cash["accounts"].as_array().unwrap().len(), 1);
    let unknown = window(&Uuid::new_v4().to_string());
    mcp.read_refused("report_cash_summary", unknown, "not found")
        .await;

    let home = mcp.read("home_summary", json!({})).await;
    let tiles: BTreeSet<&str> = home
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(tiles, BTreeSet::from(["on_hand_qty", "on_order_qty"]));
    let mine = mcp.read("my_permissions", json!({})).await;
    assert!(mine.get("permissions").is_some());
    let bins = mcp
        .read("location_bins_list", json!({"location_id": source}))
        .await;
    assert!(bins["items"].is_array());
    let bins = mcp.read("stock_by_bin", json!({"sku_id": sku_id})).await;
    assert!(bins["items"].is_array());

    let preview = |customer: &str| json!({"sku_id": sku_id, "customer_id": customer});
    let price = mcp.read("till_price_preview", preview(&customer_id)).await;
    assert_eq!(decimal(&price["total_inc_vat"]), dec("115.00"));
    mcp.read_refused(
        "till_price_preview",
        preview(&other_customer),
        "Customer not found",
    )
    .await;
}
