//! A kit remains one invoice line while its component stock changes hands.

use std::collections::BTreeMap;

use rust_decimal::Decimal;
use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{
        customers::retail_customer,
        laybys::layby_payload,
        ledger::{account_balance, d, decimal},
        skus::{Kit, put_bom, stocked_kit},
        stock::on_hand_or_zero,
    },
    row,
};

const KINDS: [&str; 2] = ["layby", "order"];

fn id(record: &Value) -> &str {
    record["id"].as_str().unwrap()
}

/// A sale of one kit, paid in full as a deposit.
struct Sale {
    kind: &'static str,
    path: String,
    body: Value,
}

impl Sale {
    /// Issues the invoice: completes the layby or invoices the order.
    async fn issue(&self, client: &Client) -> crate::support::Response {
        let action = if self.kind == "layby" {
            "complete"
        } else {
            "invoice"
        };
        self.act(client, action).await
    }

    async fn act(&self, client: &Client, action: &str) -> crate::support::Response {
        client
            .post(&format!("{}/{action}", self.path), Value::Null)
            .await
    }

    fn issued_status(&self) -> &'static str {
        if self.kind == "layby" {
            "completed"
        } else {
            "invoiced"
        }
    }
}

async fn open_sale(
    client: &Client,
    kind: &'static str,
    parent: &str,
    location: &str,
    held: bool,
) -> Sale {
    let customer = retail_customer(client, "Synthetic kit buyer").await;
    if kind == "layby" {
        let mut payload = layby_payload(&customer, location, parent, "5750.00");
        payload["hold_stock"] = json!(held);
        let body = client.post("/api/v1/laybys", payload).await.expect(201);
        assert_eq!(body["status"], "ready");
        let path = format!("/api/v1/laybys/{}", id(&body));
        return Sale { kind, path, body };
    }
    let quote = client
        .post(
            "/api/v1/quotes",
            json!({"customer_id": customer, "lines": [{"sku_id": parent, "qty": 1}]}),
        )
        .await
        .expect(201);
    let body = client
        .post(
            &format!("/api/v1/quotes/{}/accept", id(&quote)),
            json!({
                "location_id": location,
                "hold_stock": held,
                "deposit": {"amount": "5750.00", "tender": "eft"},
            }),
        )
        .await
        .expect(200);
    let path = format!("/api/v1/orders/{}", id(&body));
    Sale { kind, path, body }
}

/// On hand of the kit itself, its table and its chairs.
async fn on_hand(client: &Client, kit: &Kit, location: &str) -> [f64; 3] {
    [
        on_hand_or_zero(client, &kit.parent, location).await,
        on_hand_or_zero(client, &kit.table, location).await,
        on_hand_or_zero(client, &kit.chairs, location).await,
    ]
}

const NOTHING: [f64; 3] = [0.0; 3];

/// Changes the recipe after the sale: two chairs and no table.
async fn change_recipe(client: &Client, kit: &Kit) {
    put_bom(client, &kit.parent, &[(&kit.chairs, 2)]).await;
}

/// The invoice's only line as it is stored.
fn stored_line(app: &TestApp, invoice_id: &Value) -> Value {
    app.rows(
        "SELECT sku_id, kit_fulfillment FROM invoice_lines WHERE invoice_id = $1::uuid",
        &[invoice_id.as_str().unwrap()],
    )
    .remove(0)
}

/// SKU to quantity, location and one money field.
fn components(snapshot: &Value, money: &str) -> BTreeMap<String, (i64, String, Decimal)> {
    let text = |value: &Value| value.as_str().unwrap().to_owned();
    snapshot["components"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            let quantity = item["qty"].as_i64().unwrap();
            let place = text(&item["location_id"]);
            (
                text(&item["sku_id"]),
                (quantity, place, decimal(&item[money])),
            )
        })
        .collect()
}

/// SKU to a whole quantity.
fn quantities(lines: &Value, field: &str) -> BTreeMap<String, i64> {
    lines
        .as_array()
        .unwrap()
        .iter()
        .map(|line| {
            (
                line["sku_id"].as_str().unwrap().to_owned(),
                line[field].as_i64().unwrap(),
            )
        })
        .collect()
}

fn one_table_four_chairs(kit: &Kit) -> BTreeMap<String, i64> {
    BTreeMap::from([(kit.table.clone(), 1), (kit.chairs.clone(), 4)])
}

