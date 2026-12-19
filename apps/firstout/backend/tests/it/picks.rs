//! Picks of kits whose parts stand in more than one location.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::support::{
    Client, Response, TestApp,
    factories::{
        fulfilment::{
            accepted_order, adjust_in, confirmed_kit_pick, fully_held_order, pick_transfers,
            receive_transfer, unheld_kit_sale,
        },
        ledger::{id_of, list, post_empty},
        purchasing::receive,
        record_workspace::query,
        rows::create,
        skus::{Kit, opening_sku, priced_sku, put_bom, sku, stocked_kit},
        stock::on_hand_or_zero,
        till::SALES,
        values::{dec, decimal, text},
    },
    pdf, row,
};

const PICKS: &str = "/api/v1/picks";

/// The two locations every business starts with.
struct Places {
    kramerville: String,
    bedford: String,
}

async fn places(app: &TestApp, owner: &Client) -> Places {
    Places {
        kramerville: app.location_id(owner, "Kramerville").await,
        bedford: app.location_id(owner, "Bedfordview").await,
    }
}

async fn till(app: &TestApp) -> Client {
    app.staff("till-po@example.com", "till").await
}

/// A draft pick of one unit of a SKU.
async fn pick_one(client: &Client, sku_id: &str) -> Value {
    let body = json!({"sku_id": sku_id, "qty": 1});
    client.post(PICKS, body).await.expect(201)
}

async fn preview_line(client: &Client, sku_id: &str) -> Value {
    let body = json!({"sku_id": sku_id, "qty": 1});
    let preview = client.post(&format!("{PICKS}/preview"), body).await;
    preview.expect(200)["lines"][0].clone()
}

async fn confirm(client: &Client, pick_id: &str, body: Value) -> Response {
    client
        .post(&format!("{PICKS}/{pick_id}/confirm"), body)
        .await
}

async fn complete(client: &Client, pick_id: &str, body: Value) -> Response {
    client
        .post(&format!("{PICKS}/{pick_id}/complete"), body)
        .await
}

async fn get_pick(client: &Client, pick_id: &str) -> Value {
    client.get(&format!("{PICKS}/{pick_id}")).await.expect(200)
}

/// A cash sale of these SKUs and quantities. Change fields on the returned body.
fn cash_sale(location_id: &str, lines: &[(&str, i64)]) -> Value {
    let lines: Vec<Value> = lines
        .iter()
        .map(|(sku_id, quantity)| json!({"sku_id": sku_id, "qty": quantity}))
        .collect();
    json!({"location_id": location_id, "lines": lines, "tender": "cash"})
}

/// The allocations that take something.
fn positive(line: &Value) -> Vec<&Value> {
    let cells = list(&line["allocations"]).iter();
    cells
        .filter(|cell| cell["qty"].as_i64().unwrap() > 0)
        .collect()
}

/// What a till sale recorded about the kits it took apart.
fn stored_history(app: &TestApp, invoice_id: &str, sku_id: &str) -> Value {
    app.rows(
        "SELECT kit_fulfillment FROM invoice_lines WHERE invoice_id = $1::uuid AND sku_id = $2::uuid",
        &[invoice_id, sku_id],
    )
    .remove(0)["kit_fulfillment"]
        .clone()
}

#[actix_web::test]
async fn test_always_prefer_warehouse_flip_changes_preview() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let Places {
        kramerville,
        bedford,
    } = places(&app, &owner).await;
    let chairs = opening_sku(&owner, "PCK-PREF-CHAIR", &kramerville, 4, "100.00", None).await;
    adjust_in(&owner, &bedford, id_of(&chairs), 4, "100.00").await;
    let parent = priced_sku(&owner, "PCK-PREF-SET", "2000.00").await;
    put_bom(&owner, id_of(&parent), &[(id_of(&chairs), 4)]).await;

    let settings = owner.get("/api/v1/settings").await.expect(200);
    assert_eq!(settings["always_prefer_warehouse"], true);
    assert_eq!(settings["pick_priority"], json!([]));
    let priority =
        json!({"always_prefer_warehouse": true, "pick_priority": [bedford, kramerville]});
    owner.patch("/api/v1/settings", priority).await.expect(200);

    let preferred = preview_line(&owner, id_of(&parent)).await;
    assert_eq!(positive(&preferred)[0]["location_id"], kramerville.as_str());

    let flipped = json!({"always_prefer_warehouse": false});
    owner.patch("/api/v1/settings", flipped).await.expect(200);
    let skipped = preview_line(&owner, id_of(&parent)).await;
    assert_eq!(positive(&skipped)[0]["location_id"], bedford.as_str());
}

