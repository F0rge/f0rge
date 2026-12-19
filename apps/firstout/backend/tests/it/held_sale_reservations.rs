//! Held sales keep their reservations and expire (spec #979, ticket #985).

use std::collections::BTreeSet;

use actix_web::http::Method;
use chrono::{DateTime, SubsecRound, TimeDelta, Utc};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, Response, TestApp,
    factories::{
        till::{HELD, basket, fill_basket, line},
        till_baskets::{
            CASHIER, basket_body, instant, lapse, put_basket, reservations, reserved, stocked_with,
        },
        values::text,
    },
};

async fn hold(client: &Client, location_id: &str, basket: &Value, lines: &[Value]) -> Value {
    let body = json!({
        "id": Uuid::new_v4(),
        "location_id": location_id,
        "lines": lines,
        "basket_id": basket["id"],
    });
    client.post(HELD, body).await.expect(201)
}

/// Holds lines that are in no basket, as tills did before reservations.
async fn hold_loose(client: &Client, location_id: &str, lines: &[Value]) -> Value {
    let body = json!({"id": Uuid::new_v4(), "location_id": location_id, "lines": lines});
    client.post(HELD, body).await.expect(201)
}

fn resume_body(held: &Value, basket: &Value) -> Value {
    json!({
        "operation_id": Uuid::new_v4(),
        "location_id": held["location_id"],
        "version": held["version"],
        "basket_id": basket["id"],
    })
}

async fn resume(client: &Client, held: &Value, body: Value) -> Response {
    let path = format!("{HELD}/{}/resume", text(&held["id"]));
    client.post(&path, body).await
}

/// The IDs of the held sales a showroom lists.
async fn listed(client: &Client, location_id: &str) -> Vec<Value> {
    let request = client.request(Method::GET, HELD);
    let response = request.query(&[("location_id", location_id)]).send().await;
    let rows = response.expect(200);
    let rows = rows.as_array().unwrap().iter();
    rows.map(|sale| sale["id"].clone()).collect()
}

fn held_rows(app: &TestApp) -> Value {
    app.value(
        "SELECT to_jsonb(count(*)) AS value FROM held_sales WHERE team_id = $1::uuid",
        &[&app.team_id().to_string()],
    )
}

fn reserved_expiry(app: &TestApp, holder_id: &str) -> BTreeSet<DateTime<Utc>> {
    let rows = app.rows(
        "SELECT expires_at FROM stock_reservations WHERE holder_id = $1::uuid",
        &[holder_id],
    );
    rows.iter().map(|row| instant(&row["expires_at"])).collect()
}

/// A basket at the showroom with these lines, for whoever calls.
async fn filled(client: &Client, location_id: &str, lines: &[Value]) -> Value {
    let open = basket(client, location_id).await;
    fill_basket(client, &open, lines, &[]).await
}

#[actix_web::test]
async fn test_hold_keeps_reservations_and_other_baskets_stay_blocked() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let sofa = stocked_with(&owner, "HR-HOLD", &showroom, 2).await;
    let two = [line(&sofa, 2, "0")];
    let mine = filled(&owner, &showroom, &two).await;

    // The database keeps microseconds.
    let before = Utc::now().trunc_subsecs(6);
    let held = hold(&owner, &showroom, &mine, &two).await;
    let expires = instant(&held["expires_at"]);
    let hours = TimeDelta::hours(3);
    assert!(before + hours <= expires && expires <= Utc::now() + hours);
    let held_id = text(&held["id"]);
    assert_eq!(reservations(&app, held_id), reserved([(&sofa, 2)]));
    assert_eq!(reservations(&app, text(&mine["id"])), reserved([]));
    assert_eq!(reserved_expiry(&app, held_id), [expires].into());
    let emptied = basket(&owner, &showroom).await;
    assert_eq!(emptied["lines"], json!([]));
    assert_eq!(emptied.get("expires_at"), Some(&Value::Null));

    let till = app.staff(CASHIER, "till").await;
    let theirs = basket(&till, &showroom).await;
    let one = basket_body(&theirs, &[line(&sofa, 1, "0")]);
    let blocked = put_basket(&till, &theirs, one).await.expect(409);
    let detail = &blocked["detail"];
    assert_eq!(detail["code"], "stock_reserved");
    assert_eq!(detail["blocking"]["holder_kind"], "held_sale");
    assert_eq!(detail["blocking"]["location_name"], "Bedfordview");
    assert_eq!(instant(&detail["blocking"]["expires_at"]), expires);
}

