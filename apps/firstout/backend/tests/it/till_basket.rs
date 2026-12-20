//! The open till basket lives on the server, one per user per showroom.

use actix_web::http::Method;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, TestApp,
    factories::{
        stock::on_hand,
        till::{HELD, SALES, basket, fill_basket, line, stocked},
        till_baskets::{CASHIER, basket_body, put_basket},
        values::decimal,
    },
};

fn invoices(app: &TestApp) -> Value {
    app.value(
        "SELECT to_jsonb(count(*)) AS value FROM tax_invoices WHERE team_id = $1::uuid",
        &[&app.team_id().to_string()],
    )
}

#[actix_web::test]
async fn test_get_or_create_is_idempotent_and_per_user() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location = app.location_id(&owner, "Bedfordview").await;
    let first = basket(&owner, &location).await;
    assert_eq!(first["location_id"], location);
    assert_eq!(first["lines"], json!([]));
    assert_eq!(first["version"], 1);
    for field in ["customer_id", "note", "pick_id"] {
        assert_eq!(first.get(field), Some(&Value::Null), "{field}");
    }
    assert_eq!(first["linked_pick_ids"], json!({}));
    assert_eq!(basket(&owner, &location).await, first);

    let till = app.staff(CASHIER, "till").await;
    let other = basket(&till, &location).await;
    assert_ne!(other["id"], first["id"]);

    // Another user can neither read nor write someone else's basket.
    let response = put_basket(&till, &first, basket_body(&first, &[])).await;
    assert_eq!(response.status(), 404);
    let response = put_basket(&owner, &other, basket_body(&other, &[])).await;
    assert_eq!(response.status(), 404);
}

#[actix_web::test]
async fn test_replace_bumps_version_validates_and_rejects_stale() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location = app.location_id(&owner, "Bedfordview").await;
    let sofa = stocked(&owner, "BASKET-SOFA", &location).await;
    let open = basket(&owner, &location).await;

    let mut body = basket_body(&open, &[line(&sofa, 3, "10")]);
    body["note"] = json!("  collect Saturday ");
    body["customer_id"] = Value::Null;
    let saved = put_basket(&owner, &open, body).await.expect(200);
    assert_eq!(saved["version"], 2);
    assert_eq!(saved["note"], "collect Saturday");
    assert_eq!(saved["lines"][0]["qty"], 3);
    assert_eq!(
        decimal(&saved["lines"][0]["discount_percent"]),
        10_i64.into()
    );
    assert_eq!(basket(&owner, &location).await, saved);

    let stale = put_basket(&owner, &open, basket_body(&open, &[])).await;
    let detail = &stale.expect(409)["detail"];
    assert_eq!(detail["code"], "basket_version_conflict");
    assert_eq!(detail["basket"]["version"], 2);
    assert_eq!(detail["basket"]["lines"][0]["qty"], 3);

    let nobody = line(&Uuid::new_v4().to_string(), 2, "0");
    let unknown = put_basket(&owner, &open, basket_body(&saved, &[nobody])).await;
    assert_eq!(unknown.status(), 404);
    let zero = put_basket(&owner, &open, basket_body(&saved, &[line(&sofa, 0, "0")])).await;
    assert_eq!(zero.status(), 422);
    assert_eq!(basket(&owner, &location).await["version"], 2);

    let emptied = fill_basket(&owner, &saved, &[], &[]).await;
    assert_eq!(emptied["lines"], json!([]));
    assert_eq!(emptied["version"], 3);
}

#[actix_web::test]
async fn test_retried_operation_returns_current_basket_without_bumping() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location = app.location_id(&owner, "Bedfordview").await;
    let sofa = stocked(&owner, "BASKET-RETRY", &location).await;
    let open = basket(&owner, &location).await;
    let request = basket_body(&open, &[line(&sofa, 2, "0")]);

    let first = put_basket(&owner, &open, request.clone()).await.expect(200);
    let retry = put_basket(&owner, &open, request).await.expect(200);
    assert_eq!(retry, first);
    assert_eq!(retry["version"], 2);
}

#[actix_web::test]
async fn test_sale_from_basket_empties_it_and_mismatch_posts_nothing() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location = app.location_id(&owner, "Bedfordview").await;
    let sofa = stocked(&owner, "BASKET-SALE", &location).await;
    let open = basket(&owner, &location).await;
    let filled = fill_basket(&owner, &open, &[line(&sofa, 2, "0")], &[]).await;
    let before = invoices(&app);
    let sale_of = |quantity: i64, version: &Value| {
        json!({
            "location_id": location,
            "lines": [{"sku_id": sofa, "qty": quantity}],
            "tender": "cash",
            "basket_id": filled["id"],
            "basket_version": version,
        })
    };

    let mismatch = owner.post(SALES, sale_of(1, &filled["version"])).await;
    assert_eq!(mismatch.expect(409)["detail"]["code"], "basket_changed");
    assert_eq!(invoices(&app), before);
    assert_eq!(on_hand(&owner, &sofa, &location).await, 10.0);
    assert_ne!(basket(&owner, &location).await["lines"], json!([]));

    let stale_version = owner.post(SALES, sale_of(2, &json!(1))).await;
    assert_eq!(
        stale_version.expect(409)["detail"]["code"],
        "basket_changed"
    );

    let sale = sale_of(2, &filled["version"]);
    owner.post(SALES, sale.clone()).await.expect(201);
    assert_eq!(on_hand(&owner, &sofa, &location).await, 8.0);
    let emptied = basket(&owner, &location).await;
    assert_eq!(emptied["id"], filled["id"]);
    assert_eq!(emptied["lines"], json!([]));
    assert_eq!(
        emptied["version"].as_i64(),
        filled["version"].as_i64().map(|version| version + 1)
    );

    // Another user's basket id is not theirs to complete from.
    let till = app.staff(CASHIER, "till").await;
    assert_eq!(till.post(SALES, sale).await.status(), 404);
}

