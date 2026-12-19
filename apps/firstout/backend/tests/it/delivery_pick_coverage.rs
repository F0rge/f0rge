//! Outbound delivery uses the stock that actually reached staging.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{
        customers::retail_customer,
        fulfilment::{accepted_order, pick_transfers, receive_transfer},
        laybys::layby_payload,
        ledger::{id_of, list, post_empty},
        rows::{create, insert, insert_all},
        skus::{priced_sku, stocked_kit},
        stock::on_hand_or_zero,
        values::text,
    },
    row,
};

/// Python's `_request` without a body: `POST` and the status it must answer.
async fn act(client: &Client, path: &str, status: u16) -> Value {
    post_empty(client, &format!("/api/v1{path}"))
        .await
        .expect(status)
}

async fn post(client: &Client, path: &str, body: Value, status: u16) -> Value {
    let path = format!("/api/v1{path}");
    client.post(&path, body).await.expect(status)
}

async fn get(client: &Client, path: &str) -> Value {
    client.get(&format!("/api/v1{path}")).await.expect(200)
}

/// One kit and one lamp, sold and not held.
async fn sell(client: &Client, kind: &str, showroom: &str, kit: &str, lamp: &str) -> Value {
    let buyer = "Synthetic delivery buyer";
    let lines = json!([{"sku_id": kit, "qty": 1}, {"sku_id": lamp, "qty": 1}]);
    if kind == "sales_order" {
        let terms = json!({
            "location_id": showroom,
            "hold_stock": false,
            "deposit": {"amount": "100.00", "tender": "cash"},
        });
        return accepted_order(client, buyer, lines, terms).await;
    }
    let customer = retail_customer(client, buyer).await;
    if kind == "layby" {
        let mut payload = layby_payload(&customer, showroom, kit, "500.00");
        payload["hold_stock"] = json!(false);
        payload["lines"] = lines;
        return post(client, "/laybys", payload, 201).await;
    }
    let described =
        |sku| json!({"sku_id": sku, "qty": 1, "description": "Synthetic delivery line"});
    let invoice = json!({
        "customer_id": customer,
        "issue_date": "2026-09-01",
        "payment": {"tender": "cash", "paid_on": "2026-09-01"},
        "lines": [described(kit), described(lamp)],
    });
    post(client, "/invoices", invoice, 201).await
}

fn set_status(app: &TestApp, table: &str, id: &str, status: &str) {
    let statement = format!("UPDATE {table} SET status = $2 WHERE id = $1::uuid");
    assert_eq!(app.sql(&statement, &[id, status]), 1);
}

/// The order behind the delivery came from the storefront, so its steps are reported there.
/// Returns the handoff's ID.
fn storefront_handoff(app: &TestApp, order: &Value) -> String {
    let payment = app.value(
        "SELECT to_jsonb(id) AS value FROM journal_entries WHERE document_type = 'payment'",
        &[],
    );
    insert(
        app,
        "ops_commerce_orders",
        json!({
            "company_id": app.team_id(),
            "channel": "storefront",
            "external_order_id": "delivery-recovery-order",
            "external_payment_id": "delivery-recovery-payment",
            "gateway_provider": "paystack",
            "gateway_reference": "delivery-recovery-payment",
            "currency_code": "ZAR",
            "captured_amount_minor": 10000,
            "payload_sha256": "0".repeat(64),
            "payload": {"fulfillment": {"type": "delivery"}},
            "correlation_id": "delivery-recovery",
            "status": "imported",
            "attempt_count": 0,
            "sales_order_id": order["id"],
            "payment_journal_id": payment,
        }),
    )
}

/// What the storefront was told, in order.
fn storefront_statuses(app: &TestApp, handoff_id: &str) -> Vec<String> {
    let events = app.rows(
        "SELECT status FROM ops_commerce_fulfillment_events
         WHERE handoff_id = $1::uuid ORDER BY revision",
        &[handoff_id],
    );
    let status = |event: &Value| text(&event["status"]).to_owned();
    events.iter().map(status).collect()
}

