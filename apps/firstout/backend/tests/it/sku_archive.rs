//! SKU lifecycle through the shared signed workspace against real PostgreSQL.

use actix_web::http::Method;
use diesel::connection::SimpleConnection;
use firstout_backend::application::sku_archive;
use futures_util::future::join;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, OWNER_EMAIL, TestApp,
    factories::{
        concurrency::RowLock,
        customers::customer,
        purchasing::create_supplier,
        record_workspace::{execute, prepare, query},
        rows::{column, insert, insert_all, owner_id},
        skus::{id, opening_sku, priced_sku, sku, sku_path},
        values::dec,
    },
};

async fn prepared(client: &Client, record: &Value, action: &str) -> Value {
    let body = json!({"ids": [record["id"]], "action": action});
    prepare(client, "skus", body).await
}

/// Archives or restores a SKU that nothing blocks.
async fn apply(client: &Client, record: &Value, action: &str) {
    let prepared = prepared(client, record, action).await;
    assert_eq!(prepared["eligible_count"], 1, "{prepared}");
    let result = execute(client, "skus", &prepared).await;
    assert_eq!(result["succeeded"], json!([record["id"]]), "{result}");
    assert_eq!(result["failed"], json!([]), "{result}");
}

async fn is_archived(client: &Client, record: &Value) -> bool {
    let sku = client.get(&sku_path(record)).await.expect(200);
    sku["is_archived"].as_bool().unwrap()
}

fn recipe(components: &[(&Value, Value)]) -> Value {
    let lines: Vec<Value> = components
        .iter()
        .map(|(sku, quantity)| json!({"component_sku_id": sku["id"], "qty": quantity}))
        .collect();
    json!({"lines": lines})
}

fn bom_path(record: &Value) -> String {
    format!("{}/bom", sku_path(record))
}

/// Recipe rows an old import left, which the API would refuse.
fn imported_edge(app: &TestApp, parent: &Value, component: &Value) {
    insert(
        app,
        "sku_bom_lines",
        json!({"parent_sku_id": parent["id"], "component_sku_id": component["id"], "qty": 1}),
    );
}

async fn skus(owner: &Client, prefix: &str, count: usize) -> Vec<Value> {
    let mut created = Vec::new();
    for index in 0..count {
        created.push(sku(&format!("{prefix}-{index}")).create(owner).await);
    }
    created
}

fn warnings(prepared: &Value) -> Vec<&str> {
    let warnings = prepared["eligible"][0]["warnings"].as_array();
    let warnings = warnings.unwrap_or_else(|| panic!("not eligible: {prepared}"));
    warnings.iter().map(|text| text.as_str().unwrap()).collect()
}

#[track_caller]
fn assert_warns(prepared: &Value, part: &str) {
    let warnings = warnings(prepared);
    assert!(
        warnings.iter().any(|warning| warning.contains(part)),
        "no {part:?} in {warnings:?}"
    );
}

#[track_caller]
fn assert_changed_after_review(result: &Value) {
    assert_eq!(result["succeeded"], json!([]));
    let reason = result["failed"][0]["reason"].as_str().unwrap();
    assert!(reason.contains("changed after review"), "{reason}");
}

#[track_caller]
fn assert_blocked(prepared: &Value, part: &str) {
    assert_eq!(prepared["blocked_count"], 1);
    let reason = prepared["blocked"][0]["reason"].as_str().unwrap();
    assert!(reason.contains(part), "{reason}");
}

