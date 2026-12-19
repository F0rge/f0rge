//! The till sells from any location through an invoice-linked pick.

use rust_decimal::Decimal;
use serde_json::{Value, json};

use crate::support::{
    Client, Response, TestApp,
    factories::{
        fulfilment::{pick_transfers, return_payload},
        ledger::{account_balances, id_of, list, post_empty},
        rows::create,
        skus::opening_sku,
        stock::on_hand_or_zero,
        till::{SALES, basket, fill_basket, line},
        transfers::complete_transfer,
        values::{dec, text},
    },
};

const RETURNS: &str = "/api/v1/returns";

/// A showroom with nothing on the shelf and a warehouse with all the stock.
struct Shop {
    app: TestApp,
    owner: Client,
    showroom: String,
    warehouse: String,
    sku_id: String,
}

impl Shop {
    /// `quantity` at the warehouse at R40, sold at R100.
    async fn new(our_ref: &str, quantity: i64) -> Self {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let showroom = app.location_id(&owner, "Bedfordview").await;
        let warehouse = app.location_id(&owner, "Kramerville").await;
        let price = Some("100.00");
        let sku = opening_sku(&owner, our_ref, &warehouse, quantity, "40.00", price).await;
        Self {
            sku_id: id_of(&sku).to_owned(),
            app,
            owner,
            showroom,
            warehouse,
        }
    }

    async fn sandton(&self) -> String {
        let place = json!({"name": "Sandton", "type": "warehouse"});
        create(&self.owner, "locations", place).await
    }

    async fn move_stock(&self, to: &str, quantity: i64) {
        complete_transfer(&self.owner, &self.warehouse, to, &self.sku_id, quantity).await;
    }

    fn checkout(&self, quantity: i64) -> Value {
        json!({
            "location_id": self.showroom,
            "lines": [{"sku_id": self.sku_id, "qty": quantity}],
            "tender": "cash",
        })
    }

    /// Sells from the showroom's basket. Returns the sale.
    async fn sell(&self, quantity: i64) -> Value {
        let lines = [line(&self.sku_id, quantity, "0")];
        let open = basket(&self.owner, &self.showroom).await;
        let filled = fill_basket(&self.owner, &open, &lines, &[]).await;
        let mut checkout = self.checkout(quantity);
        checkout["basket_id"] = filled["id"].clone();
        checkout["basket_version"] = filled["version"].clone();
        self.owner.post(SALES, checkout).await.expect(201)
    }

    async fn on_hand(&self, location_id: &str) -> f64 {
        on_hand_or_zero(&self.owner, &self.sku_id, location_id).await
    }

    /// The balances of inventory and of cost of sales.
    async fn accounts(&self) -> (Decimal, Decimal) {
        let balances = account_balances(&self.owner).await;
        (dec(&balances["1300"]), dec(&balances["5000"]))
    }

    /// SKU and quantity of everything the sale's invoice still reserves.
    fn reserved(&self, sale: &Value) -> Vec<Value> {
        self.app.rows(
            "SELECT sku_id, qty FROM stock_reservations WHERE holder_id = $1::uuid",
            &[text(&sale["invoice_id"])],
        )
    }

    fn two_reserved(&self) -> Vec<Value> {
        vec![json!({"sku_id": self.sku_id, "qty": 2})]
    }

    async fn confirm(&self, sale: &Value) -> Response {
        let path = format!("{}/confirm", pick_path(sale));
        self.owner.post(&path, json!({})).await
    }

    /// Takes the pick's two units from this location instead. Returns the answer.
    async fn allocate(&self, sale: &Value, location_id: &str) -> Value {
        let allocation = json!({"location_id": location_id, "qty": 2});
        let body = json!({"lines": [{"sku_id": self.sku_id, "allocations": [allocation]}]});
        self.owner.patch(&pick_path(sale), body).await.expect(200)
    }

    async fn pick(&self, sale: &Value) -> Value {
        self.owner.get(&pick_path(sale)).await.expect(200)
    }
}