#[actix_web::test]
async fn test_leave_behind_and_confirm_split() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let Places {
        kramerville,
        bedford,
    } = places(&app, &owner).await;
    let kit = stocked_kit(&owner, "PCK-LEAVE", (&kramerville, 1), (&kramerville, 6)).await;
    let pick = pick_one(&owner, &kit.parent).await;
    assert!(text(&pick["number"]).starts_with("PCK-"));
    let chairs = row(&pick["lines"], "sku_id", &kit.chairs);
    assert_eq!(chairs["qty_needed"], 4);
    let taken = row(&chairs["allocations"], "location_id", &kramerville);
    assert_eq!(taken["qty"], 4);
    let left = on_hand_or_zero(&owner, &kit.chairs, &kramerville).await;
    assert_eq!(left, 6.0);

    let kit = stocked_kit(&owner, "PCK-SPLIT", (&kramerville, 1), (&bedford, 4)).await;
    let split = pick_one(&owner, &kit.parent).await;
    assert_eq!(split["needs_confirm"], true);
    let denied = confirm(&owner, id_of(&split), json!({})).await.expect(409);
    assert_eq!(denied["detail"], "confirm_split required");
    let agreed = json!({"confirm_split": true});
    let confirmed = confirm(&owner, id_of(&split), agreed).await.expect(200);
    assert_eq!(confirmed["status"], "confirmed");
}

#[actix_web::test]
async fn test_till_kit_requires_pick_does_not_drop_showroom_stock() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let Places {
        kramerville,
        bedford,
    } = places(&app, &owner).await;
    let kit = stocked_kit(&owner, "PCK-TILL409", (&bedford, 1), (&kramerville, 4)).await;
    let till = till(&app).await;
    let sale = cash_sale(&bedford, &[(&kit.parent, 1)]);
    let refused = till.post(SALES, sale).await.expect(409);
    let detail = &refused["detail"];
    assert_eq!(detail["code"], "kit_requires_pick");
    assert_eq!(list(&detail["kits"]).len(), 1);
    let block = &detail["kits"][0];
    assert_eq!(block["sku_id"], kit.parent.as_str());
    assert_eq!(block["sku_code"], "PCK-TILL409-SET");
    assert_eq!(block["sku_name"], "PCK-TILL409-SET");
    assert_eq!(block["location_id"], bedford.as_str());
    assert_eq!(block["location_name"], "Bedfordview");
    assert_eq!(block["qty"], 1);
    assert_eq!(block["reason"], "split_pick");
    let message = text(&block["message"]);
    assert!(message.contains("Create a pick"), "{message}");
    assert!(message.contains("PCK-TILL409-SET"), "{message}");
    assert_eq!(on_hand_or_zero(&owner, &kit.table, &bedford).await, 1.0);
}

