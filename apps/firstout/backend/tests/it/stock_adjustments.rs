//! V2-S3 stock adjustments.

use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{
        accounts::{balance, balances},
        rows::{create, insert},
        skus::sku,
        stock::on_hand_at,
    },
};

async fn sku_with_opening(
    client: &Client,
    suffix: &str,
    location_id: &str,
    quantity: i64,
) -> Value {
    sku(&format!("ADJ-{suffix}-REF"))
        .opening(location_id, quantity)
        .create(client)
        .await
}

#[actix_web::test]
async fn adjustment_line_checks_original_decimal_digits() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location = app.location_id(&owner, "Kramerville").await;
    let product = sku_with_opening(&owner, "EXACT", &location, 1).await;
    let draft = create(
        &owner,
        "adjustments",
        json!({"location_id": location, "reason": "opening"}),
    )
    .await;
    let path = format!("/api/v1/adjustments/{draft}/lines");
    for (delta, kind, message, context) in [
        (
            "0.01000000000000000000000000001",
            "decimal_max_digits",
            "Decimal input should have no more than 14 digits in total",
            json!({"max_digits":14}),
        ),
        (
            "1000000000000000000000000001e-29",
            "decimal_max_digits",
            "Decimal input should have no more than 14 digits in total",
            json!({"max_digits":14}),
        ),
        (
            "1e-40",
            "decimal_max_digits",
            "Decimal input should have no more than 14 digits in total",
            json!({"max_digits":14}),
        ),
        (
            "1e-14",
            "decimal_max_places",
            "Decimal input should have no more than 4 decimal places",
            json!({"decimal_places":4}),
        ),
        (
            "12345678901",
            "decimal_whole_digits",
            "Decimal input should have no more than 10 digits before the decimal point",
            json!({"whole_digits":10}),
        ),
    ] {
        let body = json!({"sku_id": product["id"], "qty_delta": delta, "unit_cost_zar": "1.00"});
        assert_eq!(
            owner.post(&path, body).await.expect(422),
            json!({"detail": [{
                "type": kind, "loc": ["body", "qty_delta"], "msg": message,
                "input": delta, "ctx": context
            }]}),
            "{delta}"
        );
    }
    let negative_cost = json!({
        "sku_id": product["id"], "qty_delta": 1, "unit_cost_zar": "-1e-40"
    });
    assert_eq!(
        owner.post(&path, negative_cost).await.expect(422),
        json!({"detail": [{
            "type": "greater_than", "loc": ["body", "unit_cost_zar"],
            "msg": "Input should be greater than 0", "input": "-1e-40", "ctx": {"gt": 0}
        }]})
    );
    let body = json!({
        "sku_id": product["id"], "qty_delta": "10000000000000000000000000000e-30",
        "unit_cost_zar": "1.00"
    });
    let line = owner.post(&path, body).await.expect(201);
    assert_eq!(line["new_qty"].as_f64(), Some(1.01));
}

#[actix_web::test]
async fn test_opening_increase_posts_inventory_and_equity() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location_id = app.location_id(&owner, "Kramerville").await;
    let item = sku_with_opening(&owner, "OPEN", &location_id, 5).await;
    let sku_id = item["id"].as_str().unwrap();
    let (stock, equity) = (balance(&owner, "1300").await, balance(&owner, "3000").await);

    let created = owner
        .post(
            "/api/v1/adjustments",
            json!({"location_id": location_id, "reason": "opening"}),
        )
        .await
        .expect(201);
    assert_eq!(created["location_name"], "Kramerville");
    assert_eq!(created["status"], "draft");
    let path = format!("/api/v1/adjustments/{}", created["id"].as_str().unwrap());

    let line = owner
        .post(
            &format!("{path}/lines"),
            json!({"sku_id": sku_id, "qty_delta": 2, "unit_cost_zar": "100.00"}),
        )
        .await
        .expect(201);
    assert_eq!(line["our_ref"], item["our_ref"]);
    assert_eq!(line["name"], item["name"]);
    assert_eq!(line["current_qty"].as_f64(), Some(5.0));
    assert_eq!(line["new_qty"].as_f64(), Some(7.0));

    let completed = owner
        .post(&format!("{path}/complete"), Value::Null)
        .await
        .expect(200);
    assert_eq!(completed["status"], "completed");
    assert_eq!(on_hand_at(&owner, sku_id, &location_id).await, Some(7.0));

    let after = balances(&owner).await;
    assert!(
        after.contains(&("1300".into(), "200.00".into())),
        "{after:?}"
    );
    assert!(
        after.contains(&("3000".into(), "-200.00".into())),
        "{after:?}"
    );
    assert!(balance(&owner, "1300").await > stock);
    assert!(balance(&owner, "3000").await < equity);
}

