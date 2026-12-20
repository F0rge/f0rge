//! Returns of sold goods: back on the shelf or written off, always with a credit note.

use std::collections::BTreeMap;

use rust_decimal::Decimal;
use serde_json::{Value, json};

use crate::support::{
    Client, Response, TestApp,
    factories::{
        catalogue::ensure_category,
        customers::create_customer,
        fulfilment::{paid_till_sale, return_payload},
        invoices::create_invoice,
        ledger::{account_balances, id_of, list, post_empty},
        rows::create,
        skus::{opening_sku, priced_sku, put_bom, stocked_kit},
        stock::{on_hand, on_hand_or_zero},
        values::{dec, decimal, text},
    },
};

const RETURNS: &str = "/api/v1/returns";

async fn complete(client: &Client, return_id: &str) -> Response {
    post_empty(client, &format!("{RETURNS}/{return_id}/complete")).await
}

/// One sale of a kit for cash.
async fn sell(client: &Client, location_id: &str, sku_id: &str, quantity: i64) -> Value {
    let sale = json!({
        "location_id": location_id,
        "lines": [{"sku_id": sku_id, "qty": quantity}],
        "tender": "cash",
    });
    client.post("/api/v1/till/sales", sale).await.expect(201)
}

/// A return of the sale's first line.
fn return_of(sale: &Value, location_id: &str, disposition: &str) -> Value {
    let line = id_of(&sale["lines"][0]);
    return_payload(text(&sale["invoice_id"]), location_id, line, disposition)
}

#[actix_web::test]
async fn test_till_restock_return_restores_on_hand_and_creates_cn() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sale = paid_till_sale(&app, &owner, "RTN-RESTOCK").await;
    assert_eq!(on_hand(&owner, &sale.sku_id, &sale.location_id).await, 1.0);

    let payload = return_of(&sale.body, &sale.location_id, "restock");
    let created = owner.post(RETURNS, payload).await.expect(201);
    assert_eq!(created["status"], "draft");

    let completed = complete(&owner, id_of(&created)).await.expect(200);
    assert_eq!(completed["status"], "completed");
    assert_ne!(completed["credit_note_id"], Value::Null);
    assert_eq!(on_hand(&owner, &sale.sku_id, &sale.location_id).await, 2.0);

    let notes = owner.get("/api/v1/credit-notes").await.expect(200);
    let found = list(&notes["items"])
        .iter()
        .any(|note| note["id"] == completed["credit_note_id"]);
    assert!(found, "{notes}");
}

#[actix_web::test]
async fn test_legacy_kit_restock_fails_before_draft_and_can_be_written_off() {
    for linked_pick in [false, true] {
        println!("linked pick: {linked_pick}");
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let location = app.location_id(&owner, "Bedfordview").await;
        let stock_location = if linked_pick {
            app.location_id(&owner, "Kramerville").await
        } else {
            location.clone()
        };
        let stock = stock_location.as_str();
        let kit = stocked_kit(&owner, "RTN-LEGACY-KIT", (stock, 1), (stock, 4)).await;
        let mut checkout = json!({
            "location_id": location,
            "lines": [{"sku_id": kit.parent, "qty": 1}],
            "tender": "cash",
        });
        if linked_pick {
            let pick = create(&owner, "picks", json!({"sku_id": kit.parent, "qty": 1})).await;
            owner
                .post(&format!("/api/v1/picks/{pick}/confirm"), json!({}))
                .await
                .expect(200);
            checkout["pick_id"] = json!(pick);
        }
        let sale = owner.post("/api/v1/till/sales", checkout).await.expect(201);
        // A sale written before snapshot capture had the same invoice line with a NULL history.
        let changed = app.sql(
            "UPDATE invoice_lines SET kit_fulfillment = NULL
             WHERE id = $1::uuid AND kit_fulfillment IS NOT NULL",
            &[id_of(&sale["lines"][0])],
        );
        assert_eq!(changed, 1);
        if linked_pick {
            // A linked kit pick still identifies the historical kit after its recipe is removed.
            put_bom(&owner, &kit.parent, &[]).await;
        }

        let mut payload = return_of(&sale, &location, "restock");
        let refused = owner.post(RETURNS, payload.clone()).await.expect(400);
        assert_eq!(
            refused["detail"],
            "This kit's original stock movements are unavailable. Select Write off to credit it."
        );

        payload["disposition"] = json!("write_off");
        let created = create(&owner, "returns", payload).await;
        let completed = complete(&owner, &created).await.expect(200);
        assert!(!text(&completed["credit_note_id"]).is_empty());
        for item in [&kit.parent, &kit.table, &kit.chairs] {
            assert_eq!(on_hand_or_zero(&owner, item, &location).await, 0.0);
            assert_eq!(on_hand_or_zero(&owner, item, stock).await, 0.0);
        }
    }
}