#[actix_web::test]
async fn test_till_kit_blocks_list_each_kit_split_and_missing() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let Places {
        kramerville,
        bedford,
    } = places(&app, &owner).await;
    let split = stocked_kit(&owner, "PCK-MULTI-SPLIT", (&bedford, 1), (&kramerville, 4)).await;
    let missing = {
        let table = opening_sku(&owner, "PCK-MULTI-MISS-TABLE", &bedford, 1, "800.00", None).await;
        let chairs = sku("PCK-MULTI-MISS-CHAIR").create(&owner).await;
        let parent = priced_sku(&owner, "PCK-MULTI-MISS-SET", "5000.00").await;
        let parts = [(id_of(&table), 1), (id_of(&chairs), 4)];
        put_bom(&owner, id_of(&parent), &parts).await;
        id_of(&parent).to_owned()
    };
    let ready = stocked_kit(&owner, "PCK-MULTI-READY", (&bedford, 1), (&bedford, 4)).await;
    let till = till(&app).await;
    let sale = cash_sale(
        &bedford,
        &[(&ready.parent, 1), (&split.parent, 1), (&missing, 1)],
    );
    let refused = till.post(SALES, sale).await.expect(409);
    let detail = &refused["detail"];
    assert_eq!(detail["code"], "kit_requires_pick");
    // The till drops a kit that does not look exactly like this and shows a plain error instead.
    for kit in list(&detail["kits"]) {
        let mut fields: Vec<&str> = Vec::new();
        for (name, value) in kit.as_object().unwrap() {
            assert!(
                if name == "qty" {
                    value.is_i64()
                } else {
                    value.is_string()
                },
                "{name}: {value}"
            );
            fields.push(name);
        }
        fields.sort_unstable();
        assert_eq!(
            fields,
            [
                "location_id",
                "location_name",
                "message",
                "qty",
                "reason",
                "sku_code",
                "sku_id",
                "sku_name"
            ]
        );
    }
    let reasons: BTreeMap<&str, &str> = list(&detail["kits"])
        .iter()
        .map(|kit| (text(&kit["sku_code"]), text(&kit["reason"])))
        .collect();
    // The kit that is ready is not among them.
    assert_eq!(
        reasons,
        BTreeMap::from([
            ("PCK-MULTI-SPLIT-SET", "split_pick"),
            ("PCK-MULTI-MISS-SET", "missing_parts"),
        ])
    );
    let message = text(&detail["message"]);
    assert!(message.contains("PCK-MULTI-SPLIT-SET"), "{message}");
    assert!(message.contains("PCK-MULTI-MISS-SET"), "{message}");
    assert_eq!(on_hand_or_zero(&owner, &ready.table, &bedford).await, 1.0);
    assert_eq!(on_hand_or_zero(&owner, &ready.chairs, &bedford).await, 4.0);
}

#[actix_web::test]
async fn test_till_two_confirmed_picks_sell_both_kits() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let Places {
        kramerville,
        bedford,
    } = places(&app, &owner).await;
    let stock = kramerville.as_str();
    let first = stocked_kit(&owner, "PCK-TWO-A", (stock, 1), (stock, 4)).await;
    let second = stocked_kit(&owner, "PCK-TWO-B", (stock, 1), (stock, 4)).await;
    let price = Some("100.00");
    let lamp = opening_sku(&owner, "PCK-TWO-LAMP", &bedford, 3, "30.00", price).await;
    let lamp = id_of(&lamp);
    let mut pick_ids = Vec::new();
    for kit in [&first, &second] {
        let pick = pick_one(&owner, &kit.parent).await;
        confirm(&owner, id_of(&pick), json!({})).await.expect(200);
        pick_ids.push(id_of(&pick).to_owned());
    }
    let till = till(&app).await;
    let mut checkout = cash_sale(
        &bedford,
        &[(&first.parent, 1), (&second.parent, 1), (lamp, 2)],
    );
    checkout["pick_ids"] = json!(pick_ids);
    let sale = till.post(SALES, checkout).await.expect(201);
    let sold: BTreeMap<&str, (i64, _)> = list(&sale["lines"])
        .iter()
        .map(|line| {
            let amounts = (line["qty"].as_i64().unwrap(), decimal(&line["unit_ex_vat"]));
            (text(&line["sku_id"]), amounts)
        })
        .collect();
    assert_eq!(
        sold,
        BTreeMap::from([
            (first.parent.as_str(), (1, dec("5000.00"))),
            (second.parent.as_str(), (1, dec("5000.00"))),
            (lamp, (2, dec("100.00"))),
        ])
    );
    assert_eq!(on_hand_or_zero(&owner, lamp, &bedford).await, 1.0);
    for part in [&first.table, &first.chairs, &second.table, &second.chairs] {
        assert_eq!(on_hand_or_zero(&owner, part, &kramerville).await, 0.0);
    }

    // Completing a confirmed pick after sale still stages it for delivery, without
    // taking more stock or treating its original allocation as an available transfer.
    let pick_id = pick_ids[0].as_str();
    let showroom = json!({"staging_location_id": bedford});
    complete(&till, pick_id, showroom).await.expect(409);

    // Sales written by the earlier implementation could contain a sold split pick.
    let invoice_id = text(&sale["invoice_id"]);
    let original = stored_history(&app, invoice_id, &first.parent);
    let store = |history: &Value| {
        let changed = app.sql(
            "UPDATE invoice_lines SET kit_fulfillment = $3::jsonb
             WHERE invoice_id = $1::uuid AND sku_id = $2::uuid",
            &[invoice_id, &first.parent, &history.to_string()],
        );
        assert_eq!(changed, 1);
    };
    let mut split = original.clone();
    for part in split["components"].as_array_mut().unwrap() {
        let chairs = part["sku_id"] == first.chairs.as_str();
        part["location_id"] = json!(if chairs { &bedford } else { &kramerville });
    }
    store(&split);
    let refused = complete(&till, pick_id, json!({})).await;
    refused.expect(409);
    assert!(
        refused.text().contains("no single staging location"),
        "{}",
        refused.text()
    );
    let persisted = get_pick(&owner, pick_id).await;
    assert_eq!(persisted.get("staging_location_id"), Some(&Value::Null));
    store(&original);

    let completed = complete(&till, pick_id, json!({})).await.expect(200);
    assert_eq!(completed["status"], "staged");
    assert_eq!(completed["staging_location_id"], kramerville.as_str());
    assert_eq!(completed["invoice_id"], sale["invoice_id"]);
    let line = &completed["lines"][0];
    let allocated: i64 = list(&line["allocations"])
        .iter()
        .map(|cell| cell["qty"].as_i64().unwrap())
        .sum();
    assert_eq!(line["qty_needed"], allocated);
    assert!(pick_transfers(&owner, pick_id).await.is_empty());
}