#[actix_web::test]
async fn test_active_kit_blocks_component_then_restore_requires_active_components() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let parent = sku("ARCHIVE-KIT").create(&owner).await;
    let child = sku("ARCHIVE-COMP").create(&owner).await;
    let quarter = recipe(&[(&child, json!("0.25"))]);
    owner.put(&bom_path(&parent), quarter).await.expect(200);
    let blocked = prepared(&owner, &child, "archive").await;
    assert_eq!(blocked["blocked_count"], 1);
    let dependency = &blocked["blocked"][0]["dependencies"][0];
    assert_eq!(dependency["id"], parent["id"]);

    apply(&owner, &parent, "archive").await;
    assert!(!is_archived(&owner, &child).await);
    let lines = owner.get(&bom_path(&parent)).await.json();
    assert_eq!(lines[0]["qty"], 0.25);
    apply(&owner, &child, "archive").await;
    let blocked = prepared(&owner, &parent, "restore").await;
    assert_eq!(blocked["blocked_count"], 1);
    let dependency = &blocked["blocked"][0]["dependencies"][0];
    assert_eq!(dependency["id"], child["id"]);
    apply(&owner, &child, "restore").await;
    apply(&owner, &parent, "restore").await;
}

#[actix_web::test]
async fn test_archived_sku_edits_photo_recipe_and_delete_are_denied() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let record = sku("ARCHIVE-READONLY").create(&owner).await;
    apply(&owner, &record, "archive").await;
    let path = sku_path(&record);
    let renamed = owner.patch(&path, json!({"name": "Changed"})).await;
    assert_eq!(renamed.status(), 409);
    let restored = owner.patch(&path, json!({"is_archived": false})).await;
    assert_eq!(restored.status(), 422);
    let photo = owner
        .request(Method::POST, &format!("{path}/photo"))
        .multipart(&[], &[("photo", "a.jpg", "image/jpeg", b"invalid")])
        .send()
        .await;
    assert_eq!(photo.status(), 409);
    let emptied = owner.put(&bom_path(&record), json!({"lines": []})).await;
    assert_eq!(emptied.status(), 409);
    assert_eq!(owner.delete(&path).await.status(), 409);
}

#[actix_web::test]
async fn test_online_publication_and_active_offer_block_archive() {
    for online in [
        "storefront_published = true",
        "made_to_order_capacity = 2, made_to_order_lead_time_min_days = 7,
         made_to_order_lead_time_max_days = 14, made_to_order_offer_id = gen_random_uuid(),
         made_to_order_expires_at = now() + interval '1 day'",
    ] {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let record = sku("ARCHIVE-ONLINE").create(&owner).await;
        let publish = format!("UPDATE skus SET {online} WHERE id = $1::uuid");
        app.sql(&publish, &[id(&record)]);
        let prepared = prepared(&owner, &record, "archive").await;
        assert_eq!(prepared["eligible_count"], 0, "{online}");
        assert_blocked(&prepared, "online shop");
        assert_eq!(column(&app, "skus", "is_archived", id(&record)), "false");
    }
}

#[actix_web::test]
async fn test_publish_flag_blocks_archive_only_while_auto_publish_is_off() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let record = sku("ARCHIVE-AUTO").create(&owner).await;
    app.sql(
        "UPDATE skus SET storefront_published = true WHERE id = $1::uuid",
        &[id(&record)],
    );
    let blocked = prepared(&owner, &record, "archive").await;
    assert_eq!(blocked["blocked_count"], 1);
    let automatic = app
        .reconfigured(|config| config.ops_commerce_auto_publish_enabled = true)
        .await
        .with_bearer(&app.token_for(OWNER_EMAIL).sign());
    let allowed = prepared(&automatic, &record, "archive").await;
    assert_eq!(allowed["eligible_count"], 1);
    assert_eq!(allowed["blocked_count"], 0);
}

#[actix_web::test]
async fn test_new_kit_dependency_after_preflight_requires_fresh_preview() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let component = sku("ARCHIVE-STALE-COMP").create(&owner).await;
    let parent = sku("ARCHIVE-STALE-KIT").create(&owner).await;
    let reviewed = prepared(&owner, &component, "archive").await;
    let lines = recipe(&[(&component, json!(1))]);
    owner.put(&bom_path(&parent), lines).await.expect(200);
    let result = execute(&owner, "skus", &reviewed).await;
    assert_changed_after_review(&result);
    assert!(!is_archived(&owner, &component).await);
}

