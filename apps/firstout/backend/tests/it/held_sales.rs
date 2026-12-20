//! Held till baskets survive beyond a browser and never post a sale.

use actix_web::http::Method;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, Response, TestApp,
    factories::{
        locations::location,
        skus::{archive_row, id, opening_sku, priced_sku, put_bom, sku},
        stock::on_hand,
        till::HELD,
        values::{dec, decimal, text},
    },
};

/// Python's `_basket`: two of a SKU at 10% off, to hold. Change or add fields on the body.
fn two_of(location_id: &str, sku_id: &str) -> Value {
    json!({
        "id": Uuid::new_v4(),
        "location_id": location_id,
        "lines": [{"sku_id": sku_id, "qty": 2, "discount_percent": "10"}],
    })
}

async fn get_held(client: &Client, location_id: &str) -> Response {
    let request = client.request(Method::GET, HELD);
    request.query(&[("location_id", location_id)]).send().await
}

/// The IDs a showroom lists, in order.
async fn listed(client: &Client, location_id: &str) -> Vec<Value> {
    let rows = get_held(client, location_id).await.expect(200);
    let rows = rows.as_array().unwrap().iter();
    rows.map(|sale| sale["id"].clone()).collect()
}

async fn save(client: &Client, body: &Value) -> Value {
    client.post(HELD, body.clone()).await.expect(201)
}

fn resume_body(held: &Value) -> Value {
    json!({
        "operation_id": Uuid::new_v4(),
        "location_id": held["location_id"],
        "version": held["version"],
    })
}

async fn resume(client: &Client, held: &Value, body: Value) -> Response {
    let path = format!("{HELD}/{}/resume", text(&held["id"]));
    client.post(&path, body).await
}

/// How many invoices, payments and journals there are.
fn financial_counts(app: &TestApp) -> Value {
    app.value(
        "SELECT jsonb_build_array(
             (SELECT count(*) FROM tax_invoices WHERE team_id = $1::uuid),
             (SELECT count(*) FROM payments WHERE team_id = $1::uuid),
             (SELECT count(*) FROM journal_entries WHERE team_id = $1::uuid)) AS value",
        &[&app.team_id().to_string()],
    )
}

#[actix_web::test]
async fn test_holding_preserves_estimates_and_notes_without_posting() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let sofa = opening_sku(&owner, "HOLD-SOFA", &showroom, 1, "40.00", Some("100.55")).await;
    let unpriced = sku("HOLD-UNPRICED-SOFA").create(&owner).await;
    let mut priced_basket = two_of(&showroom, id(&sofa));
    priced_basket["id"] = json!(Uuid::from_u128(2));
    priced_basket["note"] = json!("  collect Saturday  ");
    let before = financial_counts(&app);

    let saved = save(&owner, &priced_basket).await;
    assert_eq!(saved, save(&owner, &priced_basket).await);
    assert!(text(&saved["reference"]).starts_with("HS-"));
    assert_eq!(saved["version"], 1);
    assert_eq!(saved["note"], "collect Saturday");
    assert_eq!(saved.get("customer_id"), Some(&Value::Null));
    assert_eq!(saved["customer_name"], "Walk-in customer");
    assert!(!text(&saved["held_by_name"]).is_empty());
    assert_eq!(decimal(&saved["estimated_total_inc_vat"]), dec("208.14"));
    assert_eq!(saved["lines"][0]["sku_code"], "HOLD-SOFA");
    assert_eq!(saved["lines"][0]["qty"], 2);
    assert_eq!(decimal(&saved["lines"][0]["discount_percent"]), dec("10"));
    let mut unpriced_basket = two_of(&showroom, id(&unpriced));
    unpriced_basket["id"] = json!(Uuid::from_u128(1));
    let unknown = save(&owner, &unpriced_basket).await;
    for estimated in [&unknown, &unknown["lines"][0]] {
        assert_eq!(estimated.get("estimated_total_inc_vat"), Some(&Value::Null));
    }
    // Soonest to expire first: the older hold.
    assert_eq!(
        listed(&owner, &showroom).await,
        [saved["id"].clone(), unknown["id"].clone()]
    );

    let note = json!({"location_id": showroom, "version": 1, "note": "Ring on arrival"});
    let path = format!("{HELD}/{}", text(&saved["id"]));
    let updated = owner.patch(&path, note.clone()).await.expect(200);
    assert_eq!(updated["note"], "Ring on arrival");
    assert_eq!(updated["version"], 2);
    assert_eq!(owner.patch(&path, note.clone()).await.json()["version"], 2);
    let mut stale = note;
    stale["note"] = json!("Different note");
    assert_eq!(owner.patch(&path, stale).await.status(), 409);
    assert_eq!(financial_counts(&app), before);
    assert_eq!(on_hand(&owner, id(&sofa), &showroom).await, 1.0);
}