#[actix_web::test]
async fn test_till_kit_100_percent_showroom_still_sells() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let bedford = app.location_id(&owner, "Bedfordview").await;
    let kit = stocked_kit(&owner, "PCK-TILL-OK", (&bedford, 1), (&bedford, 4)).await;
    let till = till(&app).await;
    let sale = cash_sale(&bedford, &[(&kit.parent, 1)]);
    let sale = till.post(SALES, sale).await.expect(201);
    assert_eq!(sale["lines"][0]["sku_id"], kit.parent.as_str());
    assert_eq!(on_hand_or_zero(&owner, &kit.table, &bedford).await, 0.0);
    assert_eq!(on_hand_or_zero(&owner, &kit.chairs, &bedford).await, 0.0);
}

#[actix_web::test]
async fn test_complete_creates_f2_then_receive_stages() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let Places {
        kramerville,
        bedford,
    } = places(&app, &owner).await;
    let kit = stocked_kit(&owner, "PCK-F2", (&kramerville, 1), (&bedford, 4)).await;
    let pick = pick_one(&owner, &kit.parent).await;
    let pick_id = id_of(&pick);
    let agreed = json!({"confirm_split": true});
    confirm(&owner, pick_id, agreed).await.expect(200);
    let before = on_hand_or_zero(&owner, &kit.chairs, &kramerville).await;
    let completed = complete(&owner, pick_id, json!({})).await.expect(200);
    assert_eq!(completed["status"], "picking");
    let transfers = pick_transfers(&owner, pick_id).await;
    assert_eq!(transfers.len(), 1);
    assert_eq!(transfers[0]["status"], "in_transit");
    assert_eq!(transfers[0]["to_location_id"], kramerville.as_str());
    let in_transit = on_hand_or_zero(&owner, &kit.chairs, &kramerville).await;
    assert_eq!(in_transit, before);

    receive_transfer(&owner, &transfers[0]).await;
    assert_eq!(get_pick(&owner, pick_id).await["status"], "staged");
}