#[actix_web::test]
async fn test_kit_sale_issues_component_stock_and_preserves_cost() {
    for (kind, held) in [
        ("layby", false),
        ("layby", true),
        ("order", false),
        ("order", true),
    ] {
        let case = format!("{kind}, held: {held}");
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let showroom = if kind == "layby" {
            "Bedfordview"
        } else {
            "Kramerville"
        };
        let location = app.location_id(&owner, showroom).await;
        let kit = stocked_kit(&owner, "KIT-SALE", (&location, 1), (&location, 4)).await;
        let deposits_before = account_balance(&owner, "2300").await;
        let inventory_before = account_balance(&owner, "1300").await;

        let sale = open_sale(&owner, kind, &kit.parent, &location, held).await;
        assert_eq!(sale.body["hold_stock"], held, "{case}");
        let expected = if held { NOTHING } else { [0.0, 1.0, 4.0] };
        assert_eq!(on_hand(&owner, &kit, &location).await, expected, "{case}");
        assert_eq!(
            account_balance(&owner, "1300").await,
            inventory_before,
            "{case}"
        );
        if held {
            // The saved hold describes what left the shelf even if the shop later changes the kit.
            change_recipe(&owner, &kit).await;
        }

        let issued = sale.issue(&owner).await.expect(200);
        assert_eq!(issued["status"], sale.issued_status(), "{case}");
        let invoice_id = &issued["invoice_id"];
        let invoice = owner
            .get(&format!(
                "/api/v1/invoices/{}",
                invoice_id.as_str().unwrap()
            ))
            .await
            .expect(200);
        let invoiced: Vec<&Value> = invoice["lines"]
            .as_array()
            .unwrap()
            .iter()
            .map(|line| &line["sku_id"])
            .collect();
        assert_eq!(invoiced, [kit.parent.as_str()], "{case}");
        assert_eq!(decimal(&invoice["amount_paid"]), d("5750.00"), "{case}");
        assert_eq!(on_hand(&owner, &kit, &location).await, NOTHING, "{case}");
        assert_eq!(
            account_balance(&owner, "2300").await,
            deposits_before,
            "{case}"
        );
        assert_eq!(
            inventory_before - account_balance(&owner, "1300").await,
            d("1200"),
            "{case}"
        );

        let snapshot = &stored_line(&app, invoice_id)["kit_fulfillment"];
        // Present and null, not left out.
        assert_eq!(snapshot.get("pick_id"), Some(&Value::Null), "{case}");
        assert_eq!(snapshot["cogs_account_code"], "5000", "{case}");
        assert_eq!(
            components(snapshot, "unit_cost_zar"),
            BTreeMap::from([
                (kit.table.clone(), (1, location.clone(), d("800"))),
                (kit.chairs.clone(), (4, location.clone(), d("100"))),
            ]),
            "{case}"
        );
    }
}

#[actix_web::test]
async fn test_cancelling_a_held_kit_restores_the_original_recipe() {
    for kind in KINDS {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let location = app.location_id(&owner, "Bedfordview").await;
        let kit = stocked_kit(&owner, "KIT-CANCEL", (&location, 1), (&location, 4)).await;
        let deposits_before = account_balance(&owner, "2300").await;
        let sale = open_sale(&owner, kind, &kit.parent, &location, true).await;
        assert_eq!(on_hand(&owner, &kit, &location).await, NOTHING, "{kind}");
        change_recipe(&owner, &kit).await;

        let cancelled = sale.act(&owner, "cancel").await.expect(200);
        assert_eq!(cancelled["status"], "cancelled", "{kind}");
        assert_eq!(
            on_hand(&owner, &kit, &location).await,
            [0.0, 1.0, 4.0],
            "{kind}"
        );
        assert_eq!(
            account_balance(&owner, "2300").await,
            deposits_before,
            "{kind}"
        );
    }
}