#[actix_web::test]
async fn test_damage_decrease_posts_cogs_and_inventory() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location_id = app.location_id(&owner, "Kramerville").await;
    let item = sku_with_opening(&owner, "DMG", &location_id, 5).await;
    let sku_id = item["id"].as_str().unwrap();
    let (cost, stock) = (balance(&owner, "5000").await, balance(&owner, "1300").await);

    let draft = json!({"location_id": location_id, "reason": "damage"});
    let path = format!(
        "/api/v1/adjustments/{}",
        create(&owner, "adjustments", draft).await
    );
    let line = json!({"sku_id": sku_id, "qty_delta": -2});
    owner.post(&format!("{path}/lines"), line).await.expect(201);
    owner
        .post(&format!("{path}/complete"), Value::Null)
        .await
        .expect(200);
    assert_eq!(on_hand_at(&owner, sku_id, &location_id).await, Some(3.0));

    let after = balances(&owner).await;
    assert!(
        after.contains(&("5000".into(), "200.00".into())),
        "{after:?}"
    );
    assert!(
        after.contains(&("1300".into(), "-200.00".into())),
        "{after:?}"
    );
    assert!(balance(&owner, "5000").await > cost);
    assert!(balance(&owner, "1300").await < stock);
}

#[actix_web::test]
async fn test_mixed_legacy_draft_keeps_relationship_effect_order() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location = app.location_id(&owner, "Kramerville").await;
    let product = sku_with_opening(&owner, "MIXED", &location, 1).await;
    let sku = product["id"].as_str().unwrap();
    let draft = create(
        &owner,
        "adjustments",
        json!({"location_id": location, "reason": "count_fix"}),
    )
    .await;
    // The relationship reads these in insertion order on the isolated legacy database.
    // The imported timestamps differ. Sorting by them overdraws the one unit on hand.
    for (delta, cost, created_at) in [(3, "40.00", "2026-01-02"), (-2, "100.00", "2026-01-01")] {
        insert(
            &app,
            "stock_adjustment_lines",
            json!({
                "adjustment_id": draft, "sku_id": sku, "qty_delta": delta,
                "unit_cost_zar": cost, "created_at": created_at,
            }),
        );
    }
    let completed = owner
        .post(
            &format!("/api/v1/adjustments/{draft}/complete"),
            Value::Null,
        )
        .await
        .expect(200);
    assert_eq!(completed["status"], "completed");
    assert_eq!(on_hand_at(&owner, sku, &location).await, Some(2.0));
    let remaining_cost = app.value("SELECT to_jsonb(unit_cost_zar::text) AS value FROM location_stock WHERE sku_id = $1::uuid AND location_id = $2::uuid", &[sku, &location]);
    assert_eq!(remaining_cost, "55.0000");
}

#[actix_web::test]
async fn test_in_progress_stocktake_blocks_create() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location_id = app.location_id(&owner, "Kramerville").await;
    sku_with_opening(&owner, "LOCK", &location_id, 2).await;
    create(&owner, "stocktakes", json!({"location_id": location_id})).await;

    let refused = owner
        .post(
            "/api/v1/adjustments",
            json!({"location_id": location_id, "reason": "count_fix"}),
        )
        .await;
    assert_eq!(refused.status(), 409);
    assert_eq!(refused.json()["detail"], "Location is locked for stocktake");
}

#[actix_web::test]
async fn test_cancel_draft_leaves_stock_and_books_unchanged() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location_id = app.location_id(&owner, "Kramerville").await;
    let item = sku_with_opening(&owner, "CAN", &location_id, 6).await;
    let sku_id = item["id"].as_str().unwrap();
    let quantity = on_hand_at(&owner, sku_id, &location_id).await;
    let books = balances(&owner).await;

    let draft = json!({"location_id": location_id, "reason": "theft"});
    let path = format!(
        "/api/v1/adjustments/{}",
        create(&owner, "adjustments", draft).await
    );
    let line = json!({"sku_id": sku_id, "qty_delta": -1});
    owner.post(&format!("{path}/lines"), line).await.expect(201);
    let cancelled = owner
        .post(&format!("{path}/cancel"), Value::Null)
        .await
        .expect(200);
    assert_eq!(cancelled["status"], "cancelled");
    assert_eq!(on_hand_at(&owner, sku_id, &location_id).await, quantity);
    assert_eq!(balances(&owner).await, books);
}

#[actix_web::test]
async fn test_complete_with_no_lines_is_rejected() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location_id = app.location_id(&owner, "Kramerville").await;
    let draft = json!({"location_id": location_id, "reason": "write_off"});
    let id = create(&owner, "adjustments", draft).await;
    let completed = owner
        .post(&format!("/api/v1/adjustments/{id}/complete"), Value::Null)
        .await;
    assert_eq!(completed.status(), 400);
}

