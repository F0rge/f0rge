//! Basket lines reserve company stock; open baskets expire lazily (spec #979, ticket #984).

use std::collections::HashMap;

use actix_web::http::Method;
use chrono::Utc;
use futures_util::future::join3;
use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{
        concurrency::RowLock,
        skus::{id, priced_sku, put_bom, sku_path},
        stock::on_hand,
        till::{SALES, basket, fill_basket, line},
        till_baskets::{
            CASHIER, basket_body, instant, lapse, put_basket, reservations, reserved, stocked_with,
        },
        values::text,
    },
};

/// `GET /till/reservations`: what others reserve at this showroom.
async fn reserved_by_others(client: &Client, location_id: &str) -> Value {
    let request = client.request(Method::GET, "/api/v1/till/reservations");
    let seen = request.query(&[("location_id", location_id)]).send().await;
    seen.json()
}

fn sale_of(basket: &Value, location_id: &str, sku_id: &str, quantity: i64) -> Value {
    json!({
        "location_id": location_id,
        "lines": [{"sku_id": sku_id, "qty": quantity}],
        "tender": "cash",
        "basket_id": basket["id"],
        "basket_version": basket["version"],
    })
}

#[actix_web::test]
async fn test_add_reserves_and_second_basket_sees_reduced_availability() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let warehouse = app.location_id(&owner, "Kramerville").await;
    let sofa = stocked_with(&owner, "RES-SOFA", &showroom, 2).await;
    let bench = stocked_with(&owner, "RES-WAREHOUSE-ONLY", &warehouse, 1).await;
    let mine = basket(&owner, &showroom).await;

    let lines = [line(&sofa, 2, "0"), line(&bench, 1, "0")];
    let saved = fill_basket(&owner, &mine, &lines, &[]).await;
    assert_eq!(
        reservations(&app, text(&mine["id"])),
        reserved([(&sofa, 2), (&bench, 1)])
    );
    assert_eq!(saved.get("expired_at"), Some(&Value::Null));
    assert!(instant(&saved["expires_at"]) > Utc::now());

    let till = app.staff(CASHIER, "till").await;
    let theirs = basket(&till, &showroom).await;
    let blocked = put_basket(&till, &theirs, basket_body(&theirs, &[line(&sofa, 1, "0")]));
    let blocked = blocked.await.expect(409);
    let detail = &blocked["detail"];
    assert_eq!(detail["code"], "stock_reserved");
    assert_eq!(detail["sku_id"], sofa);
    assert_eq!(detail["available"], 0);
    assert_eq!(detail["blocking"]["location_name"], "Bedfordview");
    assert_eq!(detail["blocking"]["location_id"], showroom);
    assert_eq!(detail["blocking"]["holder_kind"], "basket");
    assert_eq!(detail["blocking"]["expires_at"], saved["expires_at"]);
    assert_eq!(detail["basket"]["version"], 1);
    assert_eq!(detail["basket"]["lines"], json!([]));
    assert_eq!(basket(&till, &showroom).await, theirs);
    assert_eq!(reservations(&app, text(&theirs["id"])), reserved([]));

    let seen = reserved_by_others(&till, &showroom).await;
    let by_sku: HashMap<&str, &Value> = seen
        .as_array()
        .unwrap()
        .iter()
        .map(|row| (text(&row["sku_id"]), &row["reserved_by_others"]))
        .collect();
    assert_eq!(
        by_sku,
        HashMap::from([(sofa.as_str(), &json!(2)), (bench.as_str(), &json!(1))])
    );
    assert_eq!(seen[0]["blocking"]["location_name"], "Bedfordview");
    assert_eq!(seen[0]["blocking"]["expires_at"], saved["expires_at"]);

    // The reserver never sees its own basket in the list, and may keep editing it.
    assert_eq!(reserved_by_others(&owner, &showroom).await, json!([]));
    let edited = fill_basket(&owner, &saved, &[line(&sofa, 2, "0")], &[]).await;
    assert_eq!(edited["version"], 3);
}

#[actix_web::test]
async fn test_lowering_or_removing_a_line_releases_units() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let sofa = stocked_with(&owner, "RES-LOWER", &showroom, 3).await;
    let chair = stocked_with(&owner, "RES-LOWER-CHAIR", &showroom, 3).await;
    let mine = basket(&owner, &showroom).await;
    let lines = |sofas: i64, chairs: i64| [line(&sofa, sofas, "0"), line(&chair, chairs, "0")];
    let full = fill_basket(&owner, &mine, &lines(3, 2), &[]).await;
    let till = app.staff(CASHIER, "till").await;
    let theirs = basket(&till, &showroom).await;
    let one = [line(&sofa, 1, "0")];
    let refused = put_basket(&till, &theirs, basket_body(&theirs, &one)).await;
    assert_eq!(refused.status(), 409);

    let lowered = fill_basket(&owner, &full, &lines(2, 2), &[]).await;
    assert_eq!(
        reservations(&app, text(&mine["id"])),
        reserved([(&sofa, 2), (&chair, 2)])
    );
    let taken = fill_basket(&till, &theirs, &one, &[]).await;

    let emptied = fill_basket(&owner, &lowered, &[], &[]).await;
    assert_eq!(emptied.get("expires_at"), Some(&Value::Null));
    assert_eq!(reservations(&app, text(&mine["id"])), reserved([]));
    let all = fill_basket(&till, &taken, &lines(3, 3), &[]).await;
    assert_eq!(all["version"], 3);
}