#[actix_web::test]
async fn test_till_staged_kit_uses_staging_quantity_and_cost() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let Places {
        kramerville: warehouse,
        bedford: showroom,
    } = places(&app, &owner).await;
    let kit = stocked_kit(&owner, "PCK-STAGED-SALE", (&warehouse, 1), (&showroom, 4)).await;
    let pick = pick_one(&owner, &kit.parent).await;
    let pick_id = id_of(&pick);
    let agreed = json!({"confirm_split": true});
    confirm(&owner, pick_id, agreed).await.expect(200);

    // Source chairs cost R100. Add four R150 chairs at staging after allocation
    // so receipt blends them to R125, which is the value of the stock sold.
    adjust_in(&owner, &warehouse, &kit.chairs, 4, "150.00").await;

    let mut checkout = cash_sale(&showroom, &[(&kit.parent, 1)]);
    checkout["pick_id"] = json!(pick_id);
    let refuse = async |reason: &str| {
        let refused = owner.post(SALES, checkout.clone()).await;
        refused.expect(409);
        assert!(refused.text().contains(reason), "{}", refused.text());
    };
    let chairs_at = async |place: &str| on_hand_or_zero(&owner, &kit.chairs, place).await;
    refuse("Stage split pick").await;
    let still_confirmed = get_pick(&owner, pick_id).await;
    assert_eq!(still_confirmed["status"], "confirmed");
    assert_eq!(still_confirmed.get("invoice_id"), Some(&Value::Null));
    assert_eq!(chairs_at(&showroom).await, 4.0);

    let completed = complete(&owner, pick_id, json!({})).await.expect(200);
    assert_eq!(completed["status"], "picking");
    let transfers = pick_transfers(&owner, pick_id).await;
    refuse("Receive the staging transfers").await;
    assert_eq!(chairs_at(&warehouse).await, 4.0);

    receive_transfer(&owner, &transfers[0]).await;
    let sale = owner.post(SALES, checkout.clone()).await.expect(201);
    let invoice_id = text(&sale["invoice_id"]);
    assert_eq!(on_hand_or_zero(&owner, &kit.table, &warehouse).await, 0.0);
    assert_eq!(chairs_at(&warehouse).await, 4.0);
    assert_eq!(chairs_at(&showroom).await, 0.0);
    let deliveries = owner.get("/api/v1/deliveries").await.expect(200);
    let delivery = row(&deliveries["items"], "invoice_id", invoice_id);
    assert_eq!(delivery["location_id"], warehouse.as_str());

    refuse("already linked to an invoice").await;
    assert_eq!(chairs_at(&warehouse).await, 4.0);

    let journals = owner.get("/api/v1/journals").await.expect(200);
    let cogs = list(&journals["items"])
        .iter()
        .find(|entry| {
            let memo = entry["memo"].as_str().unwrap_or_default();
            entry["document_id"] == invoice_id && memo.starts_with("COGS for till sale")
        })
        .unwrap_or_else(|| panic!("no COGS entry: {journals}"));
    let journal = owner
        .get(&format!("/api/v1/journals/{}", id_of(cogs)))
        .await
        .expect(200);
    let credit = row(&journal["lines"], "account_code", "1300");
    assert_eq!(decimal(&credit["credit_zar"]), dec("1300.00"));
    let debit = list(&journal["lines"])
        .iter()
        .find(|line| decimal(&line["debit_zar"]) > dec("0"))
        .unwrap();

    let history = stored_history(&app, invoice_id, &kit.parent);
    assert_eq!(history["pick_id"], pick_id);
    assert_eq!(history["cogs_account_code"], debit["account_code"]);
    let parts: BTreeMap<&str, _> = list(&history["components"])
        .iter()
        .map(|part| {
            let taken = (
                text(&part["location_id"]),
                part["qty"].as_i64().unwrap(),
                decimal(&part["unit_cost_zar"]),
                decimal(&part["total_zar"]),
            );
            (text(&part["sku_id"]), taken)
        })
        .collect();
    let place = warehouse.as_str();
    assert_eq!(
        parts,
        BTreeMap::from([
            (kit.table.as_str(), (place, 1, dec("800"), dec("800"))),
            (kit.chairs.as_str(), (place, 4, dec("125"), dec("500"))),
        ])
    );
}