fn pick_path(sale: &Value) -> String {
    format!("/api/v1/picks/{}", text(&sale["pick_id"]))
}

#[actix_web::test]
async fn test_partial_line_deducts_here_and_reserves_the_rest() {
    let shop = Shop::new("ANY-PARTIAL", 6).await;
    shop.move_stock(&shop.showroom, 1).await;
    let (inventory, cogs) = shop.accounts().await;

    let sale = shop.sell(3).await;
    assert_eq!(shop.on_hand(&shop.showroom).await, 0.0);
    assert_eq!(shop.on_hand(&shop.warehouse).await, 5.0);
    // COGS only for the one unit sold here (cost 40.00).
    let cost = dec("40");
    assert_eq!(shop.accounts().await, (inventory - cost, cogs + cost));
    assert_eq!(shop.reserved(&sale), shop.two_reserved());
    assert_eq!(shop.pick(&sale).await["lines"][0]["qty_needed"], 2);
    // The invoice is the full sale.
    assert_eq!(sale["lines"][0]["qty"], 3);
}

#[actix_web::test]
async fn test_confirm_deducts_at_the_source_books_cogs_and_clears_the_reservation() {
    let shop = Shop::new("ANY-CONFIRM", 5).await;
    let (inventory, cogs) = shop.accounts().await;
    let sale = shop.sell(2).await;

    let confirmed = shop.confirm(&sale).await.expect(200);
    assert_eq!(confirmed["status"], "confirmed");
    assert_eq!(shop.on_hand(&shop.warehouse).await, 3.0);
    let cost = dec("80");
    assert_eq!(shop.accounts().await, (inventory - cost, cogs + cost));
    assert_eq!(shop.reserved(&sale), Vec::<Value>::new());
}

#[actix_web::test]
async fn test_confirm_deducts_at_an_overridden_source() {
    let shop = Shop::new("ANY-OVERRIDE", 5).await;
    let sandton = shop.sandton().await;
    shop.move_stock(&sandton, 3).await;
    let sale = shop.sell(2).await;

    shop.allocate(&sale, &sandton).await;
    shop.confirm(&sale).await.expect(200);
    assert_eq!(shop.on_hand(&sandton).await, 1.0);
    assert_eq!(shop.on_hand(&shop.warehouse).await, 2.0);
    assert_eq!(shop.reserved(&sale), Vec::<Value>::new());
}

#[actix_web::test]
async fn test_confirm_is_refused_when_a_source_is_short_and_posts_nothing() {
    let shop = Shop::new("ANY-SHORT", 3).await;
    let sandton = shop.sandton().await;
    let sale = shop.sell(2).await;
    // The stock moves away after the sale; the pick still points at the warehouse.
    shop.move_stock(&sandton, 3).await;
    let before = shop.accounts().await;

    let refused = shop.confirm(&sale).await;
    refused.expect(409);
    let detail = refused.detail();
    assert!(
        detail.contains("ANY-SHORT") && detail.contains("Kramerville"),
        "{detail}"
    );
    assert_eq!(shop.accounts().await, before);
    assert_eq!(shop.on_hand(&sandton).await, 3.0);
    assert_eq!(shop.reserved(&sale), shop.two_reserved());
    assert_eq!(shop.pick(&sale).await["status"], "draft");
}

#[actix_web::test]
async fn test_unconfirmed_pick_cannot_be_cancelled_and_keeps_its_reservation() {
    let shop = Shop::new("ANY-CANCEL", 3).await;
    let sale = shop.sell(2).await;
    post_empty(&shop.owner, &format!("{}/cancel", pick_path(&sale)))
        .await
        .expect(409);
    assert_eq!(shop.reserved(&sale), shop.two_reserved());
}