#[actix_web::test]
async fn test_stock_changed_after_preflight_is_not_silently_acknowledged() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let record = sku("ARCHIVE-STALE-STOCK")
        .with(
            "opening_location_id",
            app.location_id(&owner, "Bedfordview").await,
        )
        .with("opening_qty", "1.25")
        .with("opening_unit_cost_zar", "40")
        .create(&owner)
        .await;
    let reviewed = prepared(&owner, &record, "archive").await;
    app.sql(
        "UPDATE location_stock SET on_hand = 2.5001 WHERE sku_id = $1::uuid",
        &[id(&record)],
    );
    let result = execute(&owner, "skus", &reviewed).await;
    assert_changed_after_review(&result);
    let fresh = prepared(&owner, &record, "archive").await;
    assert_warns(&fresh, "2.5001 at Bedfordview");
}

#[actix_web::test]
async fn test_bom_cannot_add_archived_component_or_create_nested_kit() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let parent = sku("ARCHIVE-NEW-PARENT").create(&owner).await;
    let component = sku("ARCHIVE-NEW-COMP").create(&owner).await;
    let third = sku("ARCHIVE-NEW-THIRD").create(&owner).await;
    apply(&owner, &component, "archive").await;
    let with_component = recipe(&[(&component, json!(1))]);
    let archived = owner.put(&bom_path(&parent), with_component.clone()).await;
    assert_eq!(archived.status(), 409);
    apply(&owner, &component, "restore").await;
    let with_third = recipe(&[(&third, json!(1))]);
    owner
        .put(&bom_path(&component), with_third)
        .await
        .expect(200);
    let nested = owner.put(&bom_path(&parent), with_component).await;
    assert_eq!(nested.status(), 400);
}

#[actix_web::test]
async fn test_imported_nested_graph_fails_closed_without_touching_recipes() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let records = skus(&owner, "ARCHIVE-CORRUPT", 3).await;
    imported_edge(&app, &records[0], &records[1]);
    imported_edge(&app, &records[1], &records[2]);
    let prepared = prepared(&owner, &records[0], "archive").await;
    assert_blocked(&prepared, "Nested or cyclic");
    let lines = owner.get(&bom_path(&records[0])).await.json();
    assert_eq!(lines.as_array().unwrap().len(), 1);
}

#[actix_web::test]
async fn test_foreign_sku_is_unavailable_to_workspace() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let team_id = app.add_team("sku-archive");
    let foreign = insert(
        &app,
        "skus",
        json!({
            "team_id": team_id,
            "our_ref": "ARCHIVE-FOREIGN",
            "our_barcode": "ARCHIVE-FOREIGN",
            "name": "Other org private SKU",
            "design": "foreign",
            "fabric": "foreign",
        }),
    );
    let search = json!({"q": "ARCHIVE-FOREIGN", "lifecycle": "all"});
    let found = query(&owner, "skus", search).await;
    assert_eq!(found["items"], json!([]));
    let prepared = prepared(&owner, &json!({"id": foreign}), "archive").await;
    assert_eq!(prepared["blocked_count"], 1);
    assert_eq!(prepared["blocked"][0]["label"], "Unavailable record");
    assert!(!prepared.to_string().contains("private SKU"));
}

