//! Books period lock independent of VAT201.

use actix_web::http::Method;
use chrono::{NaiveDateTime, Utc};
use firstout_backend::{
    application::{books_periods, ledger},
    domain::{
        error::Kind,
        journals::{JournalDocumentType, Posting, PostingLine},
        time::shop_date,
    },
};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, OWNER_EMAIL, Response, TestApp,
    factories::{
        customers::create_customer,
        invoices::{create_invoice, invoice_body},
        ledger::{create_books_period, foreign_books_period, id_of, list, post_empty},
        purchasing::{LANDING, LANDING_FILES, create_supplier, receive},
        skus::sku,
        stock::{on_hand, stocked_at_bedford},
        vat201::create_vat_period,
    },
};

const LOCKED: &str = "Books period is locked for this date";

#[track_caller]
fn assert_locked(resp: &Response) {
    assert_eq!(resp.status(), 409, "{}", resp.text());
    assert_eq!(resp.detail(), LOCKED);
}

async fn lock(client: &Client, period: &Value) -> Response {
    post_empty(
        client,
        &format!("/api/v1/books-periods/{}/lock", id_of(period)),
    )
    .await
}

async fn reopen_with(client: &Client, period: &Value, body: Value) -> Response {
    client
        .post(
            &format!("/api/v1/books-periods/{}/reopen", id_of(period)),
            body,
        )
        .await
}

async fn lock_today(owner: &Client) -> Value {
    let today = shop_date(Utc::now()).to_string();
    let period = create_books_period(owner, &today, &today).await;
    lock(owner, &period).await.expect(200)
}

async fn reopen(owner: &Client, period: &Value) {
    let reopened = reopen_with(owner, period, json!({"reason": "Test reopen"}))
        .await
        .expect(200);
    assert_eq!(reopened["status"], "open");
}

async fn vat_lock_with_books(client: &Client, period: &Value) -> Response {
    client
        .post(
            &format!("/api/v1/vat201/periods/{}/lock", id_of(period)),
            json!({"lock_books": true}),
        )
        .await
}

/// A landed purchase order for one new SKU. Returns the order ID and Kramerville's.
async fn landed_order(app: &TestApp, owner: &Client, our_ref: &str) -> (String, String) {
    let supplier_id = create_supplier(owner, &format!("Books PO Supplier {our_ref}")).await;
    let item = sku(our_ref)
        .with("name", format!("Books PO {our_ref}"))
        .with("design", "Books Design")
        .with("fabric", "Books Fabric")
        .create(owner)
        .await;
    let order = owner
        .post(
            "/api/v1/purchase-orders",
            json!({
                "supplier_id": supplier_id,
                "lines": [{"sku_id": item["id"], "qty": 1, "factory_unit_amount": "100.00"}],
            }),
        )
        .await
        .expect(201);
    let path = format!("/api/v1/purchase-orders/{}", id_of(&order));
    post_empty(owner, &format!("{path}/on-water")).await;
    owner
        .request(Method::POST, &format!("{path}/land"))
        .multipart(&LANDING, &LANDING_FILES)
        .send()
        .await
        .expect(200);
    let location_id = app.location_id(owner, "Kramerville").await;
    (id_of(&order).to_owned(), location_id)
}

#[actix_web::test]
async fn test_locked_books_period_blocks_gl_postings() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = create_customer(&owner, "Books Period Customer").await;
    let period = create_books_period(&owner, "2026-05-01", "2026-05-31").await;
    lock(&owner, &period).await.expect(200);

    let blocked = invoice_body(&customer, "2026-05-15", "100.00", "Locked month");
    assert_eq!(owner.post("/api/v1/invoices", blocked).await.status(), 409);
    create_invoice(&owner, &customer, "2026-06-01", "100.00", "Open month").await;
}

#[actix_web::test]
async fn test_reopen_requires_reason() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let period = create_books_period(&owner, "2026-07-01", "2026-07-31").await;
    lock(&owner, &period).await;

    let bad = reopen_with(&owner, &period, json!({"reason": "   "})).await;
    assert_eq!(bad.status(), 400);

    let reason = json!({"reason": "Correcting May accrual"});
    let reopened = reopen_with(&owner, &period, reason).await.expect(200);
    assert_eq!(reopened["status"], "open");
}

