//! Transfers in two steps: dispatch takes stock from the source, receipt adds it.

use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{
        ledger::{id_of, list, post_empty},
        purchasing::receive,
        stock::on_hand_or_zero,
    },
    pdf, row,
};

/// Stock at Kramerville and a draft transfer of some of it to Bedfordview, made by the
/// warehouse, who may not see costs.
struct Draft {
    warehouse: Client,
    sku_id: String,
    kramerville: String,
    bedfordview: String,
    path: String,
}

impl Draft {
    async fn new(app: &TestApp, owner: &Client, our_ref: &str, stock: i64, quantity: i64) -> Self {
        let sku = receive(app, owner, our_ref, stock, "Kramerville").await;
        let sku_id = id_of(&sku).to_owned();
        let kramerville = app.location_id(owner, "Kramerville").await;
        let bedfordview = app.location_id(owner, "Bedfordview").await;
        let warehouse = app.staff("warehouse-po@example.com", "warehouse").await;
        let payload = json!({
            "from_location_id": kramerville,
            "to_location_id": bedfordview,
            "lines": [{"sku_id": sku_id, "qty": quantity}],
        });
        let draft = warehouse
            .post("/api/v1/transfers", payload)
            .await
            .expect(201);
        Self {
            path: format!("/api/v1/transfers/{}", id_of(&draft)),
            warehouse,
            sku_id,
            kramerville,
            bedfordview,
        }
    }

    fn id(&self) -> &str {
        self.path.rsplit('/').next().unwrap()
    }

    async fn dispatch(&self, status: u16) -> Value {
        post_empty(&self.warehouse, &format!("{}/dispatch", self.path))
            .await
            .expect(status)
    }

    /// Receives the only line in full.
    async fn receive(&self, client: &Client, dispatched: &Value) -> Value {
        let line = &dispatched["lines"][0];
        let body =
            json!({"lines": [{"line_id": line["id"], "qty_received": line["qty_dispatched"]}]});
        client
            .post(&format!("{}/receive", self.path), body)
            .await
            .expect(200)
    }

    /// On hand at Kramerville and Bedfordview. The SKU must be in the inventory list.
    async fn on_hand(&self, owner: &Client) -> [f64; 2] {
        let inventory = owner.get("/api/v1/inventory").await.expect(200);
        row(&inventory, "sku_id", &self.sku_id);
        [
            on_hand_or_zero(owner, &self.sku_id, &self.kramerville).await,
            on_hand_or_zero(owner, &self.sku_id, &self.bedfordview).await,
        ]
    }
}

/// Every line cost of some transfers.
fn costs(transfers: &[Value]) -> Vec<&Value> {
    let lines = transfers
        .iter()
        .flat_map(|transfer| list(&transfer["lines"]));
    lines
        .map(|line| line.get("unit_cost_zar").expect("unit_cost_zar is present"))
        .collect()
}

#[actix_web::test]
async fn test_dispatch_decrements_source_only_and_pdf_ok() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let draft = Draft::new(&app, &owner, "XFER-DISP", 2, 1).await;

    assert_eq!(draft.dispatch(200).await["status"], "in_transit");
    assert_eq!(draft.on_hand(&owner).await, [1.0, 0.0]);

    let note = draft.warehouse.get(&format!("{}/pdf", draft.path)).await;
    assert_eq!(note.status(), 200);
    let content_type = note.header("content-type").unwrap();
    assert!(
        content_type.starts_with("application/pdf"),
        "{content_type}"
    );
    pdf::assert_openable(note.bytes());
    let text = pdf::text(note.bytes());
    assert!(text.contains("Firstout"), "{text}");
    assert!(text.contains("TRF-"), "{text}");
}

#[actix_web::test]
async fn test_transfer_line_cost_needs_stock_cost_view() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let draft = Draft::new(&app, &owner, "XFER-COST", 2, 1).await;

    // Warehouse has no stock.cost.view: every transfer response hides line cost.
    let dispatched = draft.dispatch(200).await;
    let listed = draft.warehouse.get("/api/v1/transfers").await.expect(200);
    let fetched = draft.warehouse.get(&draft.path).await.expect(200);
    let received = draft.receive(&draft.warehouse, &dispatched).await;
    let listed = row(&listed, "id", draft.id()).clone();
    let hidden = [dispatched, listed, fetched, received];
    assert_eq!(costs(&hidden), [&Value::Null; 4]);

    // The owner still sees the dispatch cost on the same transfer.
    let listed = owner.get("/api/v1/transfers").await.expect(200);
    let fetched = owner.get(&draft.path).await.expect(200);
    let shown = [row(&listed, "id", draft.id()).clone(), fetched];
    let costs = costs(&shown);
    assert!(costs[0].as_str().unwrap().parse::<f64>().unwrap() > 0.0);
    assert_eq!(costs, [costs[0]; 2]);
}

#[actix_web::test]
async fn test_receive_increments_dest_and_pdf_shows_receiver() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let draft = Draft::new(&app, &owner, "XFER-RECV", 2, 1).await;
    let dispatched = draft.dispatch(200).await;

    let received = draft.receive(&owner, &dispatched).await;
    assert_eq!(received["status"], "received");
    let receiver = received["received_display_name"].as_str().unwrap();
    assert!(!receiver.is_empty());
    assert_eq!(draft.on_hand(&owner).await, [1.0, 1.0]);

    let note = owner.get(&format!("{}/pdf", draft.path)).await;
    assert_eq!(note.status(), 200);
    let text = pdf::text(note.bytes());
    assert!(text.contains(receiver), "{text}");
    assert!(text.contains("Qty received:"), "{text}");
}

#[actix_web::test]
async fn test_over_qty_dispatch_returns_409() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let draft = Draft::new(&app, &owner, "XFER-OVER", 1, 5).await;
    draft.dispatch(409).await;
    assert_eq!(draft.on_hand(&owner).await, [1.0, 0.0]);
}

#[actix_web::test]
async fn test_stocktake_lock_blocks_dispatch() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let draft = Draft::new(&app, &owner, "XFER-LOCK", 2, 1).await;
    let count = json!({"location_id": draft.kramerville});
    owner.post("/api/v1/stocktakes", count).await.expect(201);

    let refused = draft.dispatch(409).await;
    assert_eq!(refused["detail"], "Location is locked for stocktake");
    assert_eq!(draft.on_hand(&owner).await, [2.0, 0.0]);
}