#[actix_web::test]
async fn test_archive_stock_warning_does_not_net_positive_and_negative_locations() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let record = sku("ARCHIVE-NO-NET").create(&owner).await;
    // Production has had this rule since the stock module; Python's test tables do not.
    app.sql(
        "ALTER TABLE location_stock DROP CONSTRAINT ck_location_stock_on_hand",
        &[],
    );
    let stock = |location: String, on_hand: &str| json!({"sku_id": record["id"], "location_id": location, "on_hand": on_hand});
    let bedfordview = app.location_id(&owner, "Bedfordview").await;
    let kramerville = app.location_id(&owner, "Kramerville").await;
    insert_all(
        &app,
        "location_stock",
        vec![stock(bedfordview, "1.2501"), stock(kramerville, "-1.2501")],
    );
    let prepared = prepared(&owner, &record, "archive").await;
    assert_warns(&prepared, "1.2501 at Bedfordview");
    assert_warns(&prepared, "-1.2501 at Kramerville");
    execute(&owner, "skus", &prepared).await;
    let quantities = app.rows(
        "SELECT on_hand::text FROM location_stock WHERE sku_id = $1::uuid ORDER BY on_hand",
        &[id(&record)],
    );
    let quantities: Vec<Decimal> = quantities
        .iter()
        .map(|row| dec(row["on_hand"].as_str().unwrap()))
        .collect();
    assert_eq!(quantities, [dec("-1.2501"), dec("1.2501")]);
}

#[actix_web::test]
async fn test_sku_workspace_permissions_and_cost_masking() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location = app.location_id(&owner, "Bedfordview").await;
    let record = opening_sku(&owner, "ARCHIVE-COST", &location, 1, "123.45", None).await;
    let reviewed = prepared(&owner, &record, "archive").await;
    let warehouse = app
        .staff("archive-warehouse@example.com", "warehouse")
        .await;
    let found = query(&warehouse, "skus", json!({"q": "ARCHIVE-COST"})).await;
    for cost in ["average_unit_cost_zar", "last_landed_cost_zar"] {
        assert_eq!(found["items"][0].get(cost), Some(&Value::Null), "{cost}");
    }
    let denied = warehouse
        .post(
            "/api/v1/record-workspaces/skus/preflight",
            json!({"ids": [record["id"]], "action": "archive"}),
        )
        .await;
    assert_eq!(denied.status(), 403);
    let stolen = warehouse
        .post(
            "/api/v1/record-workspaces/skus/execute",
            json!({"preflight_token": reviewed["preflight_token"], "request_id": Uuid::new_v4()}),
        )
        .await;
    assert_eq!(stolen.status(), 403);
}

#[actix_web::test]
async fn test_archive_warns_about_open_quote_and_preserves_it() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let record = priced_sku(&owner, "ARCHIVE-QUOTE", "100").await;
    let customer_id = customer("Archive quote fixture").create_id(&owner).await;
    let quoted = owner
        .post(
            "/api/v1/quotes",
            json!({"customer_id": customer_id, "lines": [{"sku_id": record["id"], "qty": 2}]}),
        )
        .await
        .expect(201);
    let prepared = prepared(&owner, &record, "archive").await;
    assert_warns(&prepared, "1 open quotes");
    execute(&owner, "skus", &prepared).await;
    let kept = owner.get(&format!("/api/v1/quotes/{}", id(&quoted))).await;
    assert_eq!(kept.expect(200)["lines"][0]["qty"], 2.0);
}

/// A recipe writer that waited for an archive must see it. The fixture row lock pauses the
/// archive use case after it has taken the business lock and before it can archive the SKU.
#[actix_web::test]
async fn test_archive_serializes_bom_insertion_and_refreshes_cached_sku() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let parent = sku("RACE-0").create(&owner).await;
    let component = sku("RACE-1").create(&owner).await;
    let active = owner.get(&sku_path(&component)).await.expect(200);
    assert_eq!(active["is_archived"], false);
    let mut blocker = RowLock::hold(
        &app,
        "SELECT id FROM skus WHERE id = $1::uuid",
        id(&component),
    );
    let state = app.state().clone();
    let team_id = app.team_id();
    let component_id = id(&component).parse().unwrap();
    let actor: Uuid = owner_id(&app).parse().unwrap();
    let archive = actix_web::web::block(move || {
        state.tx(Some(team_id), |tx| {
            sku_archive::set_archived(tx, component_id, true, actor)
        })
    });
    blocker.wait_for_waiting(1).await;
    let path = bom_path(&parent);
    let lines = recipe(&[(&component, json!(1))]);
    let release = async {
        blocker.wait_for_waiting(2).await;
        blocker.release();
    };
    let (refused, ()) = join(owner.put(&path, lines), release).await;
    archive.await.unwrap().unwrap();
    assert_eq!(refused.status(), 409, "{}", refused.text());
    assert!(refused.detail().contains("Restore the component"));
    assert_eq!(column(&app, "skus", "is_archived", id(&component)), "true");
    assert_eq!(
        column(&app, "skus", "archived_by_id", id(&component)),
        actor.to_string()
    );
    let lines = app.rows(
        "SELECT id FROM sku_bom_lines WHERE parent_sku_id = $1::uuid",
        &[id(&parent)],
    );
    assert!(lines.is_empty());
}

