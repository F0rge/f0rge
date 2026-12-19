//! Picks, transfers, deliveries and returns, as Python's fulfilment tests set them up.

use serde_json::{Value, json};

use super::{
    customers::retail_customer,
    laybys::layby_payload,
    ledger::{id_of, list, post_empty},
    purchasing::receive,
    rows::create,
    skus::{Kit, set_retail_price},
    stock::{on_hand_or_zero, stocked_at_bedfordview},
};
use crate::support::{Client, TestApp};

/// One unit sold for cash at Bedfordview out of two, by a till colleague.
pub struct TillSale {
    pub sku_id: String,
    pub location_id: String,
    pub invoice_id: String,
    pub body: Value,
}

impl TillSale {
    /// The ID of the invoice's only line.
    pub fn line_id(&self) -> &str {
        id_of(&self.body["lines"][0])
    }
}

/// Python's `_paid_till_sale` and `_till_sale`.
pub async fn paid_till_sale(app: &TestApp, owner: &Client, our_ref: &str) -> TillSale {
    let (sku_id, location_id) = stocked_at_bedfordview(app, owner, our_ref, 2).await;
    let till = app.staff("till-po@example.com", "till").await;
    let sale = json!({
        "location_id": location_id,
        "lines": [{"sku_id": sku_id, "qty": 1}],
        "tender": "cash",
    });
    let body = till.post("/api/v1/till/sales", sale).await.expect(201);
    TillSale {
        sku_id,
        location_id,
        invoice_id: body["invoice_id"].as_str().unwrap().to_owned(),
        body,
    }
}

/// Python's `_delivery_payload_invoice`.
pub fn invoice_delivery(invoice_id: &str, location_id: &str) -> Value {
    json!({"source_type": "invoice", "invoice_id": invoice_id, "location_id": location_id})
}

/// Python's `_return_payload`: one damaged unit of one invoice line.
pub fn return_payload(
    invoice_id: &str,
    location_id: &str,
    invoice_line_id: &str,
    disposition: &str,
) -> Value {
    json!({
        "invoice_id": invoice_id,
        "location_id": location_id,
        "reason": "damaged",
        "disposition": disposition,
        "lines": [{"invoice_line_id": invoice_line_id, "qty": 1}],
    })
}

/// Every unit of an order's SKU received at Kramerville and held for it: one in, one held.
/// Python's `_open_held_order(qty=1, hold_qty=1)`; `orders::open_held_order` leaves one
/// free, which a pick could take instead of the held one. Returns the order and the SKU's ID.
pub async fn fully_held_order(
    app: &TestApp,
    owner: &Client,
    our_ref: &str,
    deposit: Option<&str>,
) -> (Value, String) {
    let sku = receive(app, owner, our_ref, 1, "Kramerville").await;
    let sku_id = id_of(&sku).to_owned();
    set_retail_price(owner, &sku_id, "1000.00").await;
    let mut terms = json!({
        "location_id": app.location_id(owner, "Kramerville").await,
        "hold_stock": true,
    });
    if let Some(amount) = deposit {
        terms["deposit"] = json!({"amount": amount, "tender": "eft"});
    }
    let buyer = format!("SO {our_ref}");
    let lines = json!([{"sku_id": sku_id, "qty": 1}]);
    (accepted_order(owner, &buyer, lines, terms).await, sku_id)
}

/// A quote for a new retail customer, accepted on these terms. Returns the sales order.
pub async fn accepted_order(client: &Client, buyer: &str, lines: Value, terms: Value) -> Value {
    let customer_id = retail_customer(client, buyer).await;
    let quote = json!({"customer_id": customer_id, "lines": lines});
    let quote = create(client, "quotes", quote).await;
    client
        .post(&format!("/api/v1/quotes/{quote}/accept"), terms)
        .await
        .expect(200)
}