#[actix_web::test]
async fn test_hold_without_basket_reserves_nothing_but_still_expires() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let sofa = stocked_with(&owner, "HR-PLAIN", &showroom, 2).await;
    let held = hold_loose(&owner, &showroom, &[line(&sofa, 2, "0")]).await;
    assert!(instant(&held["expires_at"]) > Utc::now() + TimeDelta::hours(2));
    assert_eq!(reservations(&app, text(&held["id"])), reserved([]));
}

#[actix_web::test]
async fn test_resume_moves_reservations_to_the_basket_and_restarts_the_clock() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let sofa = stocked_with(&owner, "HR-RESUME", &showroom, 2).await;
    let two = [line(&sofa, 2, "0")];
    let mine = filled(&owner, &showroom, &two).await;
    let held = hold(&owner, &showroom, &mine, &two).await;

    let resumed = resume(&owner, &held, resume_body(&held, &mine)).await;
    let resumed = resumed.expect(200);
    let restarted = instant(&resumed["basket"]["expires_at"]);
    assert!(restarted > instant(&held["expires_at"]));
    let mine = text(&mine["id"]);
    assert_eq!(reservations(&app, text(&held["id"])), reserved([]));
    assert_eq!(reservations(&app, mine), reserved([(&sofa, 2)]));
    assert_eq!(reserved_expiry(&app, mine), [restarted].into());
    assert!(listed(&owner, &showroom).await.is_empty());

    let till = app.staff(CASHIER, "till").await;
    let theirs = basket(&till, &showroom).await;
    let one = basket_body(&theirs, &[line(&sofa, 1, "0")]);
    let blocked = put_basket(&till, &theirs, one).await.json();
    assert_eq!(blocked["detail"]["blocking"]["holder_kind"], "basket");
}

#[actix_web::test]
async fn test_resume_of_a_sale_held_before_reservations_reserves_and_rechecks_stock() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let sofa = stocked_with(&owner, "HR-LEGACY", &showroom, 2).await;
    let two = [line(&sofa, 2, "0")];
    let held = hold_loose(&owner, &showroom, &two).await;
    let mine = basket(&owner, &showroom).await;

    let till = app.staff(CASHIER, "till").await;
    let taken = filled(&till, &showroom, &two).await;

    let refused = resume(&owner, &held, resume_body(&held, &mine)).await;
    assert_eq!(refused.expect(409)["detail"]["code"], "stock_reserved");
    assert_eq!(listed(&owner, &showroom).await, [held["id"].clone()]);

    fill_basket(&till, &taken, &[], &[]).await;
    let resumed = resume(&owner, &held, resume_body(&held, &mine)).await;
    resumed.expect(200);
    assert_eq!(
        reservations(&app, text(&mine["id"])),
        reserved([(&sofa, 2)])
    );
    assert!(listed(&owner, &showroom).await.is_empty());
}

#[actix_web::test]
async fn test_hold_current_then_resume_moves_each_side_with_its_basket() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let sofa = stocked_with(&owner, "HR-SWAP-SOFA", &showroom, 2).await;
    let chair = stocked_with(&owner, "HR-SWAP-CHAIR", &showroom, 1).await;
    let (sofas, chairs) = ([line(&sofa, 2, "0")], [line(&chair, 1, "0")]);
    let mine = filled(&owner, &showroom, &chairs).await;
    let first = hold(&owner, &showroom, &mine, &chairs).await;
    let mine = filled(&owner, &showroom, &sofas).await;
    let current = Uuid::new_v4().to_string();

    let mut request = resume_body(&first, &mine);
    request["current"] = json!({"id": current, "location_id": showroom, "lines": sofas});
    let resumed = resume(&owner, &first, request.clone()).await.expect(200);
    assert_eq!(resumed["held_current_id"], current);
    let mine = text(&mine["id"]);
    assert_eq!(reservations(&app, text(&first["id"])), reserved([]));
    assert_eq!(reservations(&app, &current), reserved([(&sofa, 2)]));
    assert_eq!(reservations(&app, mine), reserved([(&chair, 1)]));

    let replay = resume(&owner, &first, request).await.expect(200);
    assert_eq!(replay, resumed);
    assert_eq!(reservations(&app, &current), reserved([(&sofa, 2)]));
    assert_eq!(reservations(&app, mine), reserved([(&chair, 1)]));
    assert_eq!(listed(&owner, &showroom).await, [json!(current)]);
}