#[actix_web::test]
async fn test_imported_three_node_cycle_can_be_repaired_stepwise() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let records = skus(&owner, "ARCHIVE-REPAIR-CYCLE", 3).await;
    for index in 0..3 {
        imported_edge(&app, &records[index], &records[(index + 1) % 3]);
    }
    let blocked = prepared(&owner, &records[0], "archive").await;
    assert_blocked(&blocked, "Nested or cyclic");
    let empty = json!({"lines": []});
    let first = owner.put(&bom_path(&records[0]), empty.clone()).await;
    assert_eq!(first.expect(200), json!([]));
    // B -> C -> A is still a nested chain, so archival stays blocked until the next repair.
    let still_blocked = prepared(&owner, &records[1], "archive").await;
    assert_eq!(still_blocked["blocked_count"], 1);
    let second = owner.put(&bom_path(&records[1]), empty).await;
    second.expect(200);
    // Only C -> A remains. C can now be archived without deleting that valid recipe.
    apply(&owner, &records[2], "archive").await;
    let remaining = owner.get(&bom_path(&records[2])).await.json();
    assert_eq!(remaining[0]["component_sku_id"], records[0]["id"]);
}

#[actix_web::test]
async fn test_invalid_graph_repair_allows_only_removing_existing_dependencies() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let records = skus(&owner, "ARCHIVE-REPAIR-SUBSET", 4).await;
    imported_edge(&app, &records[0], &records[1]);
    imported_edge(&app, &records[0], &records[2]);
    imported_edge(&app, &records[1], &records[0]);
    let path = bom_path(&records[0]);
    for (change, lines) in [
        ("added", recipe(&[(&records[3], json!(1))])),
        ("increased", recipe(&[(&records[1], json!(2))])),
    ] {
        let refused = owner.put(&path, lines).await;
        let text = refused.text();
        assert!([400, 409].contains(&refused.status()), "{change}: {text}");
    }
    // Removing A -> C may retain the existing invalid A -> B edge during stepwise repair.
    let subset = owner.put(&path, recipe(&[(&records[1], json!(1))])).await;
    let subset = subset.expect(200);
    assert_eq!(subset.as_array().unwrap().len(), 1);
    assert_eq!(subset[0]["component_sku_id"], records[1]["id"]);
    let still_blocked = prepared(&owner, &records[0], "archive").await;
    assert_eq!(still_blocked["blocked_count"], 1);
    let cleared = owner.put(&path, json!({"lines": []})).await;
    cleared.expect(200);
}

