//! One person's work through MCP from the first search to the audit log.

use std::collections::BTreeMap;

use futures_util::future::join;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, OWNER_EMAIL, TestApp,
    factories::{
        customers::create_customer,
        ledger::account_ids,
        mcp::{self, Mcp, write},
        skus::{insert_sku, set_retail_price},
        stock::add_receipt,
        values::{dec, decimal, text, today},
    },
};

/// On-hand quantity by location.
async fn balances(mcp: &Mcp, sku_id: &str) -> BTreeMap<String, Decimal> {
    let stock = mcp.read("stock_on_hand", json!({"sku_id": sku_id})).await;
    let rows = stock["items"].as_array().unwrap().iter();
    rows.map(|row| {
        let location = text(&row["location_id"]).to_owned();
        (location, decimal(&row["on_hand"]))
    })
    .collect()
}

async fn events(staff: &Client, query: &str) -> Vec<Value> {
    let path = format!("/api/v1/audit/events?source=mcp&q={query}");
    let page = staff.get(&path).await.expect(200);
    page["items"].as_array().unwrap().clone()
}

/// The names of the actions a search finds, best first.
async fn found(mcp: &Mcp, query: &str) -> Vec<String> {
    let page = mcp.call("find_actions", json!({"query": query})).await;
    let actions = page["actions"].as_array().unwrap().iter();
    actions
        .map(|action| text(&action["name"]).to_owned())
        .collect()
}