/// A kit whose chairs never left the showroom: the transfer that should bring them to staging
/// is cancelled. Nothing may be delivered until it is sent again and received. `legacy` is
/// the status of a delivery an earlier release had already made for the same sale.
#[actix_web::test]
async fn test_delivery_waits_for_cancelled_split_pick_retry() {
    for (source_type, legacy) in [
        ("layby", None),
        ("sales_order", None),
        ("invoice", None),
        ("layby", Some("draft")),
        ("sales_order", Some("packed")),
        ("invoice", Some("packed")),
        ("invoice", Some("loaded")),
        ("layby", Some("loaded")),
        ("sales_order", Some("loaded")),
    ] {
        println!("{source_type}, legacy delivery: {legacy:?}");
        waits_for_retry(source_type, legacy).await;
    }
}

async fn waits_for_retry(source_type: &str, legacy: Option<&str>) {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let warehouse = app.location_id(&owner, "Kramerville").await;
    let place = json!({"name": "Synthetic delivery staging", "type": "warehouse"});
    let staging = create(&owner, "locations", place).await;
    let kit = stocked_kit(&owner, "DELIVERY-PICK", (&warehouse, 1), (&showroom, 4)).await;
    let lamp = priced_sku(&owner, "DELIVERY-LAMP", "100.00").await;
    let source = sell(&owner, source_type, &showroom, &kit.parent, id_of(&lamp)).await;
    let source_key = format!("{source_type}_id");
    let payload = |location: &str| {
        let mut body = json!({"source_type": source_type, "location_id": location});
        body[&source_key] = source["id"].clone();
        body
    };
    let wrong_location = matches!(
        (source_type, legacy),
        ("invoice", Some("packed")) | ("invoice" | "sales_order", Some("loaded"))
    );
    let storefront = source_type == "sales_order" && legacy == Some("loaded");
    let mut handoff = None;
    let mut delivery = None;
    if let Some(status) = legacy {
        let location = if wrong_location { &showroom } else { &staging };
        let id = create(&owner, "deliveries", payload(location)).await;
        if storefront {
            handoff = Some(storefront_handoff(&app, &source));
            act(&owner, &format!("/deliveries/{id}/pack"), 200).await;
            act(&owner, &format!("/deliveries/{id}/load"), 200).await;
        } else if status != "draft" {
            set_status(&app, "deliveries", &id, status);
        }
        delivery = Some(id);
    }

    let pick_source = if source_type == "sales_order" {
        json!({"sales_order_line_id": row(&source["lines"], "sku_id", &kit.parent)["id"]})
    } else {
        let mut body = json!({});
        body[&source_key] = source["id"].clone();
        body
    };
    let pick = create(&owner, "picks", pick_source).await;
    let pick_url = format!("/picks/{pick}");
    let split = json!({"confirm_split": true});
    post(&owner, &format!("{pick_url}/confirm"), split, 200).await;
    let at_staging = json!({"staging_location_id": staging});
    post(&owner, &format!("{pick_url}/complete"), at_staging, 200).await;

    let dispatched = json!(pick_transfers(&owner, &pick).await);
    let from_showroom = id_of(row(&dispatched, "from_location_id", &showroom));
    act(&owner, &format!("/transfers/{from_showroom}/cancel"), 200).await;
    receive_transfer(&owner, row(&dispatched, "from_location_id", &warehouse)).await;

    if legacy.is_some() {
        // Reproduce the old false-ready pick behind an already-created delivery.
        set_status(&app, "picks", &pick, "staged");
    }
    let names_staging = |denied: Value| {
        let detail = text(&denied["detail"]).to_lowercase();
        assert!(detail.contains("staging"), "{detail}");
    };
    if let (Some(id), Some(status)) = (&delivery, legacy) {
        let url = format!("/deliveries/{id}");
        let actions: &[&str] = match status {
            "draft" => &["pack"],
            "packed" => &["load", "complete"],
            _ => &["complete"],
        };
        for action in actions {
            names_staging(act(&owner, &format!("{url}/{action}"), 409).await);
        }
        assert_eq!(get(&owner, &url).await["status"], status);
        if status == "loaded" {
            act(&owner, &format!("{url}/cancel"), 409).await;
        }
    } else {
        names_staging(post(&owner, "/deliveries", payload(&staging), 409).await);
    }

    assert_eq!(on_hand_or_zero(&owner, &kit.chairs, &showroom).await, 4.0);
    post(&owner, &format!("{pick_url}/complete"), json!({}), 200).await;
    let mut pending = pick_transfers(&owner, &pick).await;
    pending.retain(|transfer| transfer["status"] == "in_transit");
    assert_eq!(pending.len(), 1, "{pending:?}");
    receive_transfer(&owner, &pending[0]).await;

    if wrong_location {
        let url = format!("/deliveries/{}", delivery.as_ref().unwrap());
        let denied = act(&owner, &format!("{url}/complete"), 409).await;
        assert_eq!(denied["detail"]["code"], "delivery_rebooking_required");
        let message = text(&denied["detail"]["message"]);
        assert!(message.contains("Synthetic delivery staging"), "{message}");
        post(&owner, "/deliveries", payload(&staging), 409).await;
        let cancelled = act(&owner, &format!("{url}/cancel"), 200).await;
        assert_eq!(cancelled["status"], "cancelled");
        delivery = Some(create(&owner, "deliveries", payload(&staging)).await);
        if let Some(handoff) = &handoff {
            assert_eq!(
                storefront_statuses(&app, handoff),
                ["ready_for_delivery", "out_for_delivery"]
            );
        }
    } else if let (Some(id), Some("loaded")) = (&delivery, legacy) {
        act(&owner, &format!("/deliveries/{id}/cancel"), 409).await;
    }

    let delivery = match delivery {
        Some(id) => id,
        None => {
            let deliveries = get(&owner, "/deliveries").await;
            id_of(row(&deliveries["items"], &source_key, id_of(&source))).to_owned()
        }
    };
    let url = format!("/deliveries/{delivery}");
    let ready = get(&owner, &url).await;
    assert_eq!(ready["location_id"], staging.as_str());
    row(&ready["lines"], "sku_id", id_of(&lamp));
    if ready["status"] == "draft" {
        act(&owner, &format!("{url}/pack"), 200).await;
    }
    if ready["status"] != "loaded" {
        act(&owner, &format!("{url}/load"), 200).await;
    }
    if let Some(handoff) = &handoff {
        assert_eq!(
            storefront_statuses(&app, handoff),
            ["ready_for_delivery", "out_for_delivery"]
        );
    }
    if source_type == "invoice" && legacy.is_none() {
        // A later return changes the outstanding invoice, not the contents as loaded.
        let lamp_line = row(&source["lines"], "sku_id", id_of(&lamp));
        let returned = json!({
            "invoice_id": source["id"],
            "location_id": staging,
            "reason": "damaged",
            "disposition": "write_off",
            "lines": [{"invoice_line_id": lamp_line["id"], "qty": 1}],
        });
        let returned = create(&owner, "returns", returned).await;
        act(&owner, &format!("/returns/{returned}/complete"), 200).await;
        act(&owner, &format!("{url}/cancel"), 409).await;
        assert_eq!(get(&owner, &url).await["status"], "loaded");
        return;
    }
    let delivered = act(&owner, &format!("{url}/complete"), 200).await;
    assert_eq!(delivered["status"], "delivered");
    if let Some(handoff) = &handoff {
        assert_eq!(
            storefront_statuses(&app, handoff),
            ["ready_for_delivery", "out_for_delivery", "delivered"]
        );
    }
}