#[actix_web::test]
async fn test_nonfinite_legacy_recipe_can_be_repaired_by_removing_dependencies() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let records = skus(&owner, "ARCHIVE-NONFINITE", 4).await;
    let [kit, invalid, nested, leaf] = records.as_slice() else {
        panic!("expected four SKUs");
    };
    imported_edge(&app, kit, invalid);
    imported_edge(&app, kit, nested);
    imported_edge(&app, nested, leaf);
    app.sql(
        "UPDATE sku_bom_lines SET qty = 'NaN' WHERE component_sku_id = $1::uuid",
        &[id(invalid)],
    );
    let path = bom_path(kit);
    let invalid_input = owner.put(&path, recipe(&[(invalid, json!("NaN"))])).await;
    invalid_input.expect(422);
    let retained = owner.put(&path, recipe(&[(invalid, json!(1))])).await;
    assert_eq!(retained.status(), 500, "{}", retained.text());
    let grown = owner.put(&path, recipe(&[(nested, json!(2))])).await;
    assert_eq!(grown.expect(400)["detail"], "Nested kits are not supported");

    let repaired = owner
        .put(&path, recipe(&[(nested, json!(1))]))
        .await
        .expect(200);
    assert_eq!(repaired.as_array().unwrap().len(), 1);
    assert_eq!(repaired[0]["component_sku_id"], nested["id"]);
    assert_eq!(repaired[0]["qty"].as_f64(), Some(1.0));
    assert_eq!(owner.put(&path, recipe(&[])).await.expect(200), json!([]));
}

#[actix_web::test]
async fn test_nonfinite_legacy_recipe_blocks_archive_until_cleared() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let kit = sku("NONFINITE-KIT").create(&owner).await;
    let part = sku("NONFINITE-PART").create(&owner).await;
    let unrelated = sku("NONFINITE-UNRELATED").create(&owner).await;
    insert(
        &app,
        "sku_bom_lines",
        json!({
            "parent_sku_id": kit["id"], "component_sku_id": part["id"], "qty": "NaN",
        }),
    );
    let kit_id = id(&kit).parse().unwrap();
    let impact = || app.tx(|tx| sku_archive::impact(tx, kit_id, true));
    assert_eq!(
        impact().reason.as_deref(),
        Some("The kit recipe needs correction before changing archive status")
    );
    let unrelated_id = id(&unrelated).parse().unwrap();
    let unrelated_impact = app.tx(|tx| sku_archive::impact(tx, unrelated_id, true));
    assert_eq!(unrelated_impact.reason, None);
    assert_eq!(
        owner.put(&bom_path(&kit), recipe(&[])).await.expect(200),
        json!([])
    );
    assert_eq!(impact().reason, None);
}

#[actix_web::test]
async fn test_empty_archive_fingerprint_matches_python() {
    let app = TestApp::new().await;
    let sku_id = "dac26d1d-d1b9-4d2c-8a67-90fc6635402d";
    insert(
        &app,
        "skus",
        json!({
            "id": sku_id, "our_ref": "HASH-EMPTY", "our_barcode": "HASH-EMPTY", "name": "Empty",
            "design": "Empty", "fabric": "-", "updated_at": "2030-01-02 04:05:06.123456",
        }),
    );
    let impact = app.tx(|tx| sku_archive::impact(tx, sku_id.parse().unwrap(), true));
    assert_eq!(
        impact.fingerprint,
        "5983e9e2d455aa5e02a6dd6c2ef4746835bbe2033e030458b57d19a47621fe15"
    );
}

#[actix_web::test]
async fn test_archive_fingerprint_matches_python_for_all_document_kinds() {
    let app = TestApp::new().await;
    app.admin()
        .batch_execute(include_str!("fixtures/sku_archive_snapshot.sql"))
        .unwrap();
    let team_id = "00000000-0000-0000-0000-000000000101";
    let sku_id = "00000000-0000-0000-0000-000000000110";
    let line_id = "00000000-0000-0000-0000-000000000121";
    let impact = || {
        app.state()
            .tx(Some(team_id.parse().unwrap()), |tx| {
                sku_archive::impact(tx, sku_id.parse().unwrap(), true)
            })
            .unwrap()
    };
    let before = impact();
    assert_eq!(before.reason, None);
    assert_eq!(before.warnings.len(), 12);
    // Both vectors come from Python SkuArchiveService.impact on these same IDs and values.
    assert_eq!(
        before.fingerprint,
        "f867e8969c0f779067667e55ebc910615f99c44630665cfe510bb4e0f35292b9"
    );
    app.sql(
        "UPDATE quote_lines SET qty = 2 WHERE id = $1::uuid",
        &[line_id],
    );
    let after = impact();
    assert_eq!(before.warnings, after.warnings);
    assert_eq!(
        after.fingerprint,
        "b5ecf0f8b7ec6f95fa3c7fd7d6187792d5631f9e34c952be3973ff8e58593457"
    );
}