#[actix_web::test]
async fn test_resume_without_a_basket_frees_the_stock() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let sofa = stocked_with(&owner, "HR-NOBASKET", &showroom, 2).await;
    let two = [line(&sofa, 2, "0")];
    let mine = filled(&owner, &showroom, &two).await;
    let held = hold(&owner, &showroom, &mine, &two).await;
    let mut body = resume_body(&held, &mine);
    body.as_object_mut().unwrap().remove("basket_id");
    resume(&owner, &held, body).await.expect(200);
    assert_eq!(reservations(&app, text(&held["id"])), reserved([]));
}

#[actix_web::test]
async fn test_delete_releases_reservations_single_and_batch() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let sofa = stocked_with(&owner, "HR-DEL-SOFA", &showroom, 1).await;
    let chair = stocked_with(&owner, "HR-DEL-CHAIR", &showroom, 1).await;
    let mut holds = Vec::new();
    for sku in [&sofa, &chair] {
        let one = [line(sku, 1, "0")];
        let mine = filled(&owner, &showroom, &one).await;
        let held = hold(&owner, &showroom, &mine, &one).await;
        holds.push(text(&held["id"]).to_owned());
    }
    for held in &holds {
        assert!(!reservations(&app, held).is_empty());
    }

    let delete = format!("{HELD}/delete");
    let one = json!({"location_id": showroom, "ids": [holds[0]]});
    let one = owner.post(&delete, one).await.expect(200);
    assert_eq!(one, json!({"deleted_count": 1}));
    assert_eq!(reservations(&app, &holds[0]), reserved([]));
    assert_eq!(reservations(&app, &holds[1]), reserved([(&chair, 1)]));

    let rest = json!({"location_id": showroom, "ids": [holds[1]], "all": true});
    let rest = owner.post(&delete, rest).await.expect(200);
    assert_eq!(rest, json!({"deleted_count": 1}));
    assert_eq!(reservations(&app, &holds[1]), reserved([]));
    let again = filled(&owner, &showroom, &[line(&sofa, 1, "0")]).await;
    assert!(!again["lines"].as_array().unwrap().is_empty());
}

#[actix_web::test]
async fn test_expired_held_sale_is_hidden_refused_and_deleted_with_its_stock() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let sofa = stocked_with(&owner, "HR-EXPIRE", &showroom, 1).await;
    let one = [line(&sofa, 1, "0")];
    let mine = filled(&owner, &showroom, &one).await;
    let held = hold(&owner, &showroom, &mine, &one).await;
    let till = app.staff(CASHIER, "till").await;
    lapse(&app, "held_sales", text(&held["id"]));

    // Hidden at once, and its stock counts as free before anything is deleted.
    assert!(listed(&owner, &showroom).await.is_empty());
    assert_eq!(held_rows(&app), 1);
    let seen = till.request(Method::GET, "/api/v1/till/reservations");
    let seen = seen.query(&[("location_id", &showroom)]).send().await;
    assert_eq!(seen.json(), json!([]));

    let mine = basket(&owner, &showroom).await;
    let expired = resume(&owner, &held, resume_body(&held, &mine)).await;
    let expired = expired.expect(409);
    assert_eq!(expired["detail"]["code"], "held_sale_expired");
    let message = text(&expired["detail"]["message"]);
    assert!(
        message.starts_with("This held sale expired at "),
        "{message}"
    );
    assert!(message.ends_with('.'), "{message}");
    assert_eq!(message.len(), "This held sale expired at 00:00.".len());
    assert_eq!(held_rows(&app), 0);
    assert_eq!(reservations(&app, text(&held["id"])), reserved([]));
    assert_eq!(basket(&owner, &showroom).await["lines"], json!([]));
}

#[actix_web::test]
async fn test_next_till_write_deletes_expired_held_sales_tenant_wide() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let sofa = stocked_with(&owner, "HR-PRUNE", &showroom, 1).await;
    let one = [line(&sofa, 1, "0")];
    let mine = filled(&owner, &showroom, &one).await;
    let held = hold(&owner, &showroom, &mine, &one).await;
    let till = app.staff(CASHIER, "till").await;
    lapse(&app, "held_sales", text(&held["id"]));
    assert_eq!(held_rows(&app), 1);

    let theirs = filled(&till, &showroom, &one).await;
    assert!(!theirs["lines"].as_array().unwrap().is_empty());
    assert_eq!(held_rows(&app), 0);
    assert_eq!(reservations(&app, text(&held["id"])), reserved([]));
}