/// `legacy` is the status of a delivery that an earlier release had filled with the parts of
/// the first kit only.
#[actix_web::test]
async fn test_first_pick_does_not_replace_other_lines_for_the_same_kit_sku() {
    for legacy in [None, Some("draft"), Some("packed"), Some("loaded")] {
        println!("legacy delivery: {legacy:?}");
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let showroom = app.location_id(&owner, "Bedfordview").await;
        let stock = showroom.as_str();
        let kit = stocked_kit(&owner, "REPEATED-DELIVERY-KIT", (stock, 3), (stock, 12)).await;
        let lines = json!([{"sku_id": kit.parent, "qty": 1}, {"sku_id": kit.parent, "qty": 2}]);
        let terms = json!({"location_id": showroom, "hold_stock": false});
        let order = accepted_order(&owner, "Synthetic repeated kit buyer", lines, terms).await;
        assert_eq!(list(&order["lines"]).len(), 2);
        let first = json!({"sales_order_line_id": order["lines"][0]["id"]});
        let pick_url = format!("/picks/{}", create(&owner, "picks", first).await);
        let split = json!({"confirm_split": true});
        post(&owner, &format!("{pick_url}/confirm"), split, 200).await;
        let here = json!({"staging_location_id": showroom});
        post(&owner, &format!("{pick_url}/complete"), here, 200).await;

        let deliveries = get(&owner, "/deliveries").await;
        let mut delivery =
            id_of(row(&deliveries["items"], "sales_order_id", id_of(&order))).to_owned();
        let detail = get(&owner, &format!("/deliveries/{delivery}")).await;
        let lines: Vec<(&str, i64)> = list(&detail["lines"])
            .iter()
            .map(|line| (text(&line["sku_id"]), line["qty"].as_i64().unwrap()))
            .collect();
        let parent = kit.parent.as_str();
        assert_eq!(lines, [(parent, 1), (parent, 2)]);

        if let Some(status) = legacy {
            set_status(&app, "deliveries", &delivery, status);
            app.sql(
                "DELETE FROM delivery_lines WHERE delivery_id = $1::uuid",
                &[&delivery],
            );
            let part = |sku: &str, description: &str, quantity: i64| {
                json!({"delivery_id": delivery, "sku_id": sku, "description": description,
                       "qty": quantity, "sort_order": 0})
            };
            let parts = vec![part(&kit.table, "Table", 1), part(&kit.chairs, "Chair", 4)];
            insert_all(&app, "delivery_lines", parts);

            let action = if status == "draft" {
                "pack"
            } else {
                "complete"
            };
            let url = format!("/deliveries/{delivery}");
            let refused = act(&owner, &format!("{url}/{action}"), 409).await;
            assert_eq!(refused["detail"]["code"], "delivery_rebooking_required");
            let message = text(&refused["detail"]["message"]);
            assert!(message.contains("quantities"), "{message}");
            let cancelled = act(&owner, &format!("{url}/cancel"), 200).await;
            assert_eq!(cancelled["status"], "cancelled");
            let again = json!({
                "source_type": "sales_order",
                "sales_order_id": order["id"],
                "location_id": showroom,
            });
            delivery = create(&owner, "deliveries", again).await;
        }
        act(&owner, &format!("/deliveries/{delivery}/pack"), 200).await;
    }
}

