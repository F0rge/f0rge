//! Correcting bills: draft edits and discards, approved-bill limits.

use actix_web::http::Method;
use rust_decimal::Decimal;
use serde_json::{Value, json};

use crate::support::{
    Client, Response, TestApp,
    factories::{
        books::lock_period,
        parties::create_zar_supplier,
        values::{dec, decimal, text},
    },
    row,
};

/// Posts a rand bill of 1 000.00 for fabric, with other fields of the request on top.
async fn bill(client: &Client, supplier_id: &str, reference: &str, more: Value) -> Response {
    let mut body = json!({
        "supplier_id": supplier_id,
        "supplier_ref": reference,
        "issue_date": "2026-09-01",
        "currency": "ZAR",
        "lines": [{"description": "Fabric", "qty": 1, "unit_amount": "1000.00"}],
    });
    body.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    client.post("/api/v1/bills", body).await
}

async fn draft(client: &Client, supplier_id: &str, reference: &str) -> Value {
    let more = json!({"approval_status": "draft"});
    bill(client, supplier_id, reference, more).await.expect(201)
}

async fn approved(client: &Client, supplier_id: &str, reference: &str) -> Value {
    bill(client, supplier_id, reference, json!({}))
        .await
        .expect(201)
}

fn path_of(bill: &Value) -> String {
    format!("/api/v1/bills/{}", text(&bill["id"]))
}

/// A post without a body, such as `/bills/{id}/void`.
async fn act(client: &Client, record: &Value, action: &str) -> Response {
    let path = format!("{}/{action}", path_of(record));
    client.post(&path, Value::Null).await
}

async fn balance(client: &Client, code: &str) -> Decimal {
    let accounts = client.get("/api/v1/accounts").await.expect(200);
    decimal(&row(&accounts, "code", code)["balance_zar"])
}

async fn ap(client: &Client) -> Decimal {
    balance(client, "2100").await
}

async fn history(client: &Client, bill_id: &Value) -> Value {
    let request = client
        .request(Method::GET, "/api/v1/books-events")
        .query(&[("document_type", "bill"), ("document_id", text(bill_id))]);
    request.send().await.expect(200)
}

async fn history_notes(client: &Client, bill_id: &Value) -> Vec<Value> {
    let events = history(client, bill_id).await;
    let events = events.as_array().unwrap().iter();
    events.map(|event| event["note"].clone()).collect()
}

#[actix_web::test]
async fn test_a_draft_can_be_corrected_in_full() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_zar_supplier(&owner, "Draft Edit Supplier").await;
    let draft = draft(&owner, &supplier, "SUP-77").await;

    let patch = json!({
        "supplier_ref": "SUP-78",
        "issue_date": "2026-09-03",
        "due_date": "2026-10-03",
        "currency": "usd",
        "fx_to_zar": "18.5",
        "lines": [
            {"description": "Fabric", "qty": 2, "unit_amount": "50.00"},
            {"description": "Thread", "qty": 1, "unit_amount": "0.01"},
        ],
        "notes": "Corrected",
    });
    let bill = owner.patch(&path_of(&draft), patch).await.expect(200);
    assert_eq!(bill["supplier_ref"], "SUP-78");
    assert_eq!(bill["issue_date"], "2026-09-03");
    assert_eq!(bill["due_date"], "2026-10-03");
    assert_eq!(bill["currency"], "USD");
    assert_eq!(decimal(&bill["fx_to_zar"]), dec("18.5"));
    assert_eq!(bill["amount_foreign"], "100.01");
    assert_eq!(bill["amount_zar"], "1850.19");
    let descriptions: Vec<&str> = bill["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| text(&line["description"]))
        .collect();
    assert_eq!(descriptions, ["Fabric", "Thread"]);
    assert_eq!(bill["notes"], "Corrected");
    assert_eq!(bill["approval_status"], "draft");
    let notes = history_notes(&owner, &draft["id"]).await;
    assert!(notes.contains(&json!("Draft changed")), "{notes:?}");
    // Still a draft: nothing reached the books.
    assert_eq!(ap(&owner).await, Decimal::ZERO);
}

#[actix_web::test]
async fn test_draft_edit_checks_dates_rate_and_reference() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_zar_supplier(&owner, "Draft Check Supplier").await;
    draft(&owner, &supplier, "TAKEN").await;
    let url = path_of(&draft(&owner, &supplier, "FREE").await);

    let taken = owner.patch(&url, json!({"supplier_ref": "taken"})).await;
    assert_eq!(taken.status(), 409);
    let no_rate = owner.patch(&url, json!({"currency": "EUR"})).await;
    assert_eq!(no_rate.status(), 400);
    assert!(no_rate.detail().contains("fx_to_zar"));
    let late = owner.patch(&url, json!({"issue_date": "2026-12-01"})).await;
    assert_eq!(late.status(), 400);
    assert!(late.detail().contains("due date"));
    let empty = owner.patch(&url, json!({"lines": null})).await;
    assert_eq!(empty.status(), 400);
    // Keeping its own reference is not a clash.
    let same = owner.patch(&url, json!({"supplier_ref": "FREE"})).await;
    same.expect(200);
}