/// Python's `user["display_name"] or user["email"]`.
fn shown_name(user: &Value) -> &Value {
    match user["display_name"].as_str() {
        None | Some("") => &user["email"],
        Some(_) => &user["display_name"],
    }
}

#[actix_web::test]
async fn test_books_period_history_records_each_transition_and_preserves_permissions() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let period = create_books_period(&owner, "2026-01-01", "2026-01-31").await;
    let path = format!("/api/v1/books-periods/{}", id_of(&period));
    assert_eq!(owner.get(&path).await.expect(200)["events"], json!([]));

    let till = app.sign_in("till@example.com").await;
    assert_eq!(lock(&till, &period).await.status(), 403);

    let books = app.sign_in("books@example.com").await;
    let mut locked = Value::Null;
    for reason in ["First correction", "Second correction"] {
        locked = lock(&books, &period).await.expect(200);
        assert_eq!(lock(&books, &period).await.status(), 409);
        let denied = reopen_with(&books, &period, json!({"reason": reason})).await;
        assert_eq!(denied.status(), 403);

        let missing = reopen_with(&owner, &period, json!({})).await;
        assert_eq!(missing.status(), 422);
        let blank = reopen_with(&owner, &period, json!({"reason": "   "})).await;
        assert_eq!(blank.status(), 400);
        let padded = json!({"reason": format!(" {reason} ")});
        let reopened = reopen_with(&owner, &period, padded).await.expect(200);
        assert_eq!(reopened["locked_at"], Value::Null);
        assert!(reopened.get("locked_at").is_some());
    }

    let books_me = books.get("/api/v1/auth/me").await.expect(200);
    let owner_me = owner.get("/api/v1/auth/me").await.expect(200);
    assert_eq!(owner_me["email"], OWNER_EMAIL);
    let detail = owner.get(&path).await.expect(200);
    assert_eq!(detail["status"], "open");
    let events = list(&detail["events"]);
    let seen: Vec<Value> = events
        .iter()
        .map(|event| {
            json!([
                event["action"],
                event["actor_user_id"],
                event["actor"],
                event["reason"]
            ])
        })
        .collect();
    let by = |action: &str, user: &Value, reason: Value| {
        json!([action, user["id"], shown_name(user), reason])
    };
    assert_eq!(
        seen,
        [
            by("reopen", &owner_me, json!("Second correction")),
            by("lock", &books_me, Value::Null),
            by("reopen", &owner_me, json!("First correction")),
            by("lock", &books_me, Value::Null),
        ]
    );
    assert_eq!(events[1]["created_at"], locked["locked_at"]);
    let times: Vec<NaiveDateTime> = events
        .iter()
        .map(|event| event["created_at"].as_str().unwrap().parse().unwrap())
        .collect();
    assert!(times.is_sorted_by(|later, earlier| later > earlier));
}

#[actix_web::test]
async fn test_books_period_history_is_tenant_scoped() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let other = app.add_team("other-books-history");
    let period_id = foreign_books_period(&app, other, "2026-01-01", "2026-01-31");
    app.sql(
        "INSERT INTO books_period_events (id, team_id, period_id, action, reason, created_at)
         VALUES (gen_random_uuid(), $1::uuid, $2::uuid, 'reopen', 'Another team''s reason', '2026-02-01')",
        &[&other.to_string(), &period_id],
    );
    let period = json!({"id": period_id});
    let path = format!("/api/v1/books-periods/{period_id}");
    let refusals = [
        owner.get(&path).await,
        lock(&owner, &period).await,
        reopen_with(&owner, &period, json!({"reason": "No access"})).await,
    ];
    for refused in refusals {
        assert_eq!(refused.status(), 404);
        assert_eq!(refused.detail(), "Books period not found");
    }
}