#[actix_web::test]
async fn test_kit_restock_uses_sold_components_cost_and_cogs_after_catalogue_edit() {
    for (returned_kits, chairs_sold) in [(1, 8), (2, 8), (2, 1)] {
        println!("{returned_kits} kits returned, {chairs_sold} chairs sold");
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let showroom = app.location_id(&owner, "Bedfordview").await;
        let destination = app.location_id(&owner, "Kramerville").await;
        let kit = stocked_kit(
            &owner,
            "RTN-SNAPSHOT",
            (&showroom, 2),
            (&showroom, chairs_sold),
        )
        .await;
        if chairs_sold == 1 {
            let recipe = json!({"lines": [
                {"component_sku_id": kit.table, "qty": 1},
                {"component_sku_id": kit.chairs, "qty": "0.5"},
            ]});
            owner
                .put(&format!("/api/v1/skus/{}/bom", kit.parent), recipe)
                .await
                .expect(200);
        }
        let sale = sell(&owner, &showroom, &kit.parent, 2).await;
        let before = account_balances(&owner).await;
        assert_eq!(
            dec(&before["5000"]),
            Decimal::from(1600 + 100 * chairs_sold)
        );

        // Neither the parent recipe nor its posting category should decide what is returned.
        put_bom(&owner, &kit.parent, &[(&kit.chairs, 2)]).await;
        ensure_category(&app, "Seating");
        owner
            .patch(
                &format!("/api/v1/skus/{}", kit.parent),
                json!({"category": "Seating"}),
            )
            .await
            .expect(200);
        let mut payload = return_of(&sale, &destination, "restock");
        if chairs_sold == 1 {
            let refused = owner.post(RETURNS, payload.clone()).await;
            refused.expect(400);
            let detail = refused.detail();
            assert!(
                detail.contains("would return part of a component"),
                "{detail}"
            );
        }
        payload["lines"][0]["qty"] = json!(returned_kits);

        let created = create(&owner, "returns", payload.clone()).await;
        owner.post(RETURNS, payload).await.expect(409);
        let completed = complete(&owner, &created).await.expect(200);
        complete(&owner, &created).await.expect(409);

        let note = text(&completed["credit_note_id"]);
        let credit = owner
            .get(&format!("/api/v1/credit-notes/{note}"))
            .await
            .expect(200);
        assert_eq!(
            decimal(&credit["total_inc_vat"]),
            dec("5750.00") * Decimal::from(returned_kits)
        );

        let inventory = owner.get("/api/v1/inventory").await.expect(200);
        let mut at_destination = BTreeMap::new();
        for sku in list(&inventory) {
            for place in list(&sku["locations"]) {
                if place["location_id"] == destination.as_str() {
                    let stock = (
                        place["on_hand"].as_f64().unwrap(),
                        decimal(&place["unit_cost_zar"]),
                    );
                    at_destination.insert(text(&sku["sku_id"]), stock);
                }
            }
        }
        let returned_chairs = chairs_sold * returned_kits / 2;
        assert_eq!(
            at_destination[kit.table.as_str()],
            (returned_kits as f64, dec("800.00"))
        );
        assert_eq!(
            at_destination[kit.chairs.as_str()],
            (returned_chairs as f64, dec("100.00"))
        );
        assert!(!at_destination.contains_key(kit.parent.as_str()));
        let after = account_balances(&owner).await;
        let reversal = Decimal::from(800 * returned_kits + 100 * returned_chairs);
        assert_eq!(dec(&after["1300"]) - dec(&before["1300"]), reversal);
        assert_eq!(dec(&before["5000"]) - dec(&after["5000"]), reversal);
        assert_eq!(after["5010"], before["5010"]);
    }
}