#[actix_web::test]
async fn test_sale_releases_reservations_and_deducts_as_before() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let sofa = stocked_with(&owner, "RES-SALE", &showroom, 5).await;
    let open = basket(&owner, &showroom).await;
    let filled = fill_basket(&owner, &open, &[line(&sofa, 2, "0")], &[]).await;
    let holder = text(&filled["id"]);
    assert_eq!(reservations(&app, holder), reserved([(&sofa, 2)]));
    owner
        .post(SALES, sale_of(&filled, &showroom, &sofa, 2))
        .await
        .expect(201);
    assert_eq!(reservations(&app, holder), reserved([]));
    assert_eq!(on_hand(&owner, &sofa, &showroom).await, 3.0);
    let emptied = basket(&owner, &showroom).await;
    assert_eq!(emptied["lines"], json!([]));
    assert_eq!(emptied.get("expires_at"), Some(&Value::Null));
}

#[actix_web::test]
async fn test_expired_basket_is_emptied_on_read_and_frees_stock() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let sofa = stocked_with(&owner, "RES-EXPIRE", &showroom, 1).await;
    let mine = basket(&owner, &showroom).await;
    let one = [line(&sofa, 1, "0")];
    let saved = fill_basket(&owner, &mine, &one, &[("note", "for Sam")]).await;
    let till = app.staff(CASHIER, "till").await;
    lapse(&app, "till_baskets", text(&mine["id"]));

    // Expired reservations stop counting at once, before anything is pruned.
    assert_eq!(reserved_by_others(&till, &showroom).await, json!([]));
    let theirs = basket(&till, &showroom).await;
    assert_eq!(fill_basket(&till, &theirs, &one, &[]).await["version"], 2);

    let gone = basket(&owner, &showroom).await;
    assert_eq!(gone["lines"], json!([]));
    assert_eq!(gone.get("note"), Some(&Value::Null));
    assert_eq!(gone.get("expires_at"), Some(&Value::Null));
    assert!(gone["expired_at"].is_string());
    assert_eq!(
        gone["version"].as_i64(),
        saved["version"].as_i64().map(|version| version + 1)
    );
    assert_eq!(basket(&owner, &showroom).await, gone);
    assert_eq!(reservations(&app, text(&mine["id"])), reserved([]));
}

#[actix_web::test]
async fn test_writes_prune_expired_rows_for_the_whole_tenant() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let sofa = stocked_with(&owner, "RES-PRUNE", &showroom, 1).await;
    let chair = stocked_with(&owner, "RES-PRUNE-CHAIR", &showroom, 1).await;
    let mine = basket(&owner, &showroom).await;
    fill_basket(&owner, &mine, &[line(&sofa, 1, "0")], &[]).await;
    let till = app.staff(CASHIER, "till").await;
    lapse(&app, "till_baskets", text(&mine["id"]));

    let theirs = basket(&till, &showroom).await;
    fill_basket(&till, &theirs, &[line(&chair, 1, "0")], &[]).await;
    assert_eq!(reservations(&app, text(&mine["id"])), reserved([]));
    let rows = app.rows(
        "SELECT lines, expired_at FROM till_baskets WHERE id = $1::uuid",
        &[text(&mine["id"])],
    );
    assert_eq!(rows[0]["lines"], json!([]));
    assert!(rows[0]["expired_at"].is_string());
}

#[actix_web::test]
async fn test_put_and_sale_on_an_expired_basket_are_refused() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let sofa = stocked_with(&owner, "RES-LATE", &showroom, 4).await;
    let mine = basket(&owner, &showroom).await;
    let holder = text(&mine["id"]);
    let saved = fill_basket(&owner, &mine, &[line(&sofa, 2, "0")], &[]).await;
    lapse(&app, "till_baskets", holder);
    let team = app.team_id().to_string();
    let invoices = || {
        app.value(
            "SELECT to_jsonb(count(*)) AS value FROM tax_invoices WHERE team_id = $1::uuid",
            &[&team],
        )
    };
    let before = invoices();

    let sale = owner
        .post(SALES, sale_of(&saved, &showroom, &sofa, 2))
        .await
        .expect(409);
    let detail = &sale["detail"];
    assert_eq!(detail["code"], "basket_expired");
    let message = text(&detail["message"]);
    assert!(message.starts_with("This sale expired at "), "{message}");
    assert!(message.ends_with(". Add the items again."), "{message}");
    assert_eq!(detail["basket"]["lines"], json!([]));
    assert!(detail["basket"]["expired_at"].is_string());
    assert_eq!(invoices(), before);
    assert_eq!(on_hand(&owner, &sofa, &showroom).await, 4.0);

    let refilled = fill_basket(&owner, &detail["basket"], &[line(&sofa, 2, "0")], &[]).await;
    lapse(&app, "till_baskets", holder);
    let late = put_basket(
        &owner,
        &mine,
        basket_body(&refilled, &[line(&sofa, 1, "0")]),
    );
    let late = late.await.expect(409);
    assert_eq!(late["detail"]["code"], "basket_expired");
    assert_eq!(late["detail"]["basket"]["lines"], json!([]));
    assert_eq!(reservations(&app, holder), reserved([]));
}