#[actix_web::test]
async fn raw_stock_quantity_numbers_validate_before_writing() {
    #[derive(serde::Deserialize)]
    struct WireFault<'a> {
        #[serde(borrow)]
        input: &'a serde_json::value::RawValue,
    }
    #[derive(serde::Deserialize)]
    struct WireReply<'a> {
        #[serde(borrow)]
        detail: Vec<WireFault<'a>>,
    }

    fn assert_bad_quantity(response: &crate::support::Response, literal: &str) {
        let mut body = response.expect(422);
        let input = body["detail"][0]
            .as_object_mut()
            .unwrap()
            .remove("input")
            .unwrap();
        assert!(input.is_number(), "expected a numeric input echo: {input}");
        assert_eq!(
            body,
            json!({"detail": [{
                "type":"decimal_max_digits", "loc":["body","qty_delta"],
                "msg":"Decimal input should have no more than 14 digits in total",
                "ctx":{"max_digits":14}
            }]})
        );
        let wire: WireReply<'_> = serde_json::from_slice(response.bytes()).unwrap();
        assert_eq!(wire.detail[0].input.get(), literal);
    }

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location = app.location_id(&owner, "Kramerville").await;
    let product = sku_with_opening(&owner, "RAW-QTY", &location, 1).await;
    let sku_id = product["id"].as_str().unwrap();
    let draft = create(
        &owner,
        "adjustments",
        json!({"location_id": location, "reason": "opening"}),
    )
    .await;
    let path = format!("/api/v1/adjustments/{draft}");
    let lines = format!("{path}/lines");
    let send = async |delta: &str| {
        let body = format!(r#"{{"sku_id":"{sku_id}","qty_delta":{delta},"unit_cost_zar":1}}"#);
        owner
            .request(actix_web::http::Method::POST, &lines)
            .bytes("application/json", body.into_bytes())
            .send()
            .await
    };

    for (token, echoed) in [
        ("114.75999999999999", "114.75999999999999"),
        ("1.1475999999999999e2", "114.75999999999999"),
        ("18446744073709551617", "18446744073709551617"),
    ] {
        assert_bad_quantity(&send(token).await, echoed);
    }
    assert_eq!(owner.get(&path).await.expect(200)["lines"], json!([]));

    let added = send("11476e-2").await.expect(201);
    assert_eq!(added["qty_delta"].as_f64(), Some(114.76));
    let line_id = added["id"].as_str().unwrap();
    let line = format!("{lines}/{line_id}");
    for literal in ["114.75999999999999", "18446744073709551617"] {
        let body = format!(r#"{{"qty_delta":{literal},"unit_cost_zar":2}}"#);
        let refused = owner
            .request(actix_web::http::Method::PATCH, &line)
            .bytes("application/json", body.into_bytes())
            .send()
            .await;
        assert_bad_quantity(&refused, literal);
    }
    let unchanged = owner.get(&path).await.expect(200);
    assert_eq!(unchanged["lines"][0]["qty_delta"].as_f64(), Some(114.76));
    assert_eq!(unchanged["lines"][0]["unit_cost_zar"], "1.0000");

    let edited = owner
        .request(actix_web::http::Method::PATCH, &line)
        .bytes("application/json", br#"{"qty_delta":1147599e-4}"#.to_vec())
        .send()
        .await
        .expect(200);
    assert_eq!(edited["qty_delta"].as_f64(), Some(114.7599));
}

#[actix_web::test]
async fn raw_stock_cost_numbers_round_from_the_python_float() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location = app.location_id(&owner, "Kramerville").await;
    let product = sku_with_opening(&owner, "RAW-COST", &location, 1).await;
    let sku_id = product["id"].as_str().unwrap();
    let draft = create(
        &owner,
        "adjustments",
        json!({"location_id": location, "reason": "opening"}),
    )
    .await;
    let path = format!("/api/v1/adjustments/{draft}");
    let lines = format!("{path}/lines");
    let body =
        format!(r#"{{"sku_id":"{sku_id}","qty_delta":1,"unit_cost_zar":0.10004999999999999}}"#);
    let added = owner
        .request(actix_web::http::Method::POST, &lines)
        .bytes("application/json", body.into_bytes())
        .send()
        .await
        .expect(201);
    let line_id = added["id"].as_str().unwrap();
    let line = format!("{lines}/{line_id}");
    let cost = async || owner.get(&path).await.expect(200)["lines"][0]["unit_cost_zar"].clone();
    assert_eq!(cost().await, "0.1000");

    for (token, expected) in [("0.10005", "0.1001"), ("1.0004999999999999e-1", "0.1000")] {
        let body = format!(r#"{{"unit_cost_zar":{token}}}"#);
        owner
            .request(actix_web::http::Method::PATCH, &line)
            .bytes("application/json", body.into_bytes())
            .send()
            .await
            .expect(200);
        assert_eq!(cost().await, expected, "{token}");
    }

    let literal = br#"{"unit_cost_zar":{"$serde_json::private::Number":"0.10005"}}"#;
    let refused = owner
        .request(actix_web::http::Method::PATCH, &line)
        .bytes("application/json", literal.to_vec())
        .send()
        .await
        .expect(422);
    assert_eq!(refused["detail"][0]["type"], "decimal_type");
    assert_eq!(
        refused["detail"][0]["input"],
        json!({"$serde_json::private::Number":"0.10005"})
    );
    assert_eq!(cost().await, "0.1000");
}
