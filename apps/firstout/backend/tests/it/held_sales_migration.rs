//! Held baskets under the restricted role: isolation, the showroom lock, and one winner.

use std::time::Duration;

use diesel::{
    QueryableByName, RunQueryDsl, sql_query,
    sql_types::{BigInt, Text},
};
use serde_json::json;
use uuid::Uuid;

use crate::support::{
    TestApp,
    factories::{
        concurrency::RowLock,
        rows::{business_with_owner, insert},
        skus::insert_sku,
    },
};

#[derive(QueryableByName)]
struct Count {
    #[diesel(sql_type = BigInt)]
    count: i64,
}

/// How many rows the app's own role sees in a business.
fn visible(app: &TestApp, team: Uuid, table: &str) -> i64 {
    app.state()
        .tx(Some(team), |tx| {
            let row: Count =
                sql_query(format!("SELECT count(*) FROM {table}")).get_result(&mut **tx)?;
            Ok(row.count)
        })
        .unwrap()
}

#[actix_web::test]
async fn test_migrated_held_sales_respect_rls_and_serialize_concurrent_consumption() {
    let app = TestApp::new().await;
    let protected = app.rows(
        "SELECT c.relname, c.relrowsecurity, c.relforcerowsecurity, p.polname
         FROM pg_class c JOIN pg_policy p ON p.polrelid = c.oid
         WHERE c.relname IN ('held_sales', 'held_sale_operations') ORDER BY c.relname",
        &[],
    );
    let table = |name: &str| {
        json!({"relname": name, "relrowsecurity": true, "relforcerowsecurity": true,
               "polname": "organisation_isolation"})
    };
    assert_eq!(
        protected,
        [table("held_sale_operations"), table("held_sales")]
    );

    let a = app.team_id();
    let (b, other_owner) = business_with_owner(&app, "held-sales");
    let showroom = |team: &str| {
        insert(
            &app,
            "locations",
            json!({"team_id": team, "name": "Synthetic showroom", "type": "showroom", "is_archived": false}),
        )
    };
    let (showroom_a, showroom_b) = (showroom(&a.to_string()), showroom(&b));
    let b: Uuid = b.parse().unwrap();
    let sku = insert_sku(&app, "LOCK-SKU");
    let lines = json!([{"sku_id": sku, "qty": 1, "discount_percent": "0",
                        "sku_name": "Lock SKU", "sku_code": "LOCK-SKU"}]);
    let hold = |location: &str| {
        let id = Uuid::new_v4().to_string();
        let held = sql_query(
            "INSERT INTO held_sales (id, location_id, customer_name, held_by_name, expires_at, linked_pick_ids, lines)
             VALUES ($1::uuid, $2::uuid, 'Walk-in customer', 'Synthetic cashier', now() + interval '1 hour', '{}', $3::jsonb)",
        )
        .bind::<Text, _>(&id)
        .bind::<Text, _>(location)
        .bind::<Text, _>(lines.to_string())
        .execute(&mut app.admin());
        held.map(|_| id)
    };
    let held_id = hold(&showroom_a).unwrap();
    // The showroom of another business.
    let foreign = hold(&showroom_b).unwrap_err().to_string();
    assert!(
        foreign.contains("fk_held_sales_showroom_tenant"),
        "{foreign}"
    );

    // Raw SQL has no tenant filter of ours. The database must still hide the basket.
    assert_eq!(visible(&app, a, "held_sales"), 1);
    assert_eq!(visible(&app, b, "held_sales"), 0);
    let unknown = other_owner
        .get(&format!("/api/v1/till/held-sales?location_id={showroom_a}"))
        .await;
    assert_eq!(unknown.status(), 404, "{}", unknown.text());
    assert_eq!(unknown.detail(), "Showroom not found");

    // Two colleagues want the same basket. Both must wait for the showroom, which someone
    // holds with the lock they need themselves: FOR NO KEY UPDATE. The weak lock of a foreign
    // key, held until the end, must not stop them.
    let lock = |strength: &str| {
        let query = format!("SELECT id FROM locations WHERE id = $1::uuid FOR {strength}");
        RowLock::hold_as_written(&app, &query, &showroom_a)
    };
    let reference = lock("KEY SHARE");
    let mut mutation = lock("NO KEY UPDATE");
    let consume = async |email: &str| {
        let body = json!({"location_id": showroom_a, "operation_id": Uuid::new_v4(), "version": 1});
        let cashier = app.sign_in(email).await;
        cashier
            .post(&format!("/api/v1/till/held-sales/{held_id}/resume"), body)
            .await
    };
    let both = async {
        let consumed =
            futures_util::future::join(consume("owner@example.com"), consume("till@example.com"));
        let (first, second) = actix_web::rt::time::timeout(Duration::from_secs(30), consumed)
            .await
            .expect("a foreign key's lock must not block a held sale");
        [first, second]
    };
    let release = async {
        mutation.wait_for_waiting(2).await;
        mutation.release();
    };
    let (mut answers, ()) = futures_util::future::join(both, release).await;
    reference.release();
    answers.sort_by_key(|answer| answer.status());
    assert_eq!(
        answers[0].expect(200),
        json!({"resumed_id": held_id, "held_current_id": null})
    );
    let refused = answers[1].expect(409);
    assert_eq!(
        refused["detail"],
        json!({"code": "held_resume_target_changed",
               "message": "This sale is no longer held in this showroom"})
    );
    assert_eq!(visible(&app, a, "held_sales"), 0);
    assert_eq!(visible(&app, a, "held_sale_operations"), 1);
    assert_eq!(visible(&app, b, "held_sale_operations"), 0);
}