#[actix_web::test]
async fn test_partial_kit_return_prorates_posted_cents() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location = app.location_id(&owner, "Bedfordview").await;
    let component = opening_sku(&owner, "RTN-PENNIES-PART", &location, 3, "0.0017", None).await;
    let component = id_of(&component);
    let kit = priced_sku(&owner, "RTN-PENNIES-KIT", "20.00").await;
    put_bom(&owner, id_of(&kit), &[(component, 1)]).await;
    let sale = sell(&owner, &location, id_of(&kit), 3).await;
    let before = account_balances(&owner).await;
    assert_eq!(before["5000"], "0.01");
    let mut payload = return_of(&sale, &location, "restock");
    payload["lines"][0]["qty"] = json!(2);

    let created = create(&owner, "returns", payload).await;
    complete(&owner, &created).await.expect(200);

    assert_eq!(on_hand_or_zero(&owner, component, &location).await, 2.0);
    let after = account_balances(&owner).await;
    // Two thirds of the posted cent rounds to one cent. Recomputing from raw cost gives zero.
    assert_eq!(after["5000"], "0.00");
    assert_eq!(dec(&after["1300"]) - dec(&before["1300"]), dec("0.01"));
}

#[actix_web::test]
async fn test_till_write_off_keeps_stock_decremented_but_creates_cn() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sale = paid_till_sale(&app, &owner, "RTN-WRITEOFF").await;
    assert_eq!(on_hand(&owner, &sale.sku_id, &sale.location_id).await, 1.0);

    let payload = return_of(&sale.body, &sale.location_id, "write_off");
    let created = create(&owner, "returns", payload).await;
    let completed = complete(&owner, &created).await.expect(200);
    assert_ne!(completed["credit_note_id"], Value::Null);
    assert_eq!(on_hand(&owner, &sale.sku_id, &sale.location_id).await, 1.0);
}

#[actix_web::test]
async fn test_second_return_for_same_invoice_conflicts() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sale = paid_till_sale(&app, &owner, "RTN-DUP").await;
    let payload = return_of(&sale.body, &sale.location_id, "write_off");

    owner.post(RETURNS, payload.clone()).await.expect(201);
    let second = owner.post(RETURNS, payload).await.expect(409);
    assert_eq!(second["detail"], "This invoice already has a return");
}

#[actix_web::test]
async fn test_return_after_full_credit_note_conflicts() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sale = paid_till_sale(&app, &owner, "RTN-CN").await;
    let invoice = json!({"invoice_id": sale.invoice_id});
    owner
        .post("/api/v1/credit-notes", invoice)
        .await
        .expect(201);

    let payload = return_of(&sale.body, &sale.location_id, "write_off");
    let refused = owner.post(RETURNS, payload).await.expect(409);
    assert_eq!(refused["detail"], "This invoice has already been credited");
}