#[actix_web::test]
async fn test_short_kit_issue_preserves_remaining_stock_and_deposit() {
    for kind in KINDS {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let location = app.location_id(&owner, "Bedfordview").await;
        let kit = stocked_kit(&owner, "KIT-SHORT", (&location, 1), (&location, 3)).await;
        let sale = open_sale(&owner, kind, &kit.parent, &location, kind == "order").await;
        if kind == "order" {
            assert_eq!(sale.body["awaiting_stock"], true);
            assert_eq!(sale.body["hold_stock"], false);
        }
        let deposits_before = account_balance(&owner, "2300").await;
        let refused = sale.issue(&owner).await;
        refused.expect(409);
        assert!(
            refused.detail().contains("Insufficient on-hand quantity"),
            "{kind}: {}",
            refused.detail()
        );
        assert_eq!(
            on_hand(&owner, &kit, &location).await,
            [0.0, 1.0, 3.0],
            "{kind}"
        );
        let pending = owner.get(&sale.path).await.expect(200);
        assert_eq!(pending["status"], sale.body["status"], "{kind}");
        assert_eq!(pending.get("invoice_id"), Some(&Value::Null), "{kind}");
        assert_eq!(
            account_balance(&owner, "2300").await,
            deposits_before,
            "{kind}"
        );
    }
}

#[actix_web::test]
async fn test_sales_order_pick_stages_existing_kit_withdrawal() {
    for held in [true, false] {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let showroom = app.location_id(&owner, "Bedfordview").await;
        let warehouse = app.location_id(&owner, "Kramerville").await;
        let kit = stocked_kit(&owner, "KIT-PICK-HOLD", (&showroom, 1), (&showroom, 4)).await;
        let sale = open_sale(&owner, "order", &kit.parent, &showroom, held).await;
        if held {
            change_recipe(&owner, &kit).await;
        }

        let pick = owner
            .post(
                "/api/v1/picks",
                json!({"sales_order_line_id": sale.body["lines"][0]["id"]}),
            )
            .await
            .expect(201);
        assert_eq!(pick["kit_sku_id"], kit.parent.as_str(), "held: {held}");
        assert_eq!(
            quantities(&pick["lines"], "qty_allocated"),
            one_table_four_chairs(&kit),
            "held: {held}"
        );
        if !held {
            sale.issue(&owner).await.expect(200);
            change_recipe(&owner, &kit).await;
        }
        let pick_path = format!("/api/v1/picks/{}", id(&pick));
        owner
            .post(&format!("{pick_path}/confirm"), json!({}))
            .await
            .expect(200);

        let completed = owner
            .post(
                &format!("{pick_path}/complete"),
                json!({"staging_location_id": warehouse}),
            )
            .await
            .expect(200);
        assert_eq!(completed["status"], "staged", "held: {held}");
        assert_eq!(
            completed["staging_location_id"],
            showroom.as_str(),
            "held: {held}"
        );
        for place in [&showroom, &warehouse] {
            assert_eq!(on_hand(&owner, &kit, place).await, NOTHING, "held: {held}");
        }
    }
}

/// A confirmed pick for the sale.
async fn document_pick(client: &Client, sale: &Sale) -> Value {
    let body = if sale.kind == "layby" {
        json!({"layby_id": sale.body["id"]})
    } else {
        json!({"sales_order_line_id": sale.body["lines"][0]["id"]})
    };
    let pick = client.post("/api/v1/picks", body).await.expect(201);
    client
        .post(
            &format!("/api/v1/picks/{}/confirm", id(&pick)),
            json!({"confirm_split": true}),
        )
        .await
        .expect(200)
}