#[actix_web::test]
async fn test_complete_skips_transfers_stages_and_creates_the_delivery() {
    let shop = Shop::new("ANY-COMPLETE", 3).await;
    let sale = shop.sell(2).await;
    shop.confirm(&sale).await.expect(200);

    let path = format!("{}/complete", pick_path(&sale));
    let completed = shop.owner.post(&path, json!({})).await.expect(200);
    assert_eq!(completed["status"], "staged");
    let transfers = pick_transfers(&shop.owner, text(&sale["pick_id"])).await;
    assert_eq!(transfers, Vec::<Value>::new());
    let deliveries = shop.owner.get("/api/v1/deliveries").await.expect(200);
    let of_sale = list(&deliveries["items"]).iter();
    let of_sale = of_sale.filter(|row| row["invoice_id"] == sale["invoice_id"]);
    assert_eq!(of_sale.count(), 1);
}

#[actix_web::test]
async fn test_sale_without_a_basket_still_refuses_to_oversell() {
    let shop = Shop::new("ANY-NO-BASKET", 5).await;
    let refused = shop.owner.post(SALES, shop.checkout(2)).await;
    refused.expect(409);
    let detail = refused.detail();
    assert!(detail.contains("Insufficient on-hand quantity"), "{detail}");
    assert_eq!(shop.on_hand(&shop.warehouse).await, 5.0);
}

/// Location and quantity of each allocation of the first line.
fn allocations(body: &Value) -> Vec<(&str, i64)> {
    list(&body["lines"][0]["allocations"])
        .iter()
        .map(|cell| (text(&cell["location_id"]), cell["qty"].as_i64().unwrap()))
        .collect()
}

/// The same for a pick, which also lists the locations it takes nothing from.
fn stored(pick: &Value) -> Vec<(&str, i64)> {
    let mut cells = allocations(pick);
    cells.retain(|(_, quantity)| *quantity != 0);
    cells
}

#[actix_web::test]
async fn test_default_allocations_survive_an_override_and_restore_confirms() {
    let shop = Shop::new("ANY-DEFAULTS", 5).await;
    let sandton = shop.sandton().await;
    shop.move_stock(&sandton, 3).await;
    let sale = shop.sell(2).await;
    let defaults_path = format!("{}/default-allocations", pick_path(&sale));
    let from_warehouse = [(shop.warehouse.as_str(), 2)];
    let from_sandton = [(sandton.as_str(), 2)];

    let pick = shop.pick(&sale).await;
    let defaults = shop.owner.get(&defaults_path).await.expect(200);
    assert_eq!(defaults["lines"][0]["sku_id"], shop.sku_id.as_str());
    assert_eq!(allocations(&defaults), from_warehouse);
    assert_eq!(stored(&pick), from_warehouse);
    assert_eq!(
        defaults["lines"][0]["allocations"][0]["location_name"],
        "Kramerville"
    );

    shop.allocate(&sale, &sandton).await;
    assert_eq!(stored(&shop.pick(&sale).await), from_sandton);
    let again = shop.owner.get(&defaults_path).await.expect(200);
    assert_eq!(allocations(&again), from_warehouse);
    assert_eq!(stored(&shop.pick(&sale).await), from_sandton);

    shop.allocate(&sale, &shop.warehouse).await;
    shop.confirm(&sale).await.expect(200);
    assert_eq!(shop.on_hand(&shop.warehouse).await, 0.0);
    assert_eq!(shop.reserved(&sale), Vec::<Value>::new());

    let pdf = shop.owner.get(&format!("{}/pdf", pick_path(&sale))).await;
    assert_eq!(pdf.status(), 200);
    assert_eq!(pdf.header("content-type"), Some("application/pdf"));
    shop.owner.get(&defaults_path).await.expect(409);
}

#[actix_web::test]
async fn test_return_is_refused_until_the_off_site_pick_is_confirmed() {
    let shop = Shop::new("ANY-RETURN", 5).await;
    let sale = shop.sell(2).await;
    let line = id_of(&sale["lines"][0]);
    let payload = return_payload(text(&sale["invoice_id"]), &shop.warehouse, line, "restock");

    let refused = shop.owner.post(RETURNS, payload.clone()).await;
    refused.expect(409);
    let detail = refused.detail();
    assert!(
        detail.starts_with("Confirm the pick list for INV-"),
        "{detail}"
    );
    assert!(detail.ends_with("before processing a return."), "{detail}");
    assert_eq!(shop.on_hand(&shop.warehouse).await, 5.0);
    assert_eq!(shop.reserved(&sale), shop.two_reserved());

    shop.confirm(&sale).await.expect(200);
    let created = create(&shop.owner, "returns", payload).await;
    post_empty(&shop.owner, &format!("{RETURNS}/{created}/complete"))
        .await
        .expect(200);
}