#[actix_web::test]
async fn test_an_approved_bill_refuses_changes_to_what_it_posted() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_zar_supplier(&owner, "Approved Edit Supplier").await;
    let url = path_of(&approved(&owner, &supplier, "APP-1").await);

    let lines = json!([{"description": "Fabric", "qty": 1, "unit_amount": "100.00"}]);
    let refused = owner.patch(&url, json!({"lines": lines})).await;
    assert_eq!(refused.status(), 400);
    assert!(
        refused
            .detail()
            .starts_with("An approved bill can only change its due date")
    );
    assert_eq!(owner.get(&url).await.expect(200)["amount_zar"], "1000.00");
    assert_eq!(ap(&owner).await, dec("-1000.00"));

    let details = owner
        .patch(
            &url,
            json!({"due_date": "2026-11-01", "notes": "Call them"}),
        )
        .await
        .expect(200);
    assert_eq!(details["due_date"], "2026-11-01");
    assert_eq!(details["notes"], "Call them");
}

#[actix_web::test]
async fn test_an_archived_draft_frees_its_supplier_reference() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_zar_supplier(&owner, "Recapture Supplier").await;
    let old = draft(&owner, &supplier, "SUP-77").await;
    assert_eq!(act(&owner, &old, "archive").await.status(), 200);

    draft(&owner, &supplier, "sup-77").await;
    // The old draft cannot come back while its reference is on the new bill.
    assert_eq!(act(&owner, &old, "restore").await.status(), 409);

    // An archived approved bill keeps its reference: it is in the books.
    let kept = approved(&owner, &supplier, "SUP-90").await;
    owner.patch(&path_of(&kept), json!({"notes": "x"})).await;
    let again = bill(&owner, &supplier, "SUP-90", json!({})).await;
    assert_eq!(again.status(), 409);
}

#[actix_web::test]
async fn test_a_draft_can_be_discarded_but_an_approved_bill_cannot() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_zar_supplier(&owner, "Discard Supplier").await;
    let draft = draft(&owner, &supplier, "DIS-1").await;
    let posted = approved(&owner, &supplier, "DIS-2").await;

    assert_eq!(owner.delete(&path_of(&draft)).await.status(), 204);
    assert_eq!(owner.get(&path_of(&draft)).await.status(), 404);
    let notes = history_notes(&owner, &draft["id"]).await;
    assert!(
        text(notes.last().unwrap()).contains("Draft BILL-"),
        "{notes:?}"
    );
    // Its reference is free again.
    approved(&owner, &supplier, "DIS-1").await;

    let refused = owner.delete(&path_of(&posted)).await;
    assert_eq!(refused.status(), 400);
    assert!(refused.detail().contains("can't be discarded"));
    assert_eq!(owner.get(&path_of(&posted)).await.status(), 200);
}

#[actix_web::test]
async fn test_a_draft_in_a_locked_month_says_so_and_approves_after_a_date_change() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_zar_supplier(&owner, "Late Supplier").await;
    let draft = draft(&owner, &supplier, "LATE-1").await;
    lock_period(&owner, "2026-09-01", "2026-09-30").await;

    let refused = act(&owner, &draft, "approve").await;
    assert_eq!(refused.status(), 409);
    assert_eq!(
        refused.detail(),
        "The books from 1 Sep 2026 to 30 Sep 2026 are locked, so this bill can't be posted on \
         its issue date, 1 Sep 2026. Edit the bill and change its issue date to an open \
         period, then approve it."
    );
    assert_eq!(ap(&owner).await, Decimal::ZERO);

    let moved = owner
        .patch(&path_of(&draft), json!({"issue_date": "2026-10-01"}))
        .await
        .expect(200);
    assert_eq!(moved["issue_date"], "2026-10-01");
    act(&owner, &draft, "approve").await.expect(200);
    assert_eq!(ap(&owner).await, dec("-1000.00"));
    let journals = owner.get("/api/v1/journals?limit=100").await.expect(200);
    let entry = row(&journals["items"], "document_id", text(&draft["id"]));
    assert_eq!(entry["entry_date"], "2026-10-01");
}

async fn inventory(client: &Client) -> Decimal {
    balance(client, "1300").await
}

async fn open_bill_ids(client: &Client) -> Vec<Value> {
    let open = client
        .get("/api/v1/payments/open-documents?direction=out")
        .await
        .expect(200);
    let open = open.as_array().unwrap().iter();
    open.map(|item| item["document_id"].clone()).collect()
}

async fn pay(client: &Client, bill: &Value, amount: &str) -> Response {
    let payment = json!({
        "direction": "out",
        "bill_id": bill["id"],
        "amount": amount,
        "currency": "ZAR",
        "paid_on": "2026-09-05",
    });
    client.post("/api/v1/payments", payment).await
}