#[actix_web::test]
async fn test_archive_fingerprint_preserves_large_legacy_json_integers() {
    let app = TestApp::new().await;
    app.admin()
        .batch_execute(include_str!("fixtures/sku_archive_snapshot.sql"))
        .unwrap();
    let team = "00000000-0000-0000-0000-000000000101".parse().unwrap();
    let sku = "00000000-0000-0000-0000-000000000110".parse().unwrap();
    for (number, expected) in [
        (
            "18446744073709551616",
            "ae8ba4764da2966e0139198aabc6e272037675c2bd0c0bbcf614621c64f3d1e7",
        ),
        (
            "18446744073709551617",
            "4ff74c57ee39f005a6499a4ac0a837464d49bbb5f7786980db2f938b5f3f4918",
        ),
    ] {
        let promise = format!(
            r#"{{"lead_time_days":{number},"signed":-9223372036854775809,"nested":{{"m":18446744073709551616,"text":"18446744073709551616"}}}}"#
        );
        app.sql("UPDATE sales_order_lines SET fulfillment_promise = $1::jsonb WHERE id = '00000000-0000-0000-0000-000000000131'", &[&promise]);
        let impact = app
            .state()
            .tx(Some(team), |tx| sku_archive::impact(tx, sku, true))
            .unwrap();
        assert_eq!(impact.warnings.len(), 12);
        assert_eq!(impact.fingerprint, expected, "{number}");
    }
}

#[actix_web::test]
async fn test_archive_fingerprint_matches_python_for_deep_legacy_json() {
    let app = TestApp::new().await;
    app.admin()
        .batch_execute(include_str!("fixtures/sku_archive_snapshot.sql"))
        .unwrap();
    let team = "00000000-0000-0000-0000-000000000101".parse().unwrap();
    let sku = "00000000-0000-0000-0000-000000000110".parse().unwrap();
    let promise = format!(
        "{{\"legacy\":{}18446744073709551616{}}}",
        "[".repeat(300),
        "]".repeat(300)
    );
    app.sql("UPDATE sales_order_lines SET fulfillment_promise = $1::jsonb WHERE id = '00000000-0000-0000-0000-000000000131'", &[&promise]);
    let impact = app
        .state()
        .tx(Some(team), |tx| sku_archive::impact(tx, sku, true))
        .unwrap();
    assert_eq!(impact.warnings.len(), 12);
    assert_eq!(
        impact.fingerprint,
        "ae08928de077360387952eb0634c6e1bdc5f32e7178f0df802f202f47d459c12"
    );
}