#[actix_web::test]
async fn test_lock_through_records_each_new_lock_once() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    create_books_period(&owner, "2026-01-01", "2026-01-31").await;
    let route = "/api/v1/books-periods/lock-through";
    let body = json!({"period_from": "2026-01-01", "period_to": "2026-03-31"});
    let locked = owner.post(route, body.clone()).await.expect(200);
    owner.post(route, body).await.expect(200);
    let starts: Vec<&Value> = list(&locked)
        .iter()
        .map(|period| &period["period_from"])
        .collect();
    assert_eq!(starts, ["2026-01-01", "2026-02-01", "2026-03-01"]);
    for period in list(&locked) {
        let detail = owner
            .get(&format!("/api/v1/books-periods/{}", id_of(period)))
            .await
            .expect(200);
        let events = list(&detail["events"]);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0]["action"], "lock");
        assert_eq!(events[0]["actor_user_id"], period["locked_by_user_id"]);
        assert_eq!(events[0]["created_at"], period["locked_at"]);
    }
}

#[actix_web::test]
async fn test_vat201_lock_does_not_block_invoice() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = create_customer(&owner, "VAT201 vs Books").await;
    let period = create_vat_period(&owner, "2026-03-01", "2026-04-30").await;
    owner
        .post(
            &format!("/api/v1/vat201/periods/{}/lock", id_of(&period)),
            json!({}),
        )
        .await
        .expect(200);
    create_invoice(
        &owner,
        &customer,
        "2026-03-15",
        "250.00",
        "VAT201 locked only",
    )
    .await;
}

#[actix_web::test]
async fn test_vat201_lock_books_blocks_invoice() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = create_customer(&owner, "VAT201 lock books").await;
    let vat_period = create_vat_period(&owner, "2026-04-01", "2026-05-31").await;
    let locked = vat_lock_with_books(&owner, &vat_period).await.expect(200);
    let periods = owner.get("/api/v1/books-periods").await.expect(200);
    assert_eq!(list(&periods).len(), 1);
    let detail = owner
        .get(&format!("/api/v1/books-periods/{}", id_of(&periods[0])))
        .await
        .expect(200);
    let events = list(&detail["events"]);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["action"], "lock");
    assert_eq!(events[0]["actor_user_id"], locked["locked_by_user_id"]);

    let body = invoice_body(&customer, "2026-04-15", "100.00", "Books locked via VAT201");
    assert_locked(&owner.post("/api/v1/invoices", body).await);
}

#[actix_web::test]
async fn test_vat201_lock_books_overlap_conflict_leaves_vat201_open() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    create_books_period(&owner, "2026-02-01", "2026-03-31").await;
    let vat_period = create_vat_period(&owner, "2026-03-01", "2026-04-30").await;

    let refused = vat_lock_with_books(&owner, &vat_period).await;
    assert_eq!(refused.status(), 409);
    assert_eq!(refused.detail(), "Books period overlaps an existing period");

    let detail = owner
        .get(&format!("/api/v1/vat201/periods/{}", id_of(&vat_period)))
        .await
        .expect(200);
    assert!(detail["status"].is_string());
    assert_ne!(detail["status"], "locked");
}

#[actix_web::test]
async fn test_vat201_reopen_leaves_books_locked() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = create_customer(&owner, "VAT201 reopen books").await;
    let vat_period = create_vat_period(&owner, "2026-06-01", "2026-07-31").await;
    vat_lock_with_books(&owner, &vat_period).await.expect(200);

    let reopened = owner
        .post(
            &format!("/api/v1/vat201/periods/{}/reopen", id_of(&vat_period)),
            json!({"reason": "Adjust VAT figures"}),
        )
        .await
        .expect(200);
    assert!(reopened["status"].is_string());
    assert_ne!(reopened["status"], "locked");

    let body = invoice_body(&customer, "2026-06-15", "100.00", "Books still locked");
    assert_locked(&owner.post("/api/v1/invoices", body).await);
}