#[actix_web::test]
async fn test_resume_and_current_basket_are_atomic_and_actor_idempotent() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let sofa = priced_sku(&owner, "HOLD-RESUME-SOFA", "100.00").await;
    let current = priced_sku(&owner, "HOLD-CURRENT-SOFA", "200.00").await;
    let target = two_of(&showroom, id(&sofa));
    let held = save(&owner, &target).await;
    let candidate = two_of(&showroom, id(&current));
    let before = financial_counts(&app);

    let with_current = |current: &Value, version: i64| {
        let mut body = resume_body(&held);
        body["current"] = current.clone();
        body["version"] = json!(version);
        body
    };
    assert_eq!(held["version"], 1);
    let stale = resume(&owner, &held, with_current(&candidate, 2)).await;
    assert_eq!(
        stale.expect(409)["detail"]["code"],
        "held_resume_target_changed"
    );
    let invalid = two_of(&showroom, &Uuid::new_v4().to_string());
    let invalid_swap = resume(&owner, &held, with_current(&invalid, 1)).await;
    assert_eq!(invalid_swap.status(), 404);
    assert_eq!(listed(&owner, &showroom).await, [held["id"].clone()]);

    let request = with_current(&candidate, 1);
    let resumed = resume(&owner, &held, request.clone()).await.expect(200);
    let result = json!({"resumed_id": held["id"], "held_current_id": candidate["id"]});
    assert_eq!(resumed, result);
    let replay = resume(&owner, &held, request.clone()).await.expect(200);
    assert_eq!(replay, result);
    let mut changed_replay = request.clone();
    changed_replay["version"] = json!(2);
    let changed_replay = resume(&owner, &held, changed_replay).await;
    assert_eq!(changed_replay.status(), 409);
    assert_eq!(owner.post(HELD, target).await.status(), 409);

    let till = app.staff("till-po@example.com", "till").await;
    let wrong_actor = resume(&till, &held, request).await;
    assert_eq!(
        wrong_actor.expect(409)["detail"]["code"],
        "held_resume_target_changed"
    );
    assert_eq!(listed(&till, &showroom).await, [candidate["id"].clone()]);
    assert_eq!(financial_counts(&app), before);
}

#[actix_web::test]
async fn test_delete_exact_batch_fails_closed_when_list_changes() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let warehouse = app.location_id(&owner, "Kramerville").await;
    let other = location("Held showroom").showroom().create(&owner).await;
    let other = id(&other);
    let sofa = sku("HOLD-DELETE-SOFA").create(&owner).await;
    let first_basket = two_of(&showroom, id(&sofa));
    let first = save(&owner, &first_basket).await;
    let second = save(&owner, &two_of(&showroom, id(&sofa))).await;
    let other_sale = save(&owner, &two_of(other, id(&sofa))).await;

    let delete = async |body: Value| owner.post(&format!("{HELD}/delete"), body).await;
    let foreign = json!({"location_id": showroom, "ids": [first["id"], other_sale["id"]]});
    assert_eq!(delete(foreign).await.status(), 409);
    let stale_all = json!({"location_id": showroom, "ids": [first["id"]], "all": true});
    assert_eq!(delete(stale_all).await.status(), 409);
    assert_eq!(listed(&owner, &showroom).await.len(), 2);
    assert_eq!(get_held(&owner, &warehouse).await.status(), 404);
    let deleted = delete(json!({"location_id": showroom, "ids": [first["id"]]})).await;
    assert_eq!(deleted.expect(200), json!({"deleted_count": 1}));
    assert_eq!(owner.post(HELD, first_basket).await.status(), 409);
    let rest = json!({"location_id": showroom, "ids": [second["id"]], "all": true});
    let rest = delete(rest).await.expect(200);
    assert_eq!(rest, json!({"deleted_count": 1}));
    assert!(listed(&owner, &showroom).await.is_empty());
    assert_eq!(listed(&owner, other).await, [other_sale["id"].clone()]);

    let buyer = app.staff("buyer-po@example.com", "buyer").await;
    assert_eq!(get_held(&buyer, &showroom).await.status(), 403);
    let refused = buyer.post(HELD, two_of(&showroom, id(&sofa))).await;
    assert_eq!(refused.status(), 403);
}

#[actix_web::test]
async fn test_resume_preserves_hold_when_sku_is_archived_after_save() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let stale = sku("HOLD-STALE-SKU").create(&owner).await;
    let held = save(&owner, &two_of(&showroom, id(&stale))).await;
    archive_row(&app, &stale);
    let response = resume(&owner, &held, resume_body(&held)).await;
    assert_eq!(response.status(), 400, "{}", response.text());
    assert!(
        response.text().contains("Restore SKU"),
        "{}",
        response.text()
    );
    assert_eq!(listed(&owner, &showroom).await, [held["id"].clone()]);
}

#[actix_web::test]
async fn test_exact_unconsumed_archived_kit_commitment_can_be_held_and_resumed() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let warehouse = app.location_id(&owner, "Kramerville").await;
    let part = opening_sku(&owner, "HOLD-ARCHIVED-PART", &warehouse, 2, "40.00", None).await;
    let kit = priced_sku(&owner, "HOLD-ARCHIVED-KIT", "300.00").await;
    let kit_id = id(&kit);
    put_bom(&owner, kit_id, &[(id(&part), 1)]).await;
    let pick = json!({"sku_id": kit_id, "qty": 1});
    let pick = owner.post("/api/v1/picks", pick).await.expect(201);
    let pick_path = format!("/api/v1/picks/{}", id(&pick));
    owner
        .post(&format!("{pick_path}/confirm"), json!({}))
        .await
        .expect(200);
    archive_row(&app, &kit);

    let mut basket = two_of(&showroom, kit_id);
    basket["pick_id"] = pick["id"].clone();
    basket["linked_pick_ids"] = json!({kit_id: pick["id"]});
    assert_eq!(owner.post(HELD, basket.clone()).await.status(), 400);
    basket["lines"][0]["qty"] = json!(1);
    let held = save(&owner, &basket).await;
    assert_eq!(held["pick_id"], pick["id"]);
    assert_eq!(held["linked_pick_ids"], json!({kit_id: pick["id"]}));
    resume(&owner, &held, resume_body(&held)).await.expect(200);
    assert!(listed(&owner, &showroom).await.is_empty());
    let pick = owner.get(&pick_path).await.expect(200);
    assert_eq!(pick.get("invoice_id"), Some(&Value::Null));
    assert_eq!(pick["status"], "confirmed");
}