#[actix_web::test]
async fn test_cancelled_split_transfer_requires_only_missing_stock_to_be_retried() {
    for legacy_false_staged in [false, true] {
        println!("wrongly staged by an earlier release: {legacy_false_staged}");
        retry_only_missing_stock(legacy_false_staged).await;
    }
}

async fn retry_only_missing_stock(legacy_false_staged: bool) {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let Places {
        kramerville: warehouse,
        bedford: showroom,
    } = places(&app, &owner).await;
    let place = json!({"name": "Synthetic staging", "type": "warehouse"});
    let staging = create(&owner, "locations", place).await;
    let Kit {
        parent,
        table,
        chairs,
    } = stocked_kit(&owner, "PCK-CANCEL-RETRY", (&warehouse, 2), (&showroom, 4)).await;
    let fixture = "PCK-CANCEL-RETRY-FIXTURE";
    let fixture = opening_sku(&owner, fixture, &staging, 1, "30.00", None).await;
    let fixture = id_of(&fixture);
    put_bom(&owner, &parent, &[(&table, 1), (&chairs, 4), (fixture, 1)]).await;
    let layby = unheld_kit_sale(&owner, "layby", &parent, &showroom).await;
    let pick = confirmed_kit_pick(&owner, &layby).await;
    let pick_id = id_of(&pick);
    let at_staging = json!({"staging_location_id": staging});
    let initial = complete(&owner, pick_id, at_staging).await.expect(200);
    assert_eq!(initial["status"], "picking");
    let dispatched = json!(pick_transfers(&owner, pick_id).await);
    let from = |place: &str| row(&dispatched, "from_location_id", place);
    let (from_warehouse, from_showroom) = (from(&warehouse), from(&showroom));
    assert_eq!(list(&dispatched).len(), 2);

    // Separate stock happens to fill the missing SKU at staging but is not part of this pick.
    adjust_in(&owner, &staging, &chairs, 4, "200").await;

    let cancel = format!("/api/v1/transfers/{}/cancel", id_of(from_showroom));
    post_empty(&owner, &cancel).await.expect(200);
    receive_transfer(&owner, from_warehouse).await;
    assert_eq!(get_pick(&owner, pick_id).await["status"], "picking");
    let deliveries = owner.get("/api/v1/deliveries").await.expect(200);
    let mut laybys = list(&deliveries["items"])
        .iter()
        .map(|row| &row["layby_id"]);
    assert!(laybys.all(|id| *id != layby.body["id"]), "{deliveries}");

    if legacy_false_staged {
        app.sql(
            "UPDATE picks SET status = 'staged' WHERE id = $1::uuid",
            &[pick_id],
        );
        assert_eq!(get_pick(&owner, pick_id).await["status"], "picking");
        let active = format!("{PICKS}?source_type=layby&exclude_status=staged");
        let active = owner.get(&active).await.expect(200);
        assert_eq!(row(&active, "id", pick_id)["status"], "picking");
        let excluded = format!("{PICKS}?source_type=layby&exclude_status=picking");
        let excluded = owner.get(&excluded).await.expect(200);
        assert!(list(&excluded).iter().all(|row| row["id"] != pick_id));
        let search = json!({
            "q": pick["number"],
            "filters": [{"field": "status", "operator": "eq", "value": "picking"}],
        });
        let workspace = query(&owner, "picks", search).await;
        assert_eq!(workspace["counts"], json!({"active": 1, "archived": 0}));
        assert_eq!(list(&workspace["items"]).len(), 1);
        assert_eq!(workspace["items"][0]["id"], pick_id);
        assert_eq!(workspace["items"][0]["status"], "picking");
    }

    let on_hand = async |sku_id: &str, place: &str| on_hand_or_zero(&owner, sku_id, place).await;
    post_empty(&owner, &layby.issue).await.expect(409);
    assert_eq!(on_hand(&chairs, &showroom).await, 4.0);
    assert_eq!(on_hand(&chairs, &staging).await, 4.0);
    assert_eq!(on_hand(&table, &warehouse).await, 1.0);
    assert_eq!(on_hand(&table, &staging).await, 1.0);

    let wrong = json!({"staging_location_id": warehouse});
    complete(&owner, pick_id, wrong).await.expect(409);
    let retried = complete(&owner, pick_id, json!({})).await.expect(200);
    assert_eq!(retried["status"], "picking");
    let mut pending = pick_transfers(&owner, pick_id).await;
    pending.retain(|transfer| transfer["status"] == "in_transit");
    assert_eq!(pending.len(), 1);
    let replacement = &pending[0];
    assert_eq!(replacement["from_location_id"], showroom.as_str());
    assert_eq!(replacement["to_location_id"], staging.as_str());
    assert_eq!(list(&replacement["lines"]).len(), 1);
    let line = &replacement["lines"][0];
    assert_eq!(line["sku_id"], chairs.as_str());
    assert_eq!(line["qty_dispatched"].as_f64(), Some(4.0));
    complete(&owner, pick_id, json!({})).await.expect(409);
    assert_eq!(pick_transfers(&owner, pick_id).await.len(), 3);

    receive_transfer(&owner, replacement).await;
    let ready = get_pick(&owner, pick_id).await;
    assert_eq!(ready["status"], "staged");
    assert_eq!(ready["staging_location_id"], staging.as_str());
    let deliveries = owner.get("/api/v1/deliveries").await.expect(200);
    let delivery = row(&deliveries["items"], "layby_id", id_of(&layby.body));
    assert_eq!(delivery["location_id"], staging.as_str());
    post_empty(&owner, &layby.issue).await.expect(200);
    assert_eq!(on_hand(&chairs, &showroom).await, 0.0);
    assert_eq!(on_hand(&chairs, &staging).await, 4.0);
    assert_eq!(on_hand(&table, &warehouse).await, 1.0);
    assert_eq!(on_hand(&table, &staging).await, 0.0);
    assert_eq!(on_hand(fixture, &staging).await, 0.0);
}