#[actix_web::test]
async fn test_an_owing_bill_cannot_be_archived_and_void_clears_payables() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_zar_supplier(&owner, "Void Supplier").await;
    let bill = approved(&owner, &supplier, "ARC-1").await;
    assert_eq!(ap(&owner).await, dec("-1000.00"));

    let refused = act(&owner, &bill, "archive").await;
    assert_eq!(refused.status(), 400);
    assert_eq!(
        refused.detail(),
        "This bill still owes R 1 000.00. Void it or pay it first."
    );
    let preflight = owner
        .post(
            "/api/v1/record-workspaces/bills/preflight",
            json!({"ids": [bill["id"]], "action": "archive"}),
        )
        .await;
    assert_eq!(preflight.json()["blocked_count"], 1);
    let summary = owner.get("/api/v1/bills/summary").await.expect(200);
    assert_eq!(decimal(&summary["owing_zar"]), -ap(&owner).await);

    let body = act(&owner, &bill, "void").await.expect(200);
    assert_eq!(body["status"], "void");
    assert_eq!(body["is_archived"], true);
    assert!(!text(&body["voided_at"]).is_empty());
    assert_eq!(body["balance_zar"], "0");
    assert_eq!(body["balance_foreign"], "0");
    let archived = owner
        .post(
            "/api/v1/record-workspaces/bills/query",
            json!({"lifecycle": "archived"}),
        )
        .await
        .expect(200);
    let shown = row(&archived["items"], "id", text(&bill["id"]));
    assert_eq!(decimal(&shown["balance_zar"]), Decimal::ZERO);
    assert_eq!(shown["status"], "void");
    // Owing and Accounts payable agree again, and the stock value is back.
    let summary = owner.get("/api/v1/bills/summary").await.expect(200);
    assert_eq!(decimal(&summary["owing_zar"]), Decimal::ZERO);
    assert_eq!(ap(&owner).await, Decimal::ZERO);
    assert_eq!(inventory(&owner).await, Decimal::ZERO);
    assert!(!open_bill_ids(&owner).await.contains(&bill["id"]));
    assert_eq!(pay(&owner, &bill, "1000.00").await.status(), 400);
    assert_eq!(act(&owner, &bill, "restore").await.status(), 400);
    assert_eq!(act(&owner, &bill, "void").await.status(), 400);
    let events = history(&owner, &bill["id"]).await;
    assert_eq!(
        events.as_array().unwrap().last().unwrap()["action"],
        "voided"
    );
    let journals = owner.get("/api/v1/journals?limit=100").await.expect(200);
    let own = journals["items"].as_array().unwrap().iter();
    let own: Vec<&Value> = own
        .filter(|item| item["document_id"] == bill["id"])
        .collect();
    let mut statuses: Vec<&str> = own.iter().map(|item| text(&item["status"])).collect();
    statuses.sort_unstable();
    assert_eq!(statuses, ["posted", "voided"]);
    assert!(own.iter().all(|item| item["entry_date"] == "2026-09-01"));
}

#[actix_web::test]
async fn test_a_paid_bill_is_archived_but_a_bill_with_payments_is_not_voided() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_zar_supplier(&owner, "Paid Void Supplier").await;
    let bill = approved(&owner, &supplier, "PAID-1").await;
    let payment = pay(&owner, &bill, "400.00").await.expect(201);

    let refused = act(&owner, &bill, "void").await;
    assert_eq!(refused.status(), 400);
    assert!(refused.detail().contains("Void its payments first"));
    let void_payment = format!("/api/v1/payments/{}/void", text(&payment["id"]));
    owner
        .post(&void_payment, json!({"reason": "Wrong bill"}))
        .await
        .expect(200);
    assert_eq!(act(&owner, &bill, "void").await.status(), 200);
    assert_eq!(ap(&owner).await, Decimal::ZERO);

    let paid = approved(&owner, &supplier, "PAID-2").await;
    assert_eq!(pay(&owner, &paid, "1000.00").await.status(), 201);
    assert_eq!(act(&owner, &paid, "archive").await.status(), 200);
}

#[actix_web::test]
async fn test_void_never_posts_into_a_locked_period_and_drafts_are_discarded() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_zar_supplier(&owner, "Locked Void Supplier").await;
    let bill = approved(&owner, &supplier, "LOCK-V").await;
    let draft = draft(&owner, &supplier, "LOCK-D").await;
    lock_period(&owner, "2026-09-01", "2026-09-30").await;

    assert_eq!(act(&owner, &bill, "void").await.status(), 409);
    let unchanged = owner.get(&path_of(&bill)).await.expect(200);
    assert_ne!(unchanged["status"], "void");
    assert_eq!(ap(&owner).await, dec("-1000.00"));
    let not_approved = act(&owner, &draft, "void").await;
    assert_eq!(not_approved.status(), 400);
    assert!(not_approved.detail().contains("Discard the draft"));
}