#[actix_web::test]
async fn test_single_sold_kit_delivery_retains_its_component_snapshot() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let warehouse = app.location_id(&owner, "Kramerville").await;
    let stock = warehouse.as_str();
    let kit = stocked_kit(&owner, "SNAPSHOT-DELIVERY-KIT", (stock, 1), (stock, 4)).await;
    let pick = create(&owner, "picks", json!({"sku_id": kit.parent, "qty": 1})).await;
    let pick_url = format!("/picks/{pick}");
    post(&owner, &format!("{pick_url}/confirm"), json!({}), 200).await;
    let here = json!({"staging_location_id": warehouse});
    post(&owner, &format!("{pick_url}/complete"), here, 200).await;
    let checkout = json!({
        "location_id": showroom,
        "tender": "cash",
        "pick_id": pick,
        "lines": [{"sku_id": kit.parent, "qty": 1}],
    });
    let sale = post(&owner, "/till/sales", checkout, 201).await;
    let invoice_id = text(&sale["invoice_id"]);
    let snapshot = || {
        app.rows(
            "SELECT kit_fulfillment FROM invoice_lines WHERE invoice_id = $1::uuid",
            &[invoice_id],
        )
        .remove(0)["kit_fulfillment"]
            .clone()
    };
    let sold = snapshot();
    assert_eq!(sold["pick_id"], pick.as_str());

    let deliveries = get(&owner, "/deliveries").await;
    let delivery = id_of(row(&deliveries["items"], "invoice_id", invoice_id));
    let packed = act(&owner, &format!("/deliveries/{delivery}/pack"), 200).await;
    let lines: BTreeMap<&str, i64> = list(&packed["lines"])
        .iter()
        .map(|line| (text(&line["sku_id"]), line["qty"].as_i64().unwrap()))
        .collect();
    let parts = [(kit.table.as_str(), 1), (kit.chairs.as_str(), 4)];
    assert_eq!(lines, BTreeMap::from(parts));
    assert_eq!(snapshot(), sold);
}