#[actix_web::test]
async fn test_unheld_kit_uses_its_pick() {
    for (kind, split) in [
        ("layby", false),
        ("layby", true),
        ("order", false),
        ("order", true),
    ] {
        let case = format!("{kind}, split: {split}");
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let showroom = app.location_id(&owner, "Bedfordview").await;
        let warehouse = app.location_id(&owner, "Kramerville").await;
        let chairs_at = if split { &showroom } else { &warehouse };
        let kit = stocked_kit(&owner, "DOCUMENT-PICK", (&warehouse, 1), (chairs_at, 4)).await;
        let sale = open_sale(&owner, kind, &kit.parent, &showroom, false).await;
        let pick = document_pick(&owner, &sale).await;
        let pick_path = format!("/api/v1/picks/{}", id(&pick));
        if split {
            sale.issue(&owner).await.expect(409);
            let staged = owner
                .post(
                    &format!("{pick_path}/complete"),
                    json!({"staging_location_id": warehouse}),
                )
                .await
                .expect(200);
            assert_eq!(staged["status"], "picking", "{case}");
            // Still in transit.
            sale.issue(&owner).await.expect(409);

            let transfers = owner.get("/api/v1/transfers").await.json();
            let transfer = row(&transfers, "pick_id", id(&pick));
            let received: Vec<Value> = transfer["lines"]
                .as_array()
                .unwrap()
                .iter()
                .map(|line| json!({"line_id": line["id"], "qty_received": line["qty_dispatched"]}))
                .collect();
            owner
                .post(
                    &format!("/api/v1/transfers/{}/receive", id(transfer)),
                    json!({"lines": received}),
                )
                .await
                .expect(200);
            let staged = owner.get(&pick_path).await.json();
            assert_eq!(staged["status"], "staged", "{case}");
        }

        let result = sale.issue(&owner).await.expect(200);
        assert_eq!(result["status"], sale.issued_status(), "{case}");
        let linked = owner.get(&pick_path).await.json();
        assert_eq!(linked["invoice_id"], result["invoice_id"], "{case}");
        for place in [&showroom, &warehouse] {
            assert_eq!(on_hand(&owner, &kit, place).await, NOTHING, "{case}");
        }
        let line = stored_line(&app, &result["invoice_id"]);
        assert_eq!(line["sku_id"], kit.parent.as_str(), "{case}");
        let fulfilment = &line["kit_fulfillment"];
        assert_eq!(fulfilment["pick_id"], pick["id"], "{case}");
        assert_eq!(
            components(fulfilment, "total_zar"),
            BTreeMap::from([
                (kit.table.clone(), (1, warehouse.clone(), d("800"))),
                (kit.chairs.clone(), (4, warehouse.clone(), d("400"))),
            ]),
            "{case}"
        );
    }
}

#[actix_web::test]
async fn test_sold_document_pick_can_only_stage_at_its_withdrawal_location() {
    for kind in KINDS {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let showroom = app.location_id(&owner, "Bedfordview").await;
        let warehouse = app.location_id(&owner, "Kramerville").await;
        let kit = stocked_kit(&owner, "SOLD-PICK", (&showroom, 2), (&showroom, 8)).await;
        let sale = open_sale(&owner, kind, &kit.parent, &showroom, false).await;
        let pick = document_pick(&owner, &sale).await;
        let issued = sale.issue(&owner).await.expect(200);
        let left = [0.0, 1.0, 4.0];
        assert_eq!(on_hand(&owner, &kit, &showroom).await, left, "{kind}");
        let inventory_after_sale = account_balance(&owner, "1300").await;
        let complete = format!("/api/v1/picks/{}/complete", id(&pick));

        let elsewhere = owner
            .post(&complete, json!({"staging_location_id": warehouse}))
            .await
            .expect(409);
        assert_eq!(
            elsewhere["detail"], "Use the location where this kit was sold",
            "{kind}"
        );
        let deliveries = owner.get("/api/v1/deliveries").await.json();
        assert_eq!(deliveries["items"], json!([]), "{kind}");
        assert_eq!(on_hand(&owner, &kit, &showroom).await, left, "{kind}");

        let completed = owner.post(&complete, json!({})).await.expect(200);
        assert_eq!(completed["status"], "staged", "{kind}");
        assert_eq!(
            completed["staging_location_id"],
            showroom.as_str(),
            "{kind}"
        );
        assert_eq!(completed["invoice_id"], issued["invoice_id"], "{kind}");
        let transfers = owner.get("/api/v1/transfers").await.json();
        assert!(
            transfers
                .as_array()
                .unwrap()
                .iter()
                .all(|row| row["pick_id"] != pick["id"]),
            "{kind}"
        );
        assert_eq!(on_hand(&owner, &kit, &showroom).await, left, "{kind}");
        assert_eq!(on_hand(&owner, &kit, &warehouse).await, NOTHING, "{kind}");
        assert_eq!(
            account_balance(&owner, "1300").await,
            inventory_after_sale,
            "{kind}"
        );

        let deliveries = owner.get("/api/v1/deliveries").await.json();
        let rows = deliveries["items"].as_array().unwrap();
        assert_eq!(rows.len(), 1, "{kind}");
        let delivery = owner
            .get(&format!("/api/v1/deliveries/{}", id(&rows[0])))
            .await
            .expect(200);
        let source = if kind == "layby" {
            "layby"
        } else {
            "sales_order"
        };
        assert_eq!(delivery["source_type"], source);
        assert_eq!(delivery[format!("{source}_id")], sale.body["id"]);
        assert_eq!(delivery["location_id"], showroom.as_str(), "{kind}");
        assert_eq!(
            quantities(&delivery["lines"], "qty"),
            one_table_four_chairs(&kit),
            "{kind}"
        );
    }
}