#[actix_web::test]
async fn test_off_site_pick_lines_keep_the_basket_order() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let warehouse = app.location_id(&owner, "Kramerville").await;
    let mut sku_ids = Vec::new();
    for our_ref in ["ANY-ORDER-A", "ANY-ORDER-B", "ANY-ORDER-C"] {
        let sku = opening_sku(&owner, our_ref, &warehouse, 2, "40.00", Some("100.00")).await;
        sku_ids.push(id_of(&sku).to_owned());
    }
    // The reverse of the order their IDs sort in, so neither sorting can pass for the basket's.
    sku_ids.sort_unstable_by(|a, b| b.cmp(a));
    let lines: Vec<Value> = sku_ids.iter().map(|id| line(id, 1, "0")).collect();
    let open = basket(&owner, &showroom).await;
    let filled = fill_basket(&owner, &open, &lines, &[]).await;
    let sale = owner
        .post(
            SALES,
            json!({
                "location_id": showroom, "lines": lines, "tender": "cash",
                "basket_id": filled["id"], "basket_version": filled["version"],
            }),
        )
        .await
        .expect(201);

    let pick = owner.get(&pick_path(&sale)).await.expect(200);
    let picked: Vec<&str> = list(&pick["lines"])
        .iter()
        .map(|line| text(&line["sku_id"]))
        .collect();
    assert_eq!(picked, sku_ids);
}

#[actix_web::test]
async fn test_first_use_settings_do_not_commit_a_sale_when_pick_insert_fails() {
    let shop = Shop::new("ANY-ATOMIC-SETTINGS", 4).await;
    shop.move_stock(&shop.showroom, 1).await;
    let open = basket(&shop.owner, &shop.showroom).await;
    let filled = fill_basket(&shop.owner, &open, &[line(&shop.sku_id, 2, "0")], &[]).await;
    let team = shop.app.team_id().to_string();
    shop.app.sql(
        "DELETE FROM team_settings WHERE team_id = $1::uuid",
        &[&team],
    );

    // PostgreSQL sequences survive rollback. This proves checkout reached the late pick
    // write, even though its response cannot expose the injected database error.
    shop.app
        .sql("CREATE SEQUENCE till_failed_pick_attempt", &[]);
    shop.app.sql(
        "GRANT USAGE ON SEQUENCE till_failed_pick_attempt TO fo_test_app",
        &[],
    );
    shop.app.sql(
        "CREATE FUNCTION fail_till_pick_insert() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
             PERFORM nextval('till_failed_pick_attempt');
             RAISE EXCEPTION 'synthetic pick insert failure';
         END $$",
        &[],
    );
    shop.app.sql(
        "CREATE TRIGGER fail_till_pick_insert BEFORE INSERT ON picks
         FOR EACH ROW EXECUTE FUNCTION fail_till_pick_insert()",
        &[],
    );
    let snapshot = || {
        shop.app.rows(
            "SELECT (SELECT count(*) FROM tax_invoices) AS invoices,
                    (SELECT count(*) FROM payments) AS payments,
                    (SELECT count(*) FROM journal_entries) AS journals,
                    (SELECT count(*) FROM journal_lines) AS journal_lines,
                    (SELECT count(*) FROM books_events) AS books_events,
                    (SELECT count(*) FROM picks) AS picks,
                    (SELECT count(*) FROM stock_reservations WHERE holder_kind = 'invoice') AS invoice_reservations",
            &[],
        )
    };
    let before = snapshot();
    let preview = shop
        .owner
        .post(
            "/api/v1/till/price-preview",
            json!({"lines": [{"sku_id": shop.sku_id, "qty": 2}], "basket_id": filled["id"]}),
        )
        .await
        .expect(200);
    let mut checkout = shop.checkout(2);
    checkout["price_revision"] = preview["price_revision"].clone();
    checkout["basket_id"] = filled["id"].clone();
    checkout["basket_version"] = filled["version"].clone();
    let refused = shop.owner.post(SALES, checkout).await;
    assert_eq!(refused.status(), 500, "{}", refused.text());

    assert_eq!(
        shop.app.value(
            "SELECT to_jsonb(is_called) AS value FROM till_failed_pick_attempt",
            &[]
        ),
        true
    );
    assert_eq!(snapshot(), before);
    assert_eq!(shop.on_hand(&shop.showroom).await, 1.0);
    assert_eq!(shop.on_hand(&shop.warehouse).await, 3.0);
    assert_eq!(basket(&shop.owner, &shop.showroom).await, filled);
    assert_eq!(
        shop.app.value(
            "SELECT to_jsonb(count(*)) AS value FROM stock_reservations WHERE holder_id = $1::uuid AND qty = 2",
            &[text(&filled["id"])],
        ),
        1
    );
    assert_eq!(
        shop.app.value(
            "SELECT to_jsonb(count(*)) AS value FROM team_settings WHERE team_id = $1::uuid",
            &[&team]
        ),
        1
    );
}