#[actix_web::test]
async fn test_kits_and_no_stock_needed_skus_reserve_nothing() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let part = stocked_with(&owner, "RES-KIT-PART", &showroom, 1).await;
    let kit = priced_sku(&owner, "RES-KIT", "500.00").await;
    put_bom(&owner, id(&kit), &[(&part, 1)]).await;
    let service = priced_sku(&owner, "RES-DELIVERY", "100.00").await;
    owner
        .patch(&sku_path(&service), json!({"till_no_stock_required": true}))
        .await
        .expect(200);

    let open = basket(&owner, &showroom).await;
    let lines = [
        line(id(&kit), 3, "0"),
        line(id(&service), 2, "0"),
        line(&part, 1, "0"),
    ];
    let filled = fill_basket(&owner, &open, &lines, &[]).await;
    assert_eq!(
        reservations(&app, text(&filled["id"])),
        reserved([(&part, 1)])
    );
}

/// Python starts both replaces at once on sessions of their own. Here the showroom's row is
/// held until both requests wait, so they always overlap. The test's lock is stronger than the
/// basket's own `FOR NO KEY UPDATE` and says nothing about which one the app should take.
#[actix_web::test]
async fn test_last_unit_race_has_exactly_one_winner() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let sku = stocked_with(&owner, "RACE-EXISTING", &showroom, 1).await;
    let racer = app.staff("racer@example.com", "till").await;
    let (first, second) = (
        basket(&owner, &showroom).await,
        basket(&racer, &showroom).await,
    );
    let one = [line(&sku, 1, "0")];

    let showroom_row = "SELECT id FROM locations WHERE id = $1::uuid";
    let mut held = RowLock::hold(&app, showroom_row, &showroom);
    let release = async {
        held.wait_for_waiting(2).await;
        held.release();
    };
    let (mine, theirs, ()) = join3(
        put_basket(&owner, &first, basket_body(&first, &one)),
        put_basket(&racer, &second, basket_body(&second, &one)),
        release,
    )
    .await;
    let (won, lost) = if mine.status() == 200 {
        (mine, theirs)
    } else {
        (theirs, mine)
    };
    won.expect(200);
    assert_eq!(lost.expect(409)["detail"]["code"], "stock_reserved");
    let total = app.value(
        "SELECT to_jsonb(sum(qty)) AS value FROM stock_reservations WHERE team_id = $1::uuid",
        &[&app.team_id().to_string()],
    );
    assert_eq!(total, 1);
}

/// Different showroom rows cannot serialize these requests. Hold the legacy SKU advisory
/// lock until both requests are queued, so the result does not depend on scheduler timing.
#[actix_web::test]
async fn test_two_showrooms_serialize_the_last_unit_on_the_sku_lock() {
    use firstout_backend::domain::stock_reservations::sku_lock_key;
    use uuid::Uuid;

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let first = app.location_id(&owner, "Bedfordview").await;
    let second = owner
        .post(
            "/api/v1/locations",
            json!({"name": "Second showroom", "type": "showroom"}),
        )
        .await
        .expect(201);
    let second = text(&second["id"]);
    let sku = stocked_with(&owner, "RACE-TWO-SHOWROOMS", &first, 1).await;
    let cashier = app.staff("other-showroom@example.com", "till").await;
    let (mine, theirs) = (basket(&owner, &first).await, basket(&cashier, second).await);
    let one = [line(&sku, 1, "0")];

    let key = sku_lock_key(app.team_id(), Uuid::parse_str(&sku).unwrap()).to_string();
    let mut held = RowLock::hold_as_written(&app, "SELECT pg_advisory_xact_lock($1::bigint)", &key);
    let release = async {
        held.wait_for_waiting(2).await;
        held.release();
    };
    let (left, right, ()) = join3(
        put_basket(&owner, &mine, basket_body(&mine, &one)),
        put_basket(&cashier, &theirs, basket_body(&theirs, &one)),
        release,
    )
    .await;
    let (winner, loser, winning_location) = if left.status() == 200 {
        (left, right, first.as_str())
    } else {
        (right, left, second)
    };
    assert_eq!(winner.expect(200)["location_id"], winning_location);
    let detail = &loser.expect(409)["detail"];
    assert_eq!(detail["code"], "stock_reserved");
    assert_eq!(detail["available"], 0);
    assert_eq!(detail["blocking"]["location_id"], winning_location);
    assert_eq!(detail["basket"]["lines"], json!([]));
}