#[actix_web::test]
async fn test_locked_books_period_blocks_po_receive() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (order_id, location_id) = landed_order(&app, &owner, "BOOKS-RECV").await;
    let period = lock_today(&owner).await;
    let warehouse = app.staff("warehouse-po@example.com", "warehouse").await;
    let receipt = json!({"purchase_order_id": order_id, "location_id": location_id});

    assert_locked(&warehouse.post("/api/v1/receive", receipt.clone()).await);

    reopen(&owner, &period).await;
    let received = warehouse.post("/api/v1/receive", receipt).await.expect(200);
    assert_eq!(received["status"], "received");
}

/// One received unit at Kramerville on a draft transfer to Bedfordview. Returns the
/// warehouse colleague who made it and the transfer's path.
async fn draft_transfer(app: &TestApp, owner: &Client, our_ref: &str) -> (Client, String) {
    let item = receive(app, owner, our_ref, 1, "Kramerville").await;
    let kramerville = app.location_id(owner, "Kramerville").await;
    let bedford = app.location_id(owner, "Bedfordview").await;
    let warehouse = app.staff("warehouse-po@example.com", "warehouse").await;
    let draft = warehouse
        .post(
            "/api/v1/transfers",
            json!({
                "from_location_id": kramerville,
                "to_location_id": bedford,
                "lines": [{"sku_id": item["id"], "qty": 1}],
            }),
        )
        .await
        .expect(201);
    let path = format!("/api/v1/transfers/{}", id_of(&draft));
    (warehouse, path)
}

#[actix_web::test]
async fn test_locked_books_period_blocks_transfer_dispatch() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (warehouse, path) = draft_transfer(&app, &owner, "BOOKS-XFER-D").await;
    let period = lock_today(&owner).await;
    let dispatch = format!("{path}/dispatch");

    assert_locked(&post_empty(&warehouse, &dispatch).await);

    reopen(&owner, &period).await;
    let dispatched = post_empty(&warehouse, &dispatch).await.expect(200);
    assert_eq!(dispatched["status"], "in_transit");
}

#[actix_web::test]
async fn test_locked_books_period_blocks_transfer_receive() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (warehouse, path) = draft_transfer(&app, &owner, "BOOKS-XFER-R").await;
    let dispatched = post_empty(&warehouse, &format!("{path}/dispatch"))
        .await
        .expect(200);
    let line = &dispatched["lines"][0];
    let receipt = json!({
        "lines": [{"line_id": line["id"], "qty_received": line["qty_dispatched"]}],
    });
    let period = lock_today(&owner).await;
    let receive_path = format!("{path}/receive");

    assert_locked(&warehouse.post(&receive_path, receipt.clone()).await);

    reopen(&owner, &period).await;
    let received = warehouse.post(&receive_path, receipt).await.expect(200);
    assert_eq!(received["status"], "received");
}

// `test_post_refuses_a_locked_date_and_writes_nothing` calls the posting service itself:
// it is a `unit` row in the ledger, for the lane that writes that function.

#[actix_web::test]
async fn test_locked_books_period_blocks_stock_adjustment() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location_id = app.location_id(&owner, "Kramerville").await;
    let item = sku("ADJ-BOOKS-ADJ-REF")
        .with("our_barcode", "ADJ-BOOKS-ADJ-BAR")
        .with("opening_location_id", location_id.as_str())
        .with("opening_qty", 5)
        .with("opening_unit_cost_zar", "100.00")
        .create(&owner)
        .await;
    let created = owner
        .post(
            "/api/v1/adjustments",
            json!({"location_id": location_id, "reason": "damage"}),
        )
        .await
        .expect(201);
    let path = format!("/api/v1/adjustments/{}", id_of(&created));
    owner
        .post(
            &format!("{path}/lines"),
            json!({"sku_id": item["id"], "qty_delta": -2}),
        )
        .await
        .expect(201);
    let period = lock_today(&owner).await;
    let complete = format!("{path}/complete");

    assert_locked(&post_empty(&owner, &complete).await);
    assert_eq!(on_hand(&owner, id_of(&item), &location_id).await, 5.0);

    reopen(&owner, &period).await;
    post_empty(&owner, &complete).await.expect(200);
    assert_eq!(on_hand(&owner, id_of(&item), &location_id).await, 3.0);
}