async fn held_sales(client: &Client, location_id: &str) -> Value {
    let request = client.request(Method::GET, HELD);
    let listed = request.query(&[("location_id", location_id)]).send().await;
    listed.json()
}

#[actix_web::test]
async fn test_hold_empties_basket_and_resume_fills_it() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location = app.location_id(&owner, "Bedfordview").await;
    let sofa = stocked(&owner, "BASKET-HOLD", &location).await;
    let chair = stocked(&owner, "BASKET-CHAIR", &location).await;
    let open = basket(&owner, &location).await;
    let note = [("note", "held note")];
    let filled = fill_basket(&owner, &open, &[line(&sofa, 2, "5")], &note).await;
    let held_body = json!({
        "id": Uuid::new_v4(),
        "location_id": location,
        "lines": [line(&sofa, 2, "5")],
        "note": "held note",
        "basket_id": filled["id"],
    });

    let mut wrong = held_body.clone();
    wrong["lines"] = json!([line(&sofa, 1, "5")]);
    wrong["id"] = json!(Uuid::new_v4());
    let wrong = owner.post(HELD, wrong).await.expect(409);
    assert_eq!(wrong["detail"]["code"], "basket_changed");
    assert_eq!(held_sales(&owner, &location).await, json!([]));

    let held = owner.post(HELD, held_body.clone()).await.expect(201);
    let after_hold = basket(&owner, &location).await;
    assert_eq!(after_hold["lines"], json!([]));
    assert_eq!(after_hold.get("note"), Some(&Value::Null));
    assert_eq!(
        after_hold["version"].as_i64(),
        filled["version"].as_i64().map(|version| version + 1)
    );

    // A retried hold must not wipe a basket the cashier refilled meanwhile.
    let refilled = fill_basket(&owner, &after_hold, &[line(&chair, 1, "0")], &[]).await;
    let retry = owner.post(HELD, held_body).await.expect(201);
    assert_eq!(retry["id"], held["id"]);
    assert_eq!(basket(&owner, &location).await, refilled);

    let resume = json!({
        "operation_id": Uuid::new_v4(),
        "location_id": location,
        "version": held["version"],
        "basket_id": filled["id"],
        "current": {
            "id": Uuid::new_v4(),
            "location_id": location,
            "lines": [line(&chair, 1, "0")],
        },
    });
    let path = format!("{HELD}/{}/resume", held["id"].as_str().unwrap());
    let result = owner.post(&path, resume.clone()).await.expect(200);
    assert_eq!(result["held_current_id"], resume["current"]["id"]);
    assert_eq!(result["basket"]["id"], filled["id"]);
    assert_eq!(result["basket"]["note"], "held note");
    let lines = result["basket"]["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["sku_id"], sofa);
    assert_eq!(lines[0]["qty"], 2);
    assert_eq!(basket(&owner, &location).await, result["basket"]);
    let replay = owner.post(&path, resume).await.expect(200);
    assert_eq!(replay["basket"], result["basket"]);
}

#[actix_web::test]
async fn test_too_many_linked_picks_are_reported_beside_other_faults() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location = app.location_id(&owner, "Bedfordview").await;
    let open = basket(&owner, &location).await;
    let too_long = |linked: &Value| {
        json!([{
            "type": "too_long",
            "loc": ["body", "linked_pick_ids"],
            "msg": "Dictionary should have at most 100 items after validation, not 101",
            "input": linked,
            "ctx": {"field_type": "Dictionary", "max_length": 100, "actual_length": 101},
        }])
    };
    let mut body = basket_body(&open, &[]);
    body["linked_pick_ids"] = (0..101)
        .map(|_| (Uuid::new_v4().to_string(), json!(Uuid::new_v4())))
        .collect::<serde_json::Map<_, _>>()
        .into();
    let refused = put_basket(&owner, &open, body.clone()).await.expect(422);
    assert_eq!(refused["detail"], too_long(&body["linked_pick_ids"]));

    body["version"] = json!(0);
    let refused = put_basket(&owner, &open, body.clone()).await.expect(422);
    let issues = refused["detail"].as_array().unwrap();
    assert_eq!(issues.len(), 2, "{refused}");
    assert_eq!(issues[0]["loc"], json!(["body", "version"]));
    assert_eq!(json!([issues[1]]), too_long(&body["linked_pick_ids"]));
}

/// One SKU written two ways is one link, as in Python's dictionary: the last one counts.
#[actix_web::test]
async fn test_linked_picks_spelled_twice_are_one_link() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location = app.location_id(&owner, "Bedfordview").await;
    let open = basket(&owner, &location).await;
    let sku = Uuid::new_v4();
    let mut body = basket_body(&open, &[]);
    body["linked_pick_ids"] = json!({
        sku.to_string(): Uuid::new_v4(), sku.simple().to_string(): Uuid::new_v4(),
    });
    let refused = put_basket(&owner, &open, body).await.expect(422);
    assert_eq!(refused["detail"].as_array().unwrap().len(), 1, "{refused}");
    assert_eq!(
        refused["detail"][0]["msg"],
        "Value error, Linked picks must correspond to lines in the basket"
    );
}
