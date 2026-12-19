//! Stock leaves the default bin first and then the others, in one step.

use std::time::Duration;

use rust_decimal::Decimal;
use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{
        accounts::balance,
        concurrency::RowLock,
        rows::create,
        skus::sku,
        stock::{add_receipt, inventory_location},
        values::decimal,
    },
};

async fn create_bin(client: &Client, location_id: &str, row: &str) -> String {
    create(
        client,
        &format!("locations/{location_id}/bins"),
        json!({"row_code": row, "bay": 1, "level": 1}),
    )
    .await
}

/// A damage adjustment with these lines, ready to complete. Returns the path to complete it.
async fn damage(client: &Client, location_id: &str, sku_id: &str, deltas: &[i64]) -> String {
    let draft = json!({"location_id": location_id, "reason": "damage"});
    let path = format!(
        "/api/v1/adjustments/{}",
        create(client, "adjustments", draft).await
    );
    for delta in deltas {
        let line = json!({"sku_id": sku_id, "qty_delta": delta});
        client
            .post(&format!("{path}/lines"), line)
            .await
            .expect(201);
    }
    format!("{path}/complete")
}

/// What is on hand at the location, and every bin that holds some.
async fn stock(client: &Client, sku_id: &str, location_id: &str) -> (f64, Vec<(String, f64)>) {
    let place = inventory_location(client, sku_id, location_id).await;
    let bins = place["bins"].as_array().unwrap().iter();
    let bins = bins.map(|bin| {
        let code = bin["code"].as_str().unwrap().to_owned();
        (code, bin["on_hand"].as_f64().unwrap())
    });
    (place["on_hand"].as_f64().unwrap(), bins.collect())
}

#[actix_web::test]
async fn test_damage_uses_default_then_other_bins_in_code_order() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location_id = app.location_id(&owner, "Kramerville").await;
    let item = sku("ADJ-MULTI-BIN-REF")
        .opening(&location_id, 2)
        .create(&owner)
        .await;
    let sku_id = item["id"].as_str().unwrap();
    // Create and stock B first so insertion order differs from allocation order.
    for (row, quantity) in [("B", "5"), ("A", "3")] {
        let bin_id = create_bin(&owner, &location_id, row).await;
        add_receipt(&app, sku_id, &location_id, Some(&bin_id), quantity, "200");
    }

    let complete = damage(&owner, &location_id, sku_id, &[-6]).await;
    let (cost, inventory) = (balance(&owner, "5000").await, balance(&owner, "1300").await);
    owner.post(&complete, Value::Null).await.expect(200);

    let left = stock(&owner, sku_id, &location_id).await;
    assert_eq!(left, (4.0, vec![("B-01-1".to_owned(), 4.0)]));
    let place = inventory_location(&owner, sku_id, &location_id).await;
    assert_eq!(decimal(&place["unit_cost_zar"]), Decimal::from(180));
    assert_eq!(balance(&owner, "5000").await - cost, Decimal::from(1080));
    assert_eq!(
        balance(&owner, "1300").await - inventory,
        Decimal::from(-1080)
    );
}

/// Python calls `StockMovementService` here. The same movements through damage adjustments:
/// one that takes 3 and then 2, which fails half-way, and two that take 3 at once.
#[actix_web::test]
async fn test_multibin_outgoing_rolls_back_and_serializes() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location_id = app.location_id(&owner, "Kramerville").await;
    let item = sku("RACE-EXISTING").create(&owner).await;
    let sku_id = item["id"].as_str().unwrap();
    for (row, quantity) in [("A", "1.25"), ("B", "2.75")] {
        let bin_id = create_bin(&owner, &location_id, row).await;
        add_receipt(&app, sku_id, &location_id, Some(&bin_id), quantity, "40");
        if row == "A" {
            // The stock remains on hand after its bin is archived.
            owner
                .patch(
                    &format!("/api/v1/locations/{location_id}/bins/{bin_id}"),
                    json!({"is_archived": true}),
                )
                .await
                .expect(200);
        }
    }
    let before = balance(&owner, "5000").await;

    let too_much = damage(&owner, &location_id, sku_id, &[-3, -2]).await;
    let refused = owner.post(&too_much, Value::Null).await;
    assert_eq!(refused.status(), 409, "{}", refused.text());
    assert_eq!(refused.json()["detail"], "Insufficient on-hand quantity");
    let untouched = vec![("A-01-1".to_owned(), 1.25), ("B-01-1".to_owned(), 2.75)];
    assert_eq!(stock(&owner, sku_id, &location_id).await, (4.0, untouched));
    assert_eq!(balance(&owner, "5000").await, before);

    let first = damage(&owner, &location_id, sku_id, &[-3]).await;
    let second = damage(&owner, &location_id, sku_id, &[-3]).await;
    // Both are under way before either can take the stock.
    let mut lock = RowLock::hold(
        &app,
        "SELECT id FROM location_stock WHERE sku_id = $1::uuid",
        sku_id,
    );
    let contender = |path: String| {
        let client = owner.clone();
        actix_web::rt::spawn(async move { client.post(&path, Value::Null).await })
    };
    let contenders = (contender(first), contender(second));
    lock.wait_for_waiting(2).await;
    lock.release();
    let outcomes = actix_web::rt::time::timeout(Duration::from_secs(15), async {
        [contenders.0.await.unwrap(), contenders.1.await.unwrap()]
    })
    .await
    .unwrap();
    let mut statuses = outcomes.each_ref().map(|outcome| outcome.status());
    statuses.sort_unstable();
    assert_eq!(statuses, [200, 409]);
    let loser = outcomes.iter().find(|outcome| outcome.status() == 409);
    assert_eq!(
        loser.unwrap().json()["detail"],
        "Insufficient on-hand quantity"
    );
    // The winner booked three at R40, once.
    assert_eq!(balance(&owner, "5000").await - before, Decimal::from(120));
    let left = stock(&owner, sku_id, &location_id).await;
    assert_eq!(left, (1.0, vec![("B-01-1".to_owned(), 1.0)]));
}