/// One kit sold from a showroom, paid in full as a deposit, its stock not held: Python's
/// `_open_sale(held=False)`.
pub struct KitSale {
    pub body: Value,
    /// Issues the invoice: completes the layby or invoices the order.
    pub issue: String,
    /// What a pick for it is created from.
    pick_source: Value,
}

/// `kind` is `layby` or `order`.
pub async fn unheld_kit_sale(
    client: &Client,
    kind: &str,
    kit_id: &str,
    location_id: &str,
) -> KitSale {
    let buyer = "Synthetic kit buyer";
    if kind == "layby" {
        let customer = retail_customer(client, buyer).await;
        let mut payload = layby_payload(&customer, location_id, kit_id, "5750.00");
        payload["hold_stock"] = json!(false);
        let body = client.post("/api/v1/laybys", payload).await.expect(201);
        assert_eq!(body["status"], "ready");
        return KitSale {
            issue: format!("/api/v1/laybys/{}/complete", id_of(&body)),
            pick_source: json!({"layby_id": body["id"]}),
            body,
        };
    }
    let terms = json!({
        "location_id": location_id,
        "hold_stock": false,
        "deposit": {"amount": "5750.00", "tender": "eft"},
    });
    let lines = json!([{"sku_id": kit_id, "qty": 1}]);
    let body = accepted_order(client, buyer, lines, terms).await;
    KitSale {
        issue: format!("/api/v1/orders/{}/invoice", id_of(&body)),
        pick_source: json!({"sales_order_line_id": body["lines"][0]["id"]}),
        body,
    }
}

/// A confirmed pick for the sale. Python's `_document_pick`.
pub async fn confirmed_kit_pick(client: &Client, sale: &KitSale) -> Value {
    let source = sale.pick_source.clone();
    let pick = create(client, "picks", source).await;
    let split = json!({"confirm_split": true});
    client
        .post(&format!("/api/v1/picks/{pick}/confirm"), split)
        .await
        .expect(200)
}

/// On hand of the kit itself, its table and its chairs. Python's `_balances`.
pub async fn kit_on_hand(client: &Client, kit: &Kit, location_id: &str) -> [f64; 3] {
    [
        on_hand_or_zero(client, &kit.parent, location_id).await,
        on_hand_or_zero(client, &kit.table, location_id).await,
        on_hand_or_zero(client, &kit.chairs, location_id).await,
    ]
}

/// The transfers that stage a pick, as `GET /transfers` lists them.
pub async fn pick_transfers(client: &Client, pick_id: &str) -> Vec<Value> {
    let transfers = client.get("/api/v1/transfers").await.expect(200);
    let rows = list(&transfers).iter();
    rows.filter(|row| row["pick_id"] == pick_id)
        .cloned()
        .collect()
}

/// Receives everything a transfer dispatched. Returns the transfer.
pub async fn receive_transfer(client: &Client, transfer: &Value) -> Value {
    let lines: Vec<Value> = list(&transfer["lines"])
        .iter()
        .map(|line| json!({"line_id": line["id"], "qty_received": line["qty_dispatched"]}))
        .collect();
    let path = format!("/api/v1/transfers/{}/receive", id_of(transfer));
    client
        .post(&path, json!({"lines": lines}))
        .await
        .expect(200)
}

/// Adds stock with a completed opening adjustment.
pub async fn adjust_in(
    client: &Client,
    location_id: &str,
    sku_id: &str,
    quantity: i64,
    unit_cost_zar: &str,
) {
    let draft = json!({"location_id": location_id, "reason": "opening"});
    let adjustment = create(client, "adjustments", draft).await;
    let line = json!({"sku_id": sku_id, "qty_delta": quantity, "unit_cost_zar": unit_cost_zar});
    create(client, &format!("adjustments/{adjustment}/lines"), line).await;
    post_empty(
        client,
        &format!("/api/v1/adjustments/{adjustment}/complete"),
    )
    .await
    .expect(200);
}