#[actix_web::test]
async fn test_personal_token_domain_workflow() {
    let app = TestApp::with_config(mcp::settings).await;
    let staff = app.owner().await;
    mcp::without_display_name(&app, OWNER_EMAIL);
    let set_role = |role: &str| mcp::set_role(&app, OWNER_EMAIL, role);
    let sku_id = insert_sku(&app, "RACE-EXISTING").to_string();
    set_retail_price(&staff, &sku_id, "100.00").await;
    let customer_id = create_customer(&staff, "Archive race customer").await;
    let source = app.location_id(&staff, "Kramerville").await;
    let destination = app.location_id(&staff, "Bedfordview").await;
    add_receipt(&app, &sku_id, &source, None, "2", "40");
    let at_source = |quantity: &str| BTreeMap::from([(source.clone(), dec(quantity))]);
    let (mcp, token) = mcp::connect(&app, &staff).await;
    let mcp = mcp.modern();

    let matches = mcp
        .call(
            "find_actions",
            json!({"query": "draft transfer", "tab": "Warehouse"}),
        )
        .await;
    let matches = matches["actions"].as_array().unwrap();
    assert!((1..=3).contains(&matches.len()));
    assert_eq!(matches[0]["name"], "transfers_create_draft");
    let stock = mcp.read("stock_on_hand", json!({"sku_id": sku_id})).await;
    assert_eq!(stock["items"][0]["location_id"], source);

    let draft = || {
        let line = json!({"sku_id": sku_id, "qty": "1"});
        write(
            "transfers_create_draft",
            json!({
                "from_location_id": source,
                "to_location_id": destination,
                "lines": [line, line],
            }),
        )
    };
    let change = draft();
    let (original, replay) = join(mcp.write(&change), mcp.write(&change)).await;
    assert_eq!(original, replay);
    assert_eq!(original["result"]["status"], "draft");
    let transfer_id = text(&original["result"]["transfer_id"]);
    let args = json!({"transfer_id": transfer_id});
    let record = mcp.read("transfers_get", args.clone()).await;

    // This request used to require approval. Replaying it on an upgraded server must never
    // move even a fully valid, ready-to-dispatch transfer.
    let old = write("transfers_dispatch", args.clone());
    app.sql(
        "INSERT INTO mcp_operations (id, user_id, token_id, token_version, request_id,
                                     action_name, arguments, preview, expires_at)
         SELECT gen_random_uuid(), user_id, id, version, $2::uuid, 'transfers_dispatch',
                $3::jsonb, $3::jsonb, now() + interval '10 minutes'
         FROM mcp_tokens WHERE id = $1::uuid",
        &[
            text(&token["id"]),
            text(&old["request_id"]),
            &args.to_string(),
        ],
    );
    let legacy = mcp.write(&old).await;
    assert_eq!(legacy["status"], "not_executed");
    assert_eq!(legacy.get("review_url"), None);
    assert_eq!(balances(&mcp, &sku_id).await, at_source("2"));

    let spare = mcp.write(&draft()).await;
    let cancel = write(
        "transfers_cancel_draft",
        json!({"transfer_id": spare["result"]["transfer_id"]}),
    );
    let dispatch = write("transfers_dispatch", args.clone());
    set_role("till"); // May receive but cannot dispatch or cancel.
    mcp.write_refused(&dispatch, "unavailable").await;
    mcp.write_refused(&cancel, "unavailable").await;
    let to_cancel = "cancel draft transfer";
    let names = found(&mcp, to_cancel).await;
    assert!(names.iter().all(|name| name != "transfers_cancel_draft"));
    set_role("owner");
    assert_eq!(found(&mcp, to_cancel).await[0], "transfers_cancel_draft");
    let cancelled = mcp.write(&cancel).await;
    assert_eq!(cancelled["status"], "completed");
    assert_eq!(cancelled["result"]["status"], "cancelled");
    assert_eq!(mcp.write(&cancel).await, cancelled);
    assert_eq!(balances(&mcp, &sku_id).await, at_source("2"));
    let paused = mcp.on(app
        .reconfigured(|config| config.mcp_writes_enabled = false)
        .await);
    paused.write_refused(&dispatch, "paused").await;
    assert_eq!(balances(&paused, &sku_id).await, at_source("2"));

    let (shipped, replay) = join(mcp.write(&dispatch), mcp.write(&dispatch)).await;
    assert_eq!(shipped, replay);
    assert_eq!(shipped["status"], "completed");
    assert_eq!(shipped["result"]["status"], "in_transit");
    assert_eq!(shipped.get("review_url"), None);
    assert_eq!(balances(&mcp, &sku_id).await, at_source("0"));

    set_role("till");
    let request_id = Uuid::new_v4().to_string();
    let receive = |second: &str| {
        let line = |index: usize, quantity: &str| json!({"line_id": record["lines"][index]["line_id"], "qty_received": quantity});
        json!({
            "action": "transfers_receive",
            "request_id": request_id,
            "arguments": {"transfer_id": transfer_id, "lines": [line(0, "1"), line(1, second)]},
        })
    };
    // One line is right and the other wrong. The failed write must roll back both the
    // movement at the destination and the receipt of the first line.
    mcp.write_refused(&receive("0.75"), "qty").await;
    let failed = mcp.read("transfers_get", args.clone()).await;
    assert_eq!(failed["status"], "in_transit");
    let lines = failed["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 2);
    for line in lines {
        assert_eq!(line.get("qty_received"), Some(&Value::Null));
    }
    assert_eq!(balances(&mcp, &sku_id).await, at_source("0"));
    let delivered = mcp.write(&receive("1")).await;
    assert_eq!(delivered["status"], "completed");
    assert_eq!(delivered["result"]["status"], "received");
    assert_eq!(mcp.write(&receive("1")).await, delivered);
    assert_eq!(mcp.lookup(&json!(request_id)).await, delivered);
    set_role("owner");
    assert_eq!(
        balances(&mcp, &sku_id).await,
        BTreeMap::from([(source.clone(), dec("0")), (destination.clone(), dec("2"))])
    );

    let accounts = account_ids(&staff).await;
    for (action, arguments) in [
        (
            "quotes_create_draft",
            json!({"customer_id": customer_id, "lines": [{"sku_id": sku_id, "qty": 1}]}),
        ),
        (
            "journals_create_draft",
            json!({
                "entry_date": today(),
                "lines": [
                    {"account_id": accounts["5000"], "debit_zar": "5"},
                    {"account_id": accounts["1100"], "credit_zar": "5"},
                ],
            }),
        ),
    ] {
        let change = write(action, arguments);
        let draft = mcp.write(&change).await;
        assert!(!text(&draft["result"]["number"]).is_empty(), "{draft}");
        assert_eq!(draft["result"]["status"], "draft");
        assert_eq!(mcp.lookup(&change["request_id"]).await, draft);
    }

    let events_of_transfer = events(&staff, transfer_id).await;
    for operation in [&original, &shipped, &delivered] {
        let rows: Vec<&Value> = events_of_transfer
            .iter()
            .filter(|event| event["operation_id"] == operation["operation_id"])
            .collect();
        for row in &rows {
            assert_eq!(row["record_id"], transfer_id);
            assert_eq!(row["origin"], "mcp");
            assert_eq!(row["actor"], OWNER_EMAIL);
            assert_eq!(row["token_id"], token["id"]);
        }
        let mentioning = |words: &str| {
            let summaries = rows.iter().map(|row| text(&row["summary"]));
            summaries.filter(|summary| summary.contains(words)).count()
        };
        assert_eq!(mentioning("write completed"), 1);
        assert!(mentioning("write replayed") > 0);
    }
    let denied = events(&staff, "denied").await;
    assert!(denied.iter().any(|event| {
        let summary = text(&event["summary"]);
        summary.contains("write requested") && summary.contains("transfers dispatch")
    }));
}