#[actix_web::test]
async fn test_locked_books_period_blocks_stock_return() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (sku_id, bedford) = stocked_at_bedford(&app, &owner, "BOOKS-RTN", 2).await;
    let till = app.staff("till-po@example.com", "till").await;
    let sale = till
        .post(
            "/api/v1/till/sales",
            json!({
                "location_id": bedford,
                "lines": [{"sku_id": sku_id, "qty": 1}],
                "tender": "cash",
            }),
        )
        .await
        .expect(201);
    let created = owner
        .post(
            "/api/v1/returns",
            json!({
                "invoice_id": sale["invoice_id"],
                "location_id": bedford,
                "reason": "damaged",
                "disposition": "restock",
                "lines": [{"invoice_line_id": sale["lines"][0]["id"], "qty": 1}],
            }),
        )
        .await
        .expect(201);
    let path = format!("/api/v1/returns/{}", id_of(&created));
    lock_today(&owner).await;

    assert_locked(&post_empty(&owner, &format!("{path}/complete")).await);
    let unchanged = owner.get(&path).await.expect(200);
    assert_eq!(unchanged["status"], "draft");
    assert_eq!(unchanged["credit_note_id"], Value::Null);
    assert!(unchanged.get("credit_note_id").is_some());
    assert_eq!(on_hand(&owner, &sku_id, &bedford).await, 1.0);
}

#[actix_web::test]
async fn test_locked_books_period_blocks_layby_deposit() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (sku_id, bedford) = stocked_at_bedford(&app, &owner, "BOOKS-LB", 2).await;
    let customer = create_customer(&owner, "Layby Customer").await;
    lock_today(&owner).await;

    let blocked = owner
        .post(
            "/api/v1/laybys",
            json!({
                "customer_id": customer,
                "location_id": bedford,
                "due_date": "2026-12-01",
                "hold_stock": true,
                "deposit_amount": "500.00",
                "tender": "cash",
                "lines": [{"sku_id": sku_id, "qty": 1}],
            }),
        )
        .await;
    assert_locked(&blocked);
    let laybys = owner.get("/api/v1/laybys").await.expect(200);
    assert_eq!(laybys["total"], 0);
    assert_eq!(on_hand(&owner, &sku_id, &bedford).await, 2.0);
}

/// Calls the posting seam itself: no route posts on a date of its own choosing for a document.
#[actix_web::test]
async fn test_post_refuses_a_locked_date_and_writes_nothing() {
    let app = TestApp::new().await;
    let owner_id = app.person(OWNER_EMAIL);
    let (start, end) = ("2026-03-01".parse().unwrap(), "2026-03-31".parse().unwrap());
    app.tx(|tx| {
        let period = books_periods::create(tx, start, end)?;
        books_periods::lock(tx, period.id, owner_id)
    });

    let document_id = Uuid::new_v4();
    let amount = "10.00".parse().unwrap();
    let lines = [
        PostingLine::debit("1100", amount),
        PostingLine::credit("2300", amount),
    ];
    let payment = JournalDocumentType::Payment;
    let posting = Posting::new(payment, document_id, "Locked day", &lines);
    let dates = || -> Vec<Value> {
        let query =
            "SELECT entry_date::text AS day FROM journal_entries WHERE document_id = $1::uuid";
        let rows = app.rows(query, &[&document_id.to_string()]);
        rows.iter().map(|row| row["day"].clone()).collect()
    };

    let refused = app
        .state()
        .tx(Some(app.team_id()), |tx| {
            ledger::post(tx, &posting.clone().on(end))
        })
        .unwrap_err();
    assert!(refused.is(Kind::Conflict));
    assert_eq!(refused.to_string(), LOCKED);
    assert!(dates().is_empty());

    let next_day = "2026-04-01".parse().unwrap();
    app.tx(|tx| ledger::post(tx, &posting.clone().on(next_day)));
    assert_eq!(dates(), ["2026-04-01"]);
}