#[actix_web::test]
async fn till_checkout_and_stock_return_over_loopback() {
    use actix_web::HttpServer;
    use firstout_backend::app;

    use crate::support::OWNER_EMAIL;

    let shop = Shop::new("TILL-LOOPBACK", 3).await;
    shop.move_stock(&shop.showroom, 1).await;
    let token = shop.app.token_for(OWNER_EMAIL).sign();
    let state = shop.app.state().clone();
    let server = HttpServer::new(move || app::create(state.clone()))
        .workers(1)
        .bind(("127.0.0.1", 0))
        .unwrap();
    let base = format!("http://{}", server.addrs()[0]);
    let server = server.run();
    let handle = server.handle();
    actix_web::rt::spawn(server);
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let post = |path: &str, body: Value| {
        client
            .post(format!("{base}{path}"))
            .header(reqwest::header::HOST, "test")
            .bearer_auth(&token)
            .json(&body)
            .send()
    };

    let too_many = post(SALES, shop.checkout(2)).await.unwrap();
    assert_eq!(too_many.status(), 409);
    assert_eq!(
        too_many.json::<Value>().await.unwrap()["detail"],
        "Insufficient on-hand quantity for TILL-LOOPBACK at this location"
    );
    let sale = post(SALES, shop.checkout(1)).await.unwrap();
    let status = sale.status();
    let sale: Value = sale.json().await.unwrap();
    assert_eq!(status, 201, "{sale}");
    assert_eq!(sale["location"]["on_hand"], 0.0);
    assert!(sale["payment_id"].is_string());

    let draft = post(
        RETURNS,
        json!({
            "invoice_id": sale["invoice_id"],
            "location_id": shop.showroom,
            "reason": "unwanted",
            "disposition": "restock",
            "lines": [{"invoice_line_id": sale["lines"][0]["id"], "qty": 1}],
        }),
    )
    .await
    .unwrap();
    let status = draft.status();
    let draft: Value = draft.json().await.unwrap();
    assert_eq!(status, 201, "{draft}");
    let completed = post(
        &format!("{RETURNS}/{}/complete", text(&draft["id"])),
        json!({}),
    )
    .await
    .unwrap();
    let status = completed.status();
    let completed: Value = completed.json().await.unwrap();
    assert_eq!(status, 200, "{completed}");
    assert_eq!(completed["status"], "completed");
    assert!(completed["credit_note_id"].is_string());
    assert_eq!(shop.on_hand(&shop.showroom).await, 1.0);
    handle.stop(false).await;
}