#[actix_web::test]
async fn test_in_transit_qty_not_allocatable() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let Places {
        kramerville,
        bedford,
    } = places(&app, &owner).await;
    let chairs = receive(&app, &owner, "PCK-TRANSIT-CHAIR", 8, "Kramerville").await;
    let chairs = id_of(&chairs);
    let draft = json!({
        "from_location_id": kramerville,
        "to_location_id": bedford,
        "lines": [{"sku_id": chairs, "qty": 4}],
    });
    let draft = create(&owner, "transfers", draft).await;
    let dispatch = format!("/api/v1/transfers/{draft}/dispatch");
    post_empty(&owner, &dispatch).await.expect(200);
    let parent = priced_sku(&owner, "PCK-TRANSIT-SET", "2000.00").await;
    put_bom(&owner, id_of(&parent), &[(chairs, 8)]).await;
    let line = preview_line(&owner, id_of(&parent)).await;
    assert_eq!(line["qty_allocated"], 4);
    assert_eq!(line["qty_short"], 4);
}

#[actix_web::test]
async fn test_third_location_is_just_another_row() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let place = json!({"name": "Sandton", "type": "warehouse"});
    let sandton = create(&owner, "locations", place).await;
    let chairs = opening_sku(&owner, "PCK-THIRD-CHAIR", &sandton, 4, "100.00", None).await;
    let parent = priced_sku(&owner, "PCK-THIRD-SET", "2000.00").await;
    put_bom(&owner, id_of(&parent), &[(id_of(&chairs), 4)]).await;
    let line = preview_line(&owner, id_of(&parent)).await;
    let taken = positive(&line);
    assert_eq!(taken.len(), 1, "{line}");
    assert_eq!(taken[0]["location_id"], sandton.as_str());
    assert_eq!(taken[0]["qty"], 4);
}