/// Exercises the archive use cases before the record workspace routes are available.
#[actix_web::test]
async fn test_archive_impact_reports_stock_and_open_documents() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let place = app.location_id(&owner, "Kramerville").await;
    let record = sku("IMPACT").opening(&place, "2.5").create(&owner).await;
    let sku_id: Uuid = id(&record).parse().unwrap();
    let kit = sku("IMPACT-KIT").create(&owner).await;
    owner
        .put(&bom_path(&kit), recipe(&[(&record, json!(1))]))
        .await
        .expect(200);
    let impact = |archive| app.tx(|tx| sku_archive::impact(tx, sku_id, archive));
    let blocked = impact(true);
    assert!(blocked.reason.unwrap().contains("used by active kits"));
    assert_eq!(
        blocked.dependencies[0].label,
        "IMPACT-KIT · Item IMPACT-KIT"
    );
    let empty = json!({"lines": []});
    owner.put(&bom_path(&kit), empty).await.expect(200);

    let by = owner_id(&app);
    let customer = customer("Impact customer").create_id(&owner).await;
    let supplier = create_supplier(&owner, "Impact supplier").await;
    let totals = json!({
        "customer_id": customer, "created_by_user_id": by, "vat_rate": "0.15",
        "subtotal_ex_vat": 0, "vat_amount": 0, "total_inc_vat": 0,
    });
    let with_totals = |extra: Value| {
        let mut row = totals.clone();
        row.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        row
    };
    let quote = insert(
        &app,
        "quotes",
        with_totals(json!({"quote_number": "Q", "status": "sent"})),
    );
    let line = json!({"quote_id": quote, "sku_id": sku_id, "qty": 1, "unit_ex_vat": 1, "description": "Quote line"});
    // Two lines on the same document contribute one warning.
    let quote_line = insert(&app, "quote_lines", line.clone());
    insert(&app, "quote_lines", line);
    for (number, is_archive) in [("SO", false), ("SO-CIN7", true)] {
        let order = insert(
            &app,
            "sales_orders",
            with_totals(json!({
                "so_number": number, "status": "open", "location_id": place, "amount_paid": 0,
                "hold_stock": false, "awaiting_stock": false, "is_archive": is_archive,
            })),
        );
        insert(
            &app,
            "sales_order_lines",
            json!({"sales_order_id": order, "sku_id": sku_id, "qty": 1, "unit_ex_vat": 1, "description": "Order line", "held_qty": 0}),
        );
    }
    let order = json!({"po_number": "PO", "status": "landed", "supplier_id": supplier});
    let order = insert(&app, "purchase_orders", order);
    insert(
        &app,
        "po_lines",
        json!({"po_id": order, "sku_id": record["id"], "qty": 1}),
    );
    // A kit being picked counts for the kit's own SKU.
    let pick = json!({"number": "P", "source_type": "till", "status": "staged", "kit_sku_id": sku_id, "kit_qty": 1});
    let pick = insert(&app, "picks", pick);
    insert(
        &app,
        "pick_lines",
        json!({"pick_id": pick, "sku_id": kit["id"], "qty_needed": 1}),
    );
    insert(
        &app,
        "sku_stock",
        json!({"sku_id": record["id"], "on_order": 4}),
    );

    let open = impact(true);
    assert_eq!((open.reason, open.dependencies), (None, vec![]));
    let rest = "existing quantities can still be completed or cancelled; new quantities require restoring the SKU.";
    assert_eq!(
        open.warnings,
        [
            "Recorded stock: 2.5 at Kramerville. This stays in Stock and reports; archiving does not write it off.".to_owned(),
            "Recorded on-order quantity: 4. Existing receipts remain possible.".to_owned(),
            format!("1 open quotes: {rest}"),
            format!("1 open sales orders: {rest}"),
            format!("1 open purchase orders: {rest}"),
            format!("1 open picks: {rest}"),
        ]
    );
    assert_eq!(impact(true).fingerprint, open.fingerprint);
    app.sql(
        "UPDATE quote_lines SET qty = 2 WHERE id = $1::uuid",
        &[&quote_line],
    );
    assert_ne!(impact(true).fingerprint, open.fingerprint);

    let actor: Uuid = by.parse().unwrap();
    app.tx(|tx| sku_archive::set_archived(tx, sku_id, true, actor));
    let archived = owner.get(&sku_path(&record)).await.expect(200);
    assert_eq!(archived["is_archived"], true);
    assert_eq!(archived["archived_by_id"], by.as_str());
    assert!(impact(false).warnings.is_empty());
    app.tx(|tx| sku_archive::set_archived(tx, sku_id, false, actor));
    let restored = owner.get(&sku_path(&record)).await.expect(200);
    assert_eq!(restored["is_archived"], false);
    assert_eq!(restored["archived_at"], Value::Null);
    assert_eq!(restored["archived_by_id"], Value::Null);
}