#[actix_web::test]
async fn test_books_invoice_restock_rejected_write_off_allowed() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = create_customer(&owner, "Books Return Customer").await;
    let invoice = create_invoice(&owner, &customer, "2026-09-01", "500.00", "Consulting").await;
    let line = id_of(&invoice["lines"][0]);
    let bedford = app.location_id(&owner, "Bedfordview").await;

    let mut payload = return_payload(id_of(&invoice), &bedford, line, "restock");
    let refused = owner.post(RETURNS, payload.clone()).await.expect(400);
    assert_eq!(
        refused["detail"],
        "Restock is only available for till sales"
    );

    payload["disposition"] = json!("write_off");
    let created = create(&owner, "returns", payload).await;
    let completed = complete(&owner, &created).await.expect(200);
    assert_ne!(completed["credit_note_id"], Value::Null);
}

#[actix_web::test]
async fn test_restock_complete_blocked_during_stocktake() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sale = paid_till_sale(&app, &owner, "RTN-LOCK").await;
    let count = json!({"location_id": sale.location_id});
    owner.post("/api/v1/stocktakes", count).await.expect(201);

    let payload = return_of(&sale.body, &sale.location_id, "restock");
    let created = create(&owner, "returns", payload).await;
    let refused = complete(&owner, &created).await.expect(409);
    assert_eq!(refused["detail"], "Location is locked for stocktake");
}

#[actix_web::test]
async fn test_cancel_draft_allows_new_return() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sale = paid_till_sale(&app, &owner, "RTN-CANCEL").await;
    let payload = return_of(&sale.body, &sale.location_id, "write_off");

    let created = create(&owner, "returns", payload.clone()).await;
    let cancelled = post_empty(&owner, &format!("{RETURNS}/{created}/cancel"))
        .await
        .expect(200);
    assert_eq!(cancelled["status"], "cancelled");
    assert_eq!(cancelled.get("credit_note_id"), Some(&Value::Null));

    owner.post(RETURNS, payload).await.expect(201);
}

/// The sale's lines, last one first, as a write-off.
fn reversed_return(sale: &Value, location_id: &str) -> Value {
    let mut payload = return_of(sale, location_id, "write_off");
    payload["lines"] = list(&sale["lines"])
        .iter()
        .rev()
        .map(|line| json!({"invoice_line_id": line["id"], "qty": 1}))
        .collect();
    payload
}

fn returned_lines(body: &Value) -> Vec<&str> {
    let lines = list(&body["lines"]).iter();
    lines.map(|line| text(&line["invoice_line_id"])).collect()
}

/// PostgreSQL reorders a join once it has statistics, as every live database does. Only
/// tables with some rows in them show it, so this fills them first.
#[actix_web::test]
async fn test_return_lines_keep_the_order_entered_on_an_analysed_database() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location = app.location_id(&owner, "Bedfordview").await;
    let service = priced_sku(&owner, "RTN-ORDER", "100.00").await;
    app.sql(
        "UPDATE skus SET till_no_stock_required = true WHERE id = $1::uuid",
        &[id_of(&service)],
    );
    let mut sales = Vec::new();
    for size in [2, 30, 150] {
        let lines = vec![json!({"sku_id": service["id"], "qty": 1}); size];
        let sale = json!({"location_id": location, "lines": lines, "tender": "cash"});
        let sale = owner.post("/api/v1/till/sales", sale).await.expect(201);
        let draft = owner.post(RETURNS, reversed_return(&sale, &location)).await;
        let cancel = format!("{RETURNS}/{}/cancel", id_of(&draft.expect(201)));
        post_empty(&owner, &cancel).await.expect(200);
        sales.push(sale);
    }
    app.sql("ANALYZE", &[]);
    for sale in &sales {
        let entered: Vec<&str> = list(&sale["lines"]).iter().rev().map(id_of).collect();
        let created = owner.post(RETURNS, reversed_return(sale, &location)).await;
        let created = created.expect(201);
        assert_eq!(returned_lines(&created), entered);
        let path = format!("{RETURNS}/{}", id_of(&created));
        let read = owner.get(&path).await.expect(200);
        assert_eq!(returned_lines(&read), entered);
        let completed = complete(&owner, id_of(&created)).await.expect(200);
        assert_eq!(returned_lines(&completed), entered);
    }
}