#[actix_web::test]
async fn test_does_not_patch_invoice_description() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let Places {
        kramerville,
        bedford,
    } = places(&app, &owner).await;
    let kit = stocked_kit(&owner, "PCK-DESC", (&kramerville, 1), (&kramerville, 4)).await;
    let pick = pick_one(&owner, &kit.parent).await;
    confirm(&owner, id_of(&pick), json!({})).await.expect(200);
    let till = till(&app).await;
    let mut checkout = cash_sale(&bedford, &[(&kit.parent, 1)]);
    checkout["pick_id"] = pick["id"].clone();
    let sale = till.post(SALES, checkout).await.expect(201);
    let invoice = format!("/api/v1/invoices/{}", text(&sale["invoice_id"]));
    let invoice = owner.get(&invoice).await.expect(200);
    let line = &invoice["lines"][0];
    assert_eq!(line["sku_id"], kit.parent.as_str());
    assert_eq!(line["description"], "PCK-DESC-SET");
    let sheet = owner.get(&format!("{PICKS}/{}/pdf", id_of(&pick))).await;
    assert_eq!(sheet.status(), 200);
    pdf::assert_openable(sheet.bytes());
    let printed = pdf::text(sheet.bytes());
    for wanted in ["Firstout", text(&pick["number"]), "Set completeness"] {
        assert!(printed.contains(wanted), "no {wanted} in {printed}");
    }
}

#[actix_web::test]
async fn test_non_kit_sales_order_pick_confirms() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (order, sku_id) = fully_held_order(&app, &owner, "PCK-SOFA", None).await;
    let order = format!("/api/v1/orders/{}", id_of(&order));
    let order = owner.get(&order).await.expect(200);
    let source = json!({"sales_order_line_id": order["lines"][0]["id"]});
    let pick = owner.post(PICKS, source).await.expect(201);
    assert_eq!(pick["source_type"], "sales_order");
    assert_eq!(pick.get("kit_sku_id"), Some(&Value::Null));
    assert_eq!(list(&pick["lines"]).len(), 1);
    assert_eq!(pick["lines"][0]["sku_id"], sku_id.as_str());
    let agreed = json!({"confirm_split": true});
    confirm(&owner, id_of(&pick), agreed).await.expect(200);
    let completed = complete(&owner, id_of(&pick), json!({})).await.expect(200);
    assert_eq!(completed["status"], "staged");
}

#[actix_web::test]
async fn test_kit_sales_order_pick_explodes() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let kramerville = app.location_id(&owner, "Kramerville").await;
    let kit = stocked_kit(&owner, "PCK-SOKIT", (&kramerville, 1), (&kramerville, 4)).await;
    let lines = json!([{"sku_id": kit.parent, "qty": 1}]);
    let terms = json!({"location_id": kramerville, "hold_stock": false});
    let order = accepted_order(&owner, "Kit SO Pick", lines, terms).await;
    let source = json!({"sales_order_line_id": order["lines"][0]["id"]});
    let pick = owner.post(PICKS, source).await.expect(201);
    assert_eq!(pick["kit_sku_id"], kit.parent.as_str());
    row(&pick["lines"], "sku_id", &kit.table);
    row(&pick["lines"], "sku_id", &kit.chairs);
    let agreed = json!({"confirm_split": true});
    confirm(&owner, id_of(&pick), agreed).await.expect(200);
}

#[actix_web::test]
async fn test_pick_list_reads_stock_once_and_matches_each_pick() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let kramerville = app.location_id(&owner, "Kramerville").await;
    let kit = stocked_kit(&owner, "PCK-LIST", (&kramerville, 1), (&kramerville, 4)).await;
    let listed = async || {
        app.take_statements();
        let picks = owner.get(PICKS).await.expect(200);
        (picks, app.take_statements())
    };

    pick_one(&owner, &kit.parent).await;
    let (_, with_one) = listed().await;
    assert!(!with_one.is_empty());
    for _ in 0..3 {
        pick_one(&owner, &kit.parent).await;
    }
    let (picks, with_four) = listed().await;
    let picks = list(&picks);
    assert_eq!(picks.len(), 4);
    assert!(picks.iter().all(|pick| list(&pick["lines"]).len() == 2));
    // Stock is read once for the whole list, never per pick or per line.
    assert_eq!(with_four.len(), with_one.len(), "{with_four:#?}");
    // The batched list equals the single-pick path, which reads stock per pick.
    for pick in picks {
        assert_eq!(get_pick(&owner, id_of(pick)).await, *pick);
    }
}
