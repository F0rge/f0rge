//! Complete scoped queries and reviewed bulk actions through the record workspace.

use std::collections::BTreeSet;

use actix_web::http::Method;
use futures_util::future::join;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, OWNER_EMAIL, TestApp,
    factories::{
        concurrency::RowLock,
        customers::customer,
        record_workspace::{execute, prepare, query},
        roles::create_role,
        rows::{insert, insert_all, owner_id},
        skus::id,
        values::day,
        workspace_rules::{claims, sign_claims},
    },
    row,
};

const PREFIX: &str = "/api/v1/record-workspaces";

async fn post(client: &Client, path: &str, body: Value) -> Value {
    client
        .post(&format!("/api/v1/{path}"), body)
        .await
        .expect(201)
}

async fn get(client: &Client, path: &str) -> Value {
    client.get(&format!("/api/v1/{path}")).await.expect(200)
}

/// Python's `execute` with its `request_id`.
async fn execute_once(
    client: &Client,
    resource: &str,
    prepared: &Value,
    request_id: Uuid,
) -> Value {
    let body = json!({"preflight_token": prepared["preflight_token"], "request_id": request_id});
    let path = format!("{PREFIX}/{resource}/execute");
    client.post(&path, body).await.expect(200)
}

async fn archive_customer(client: &Client, id: &str) -> Value {
    prepare(
        client,
        "customers",
        json!({"ids": [id], "action": "archive"}),
    )
    .await
}

/// Names through the rows of a page.
fn column<'a>(page: &'a Value, field: &str) -> Vec<&'a Value> {
    let rows = page["items"].as_array().unwrap().iter();
    rows.map(|row| &row[field]).collect()
}

fn length(list: &Value) -> usize {
    list.as_array().unwrap().len()
}

fn add_customers(app: &TestApp, rows: impl Iterator<Item = Value>) {
    insert_all(app, "customers", rows.collect());
}

#[actix_web::test]
async fn test_query_filters_complete_dataset_before_pagination() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    add_customers(
        &app,
        (0..63).map(|i| json!({"name": format!("Workspace page {i:03}"), "payment_terms_days": i})),
    );
    let by_terms = json!({"field": "payment_terms_days", "direction": "asc"});
    let body = json!({"q": "Workspace page", "limit": 10, "offset": 50, "sort": by_terms});
    let result = query(&owner, "customers", body).await;
    assert_eq!(result["total"], 63);
    let expected: Vec<i64> = (50..60).collect();
    assert_eq!(column(&result, "payment_terms_days"), expected);
    assert_eq!(result["revisions"].as_object().unwrap().len(), 10);
    assert_eq!(result["selection_count"], 63);
    assert!(!result["selection_token"].as_str().unwrap().is_empty());
    assert_eq!(length(&result["selection_ids"]), 63);
    let over = json!([{"field": "payment_terms_days", "operator": "gte", "value": 60}]);
    let body = json!({"q": "Workspace page", "filters": over});
    assert_eq!(query(&owner, "customers", body).await["total"], 3);
    let no_email = json!([{"field": "email", "operator": "empty"}]);
    let body = json!({"q": "Workspace page", "filters": no_email});
    assert_eq!(query(&owner, "customers", body).await["total"], 63);
    let body = json!({"q": "Workspace page", "limit": 1, "sort": by_terms});
    let zero = query(&owner, "customers", body).await;
    assert_eq!(zero["items"][0]["payment_terms_days"], 0);
}

#[actix_web::test]
async fn test_large_result_requires_refined_all_matching_selection() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    add_customers(
        &app,
        (0..501).map(|i| json!({"name": format!("Large workspace selection {i:03}")})),
    );
    let body = json!({"q": "Large workspace selection", "limit": 10});
    let result = query(&owner, "customers", body).await;
    assert_eq!(result["total"], 501);
    assert_eq!(result["selection_count"], 501);
    assert_eq!(length(&result["items"]), 10);
    assert_eq!(result.get("selection_token"), Some(&Value::Null));
    assert_eq!(result["selection_ids"], json!([]));
}

#[actix_web::test]
async fn test_missing_signing_key_keeps_reads_available_and_rejects_bulk() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let record = customer("Workspace key missing").create(&owner).await;
    let without_key = app
        .reconfigured(|config| {
            config.jwt_secret.clear();
            config.record_workspace_signing_key.clear();
        })
        .await
        .with_bearer(&app.token_for(OWNER_EMAIL).sign());
    let result = query(&without_key, "customers", json!({})).await;
    assert_eq!(result["bulk_available"], false);
    assert_eq!(result.get("selection_token"), Some(&Value::Null));
    assert_eq!(result["selection_ids"], json!([]));
    let response = without_key
        .post(
            &format!("{PREFIX}/customers/preflight"),
            json!({"ids": [record["id"]], "action": "archive"}),
        )
        .await;
    assert_eq!(response.status(), 503);
    assert!(response.text().contains("RECORD_WORKSPACE_SIGNING_KEY"));
}

/// Python signs and reads an empty selection itself. Here the app signs one, the test reads it
/// with the same key, and the app reads one the test signed.
#[actix_web::test]
async fn test_dedicated_signing_key_round_trip_without_legacy_secret() {
    const KEY: &str = "workspace-dedicated-test-key-32char";
    let app = TestApp::with_config(|config| {
        config.jwt_secret.clear();
        config.record_workspace_signing_key = KEY.into();
    })
    .await;
    let owner = app.owner().await;
    let actor = get(&owner, "auth/me").await["id"].clone();
    let page = query(&owner, "customers", json!({"q": "Nobody has this name"})).await;
    assert_eq!(page["bulk_available"], true);
    let mut selection = claims(&page["selection_token"], KEY);
    assert_eq!(selection["kind"], "selection");
    assert_eq!(selection["resource"], "customers");
    assert_eq!(selection["actor"], actor);
    assert_eq!(selection["ids"], json!([]));
    assert_eq!(selection["revisions"], json!({}));

    let record = customer("Workspace signed by hand").create(&owner).await;
    selection["ids"] = json!([record["id"]]);
    let body = json!({"selection_token": sign_claims(&selection, KEY), "action": "archive"});
    let prepared = prepare(&owner, "customers", body).await;
    assert_eq!(prepared["eligible"][0]["id"], record["id"]);
    let wrong = sign_claims(&selection, "another-key-of-thirty-two-characters");
    let body = json!({"selection_token": wrong, "action": "archive"});
    let path = format!("{PREFIX}/customers/preflight");
    owner.post(&path, body).await.expect(409);
}

#[actix_web::test]
async fn test_bulk_fifty_records_uses_reviewed_outcomes() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    add_customers(
        &app,
        (0..50).map(|i| json!({"name": format!("Workspace bulk fifty {i:03}")})),
    );
    let selected = query(&owner, "customers", json!({"q": "Workspace bulk fifty"})).await;
    let body = json!({"selection_token": selected["selection_token"], "action": "archive"});
    let prepared = prepare(&owner, "customers", body).await;
    let result = execute(&owner, "customers", &prepared).await;
    assert_eq!(length(&result["succeeded"]), 50);
    assert_eq!(result["failed"], json!([]));
    let body = json!({"q": "Workspace bulk fifty", "lifecycle": "archived"});
    assert_eq!(query(&owner, "customers", body).await["total"], 50);
}

/// Python also compares two times with zones through `_sort_scalar`, which no stored value
/// can show: every time with a zone comes back in UTC.
#[actix_web::test]
async fn test_timestamps_sort_by_time_and_filter_by_shop_day() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    // Ascending ids run morning, afternoon, midday: a day-only sort key would tie and fall
    // back to id order, so only a full-time sort gives afternoon, midday, morning.
    let same_day = [("morning", 9), ("afternoon", 15), ("midday", 12)];
    let same_day = same_day.iter().enumerate().map(|(index, (name, hour))| {
        json!({
            "id": Uuid::from_u128(index as u128 + 1),
            "name": format!("Same day sort {name}"),
            "updated_at": format!("2026-11-30T{hour:02}:00:00"),
        })
    });
    let after_midnight = json!({
        "id": Uuid::new_v4(),
        "name": "Same day sort after midnight",
        "updated_at": "2026-11-29T23:00:00",
    });
    add_customers(&app, same_day.chain([after_midnight]));
    let sort = json!({"field": "updated_at", "direction": "desc"});
    let newest = query(
        &owner,
        "customers",
        json!({"q": "Same day sort", "sort": sort}),
    )
    .await;
    assert_eq!(
        column(&newest, "name"),
        [
            "Same day sort afternoon",
            "Same day sort midday",
            "Same day sort morning",
            "Same day sort after midnight",
        ]
    );
    let day = json!([{"field": "updated_at", "operator": "eq", "value": "2026-11-30"}]);
    let body = json!({"q": "Same day sort", "filters": day});
    assert_eq!(query(&owner, "customers", body).await["total"], 4);
}

#[actix_web::test]
async fn test_query_rejects_unapproved_fields_and_operators() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let path = format!("{PREFIX}/customers/query");
    for (field, operator, value) in [
        ("password_hash", "contains", json!("a")),
        ("name", "gt", json!(1)),
        ("payment_terms_days", "contains", json!("1")),
        ("payment_terms_days", "gt", json!("not a number")),
        ("on_hold", "eq", json!("not a boolean")),
    ] {
        let filter = json!({"field": field, "operator": operator, "value": value});
        let response = owner.post(&path, json!({"filters": [filter]})).await;
        assert_eq!(response.status(), 400, "{filter}: {}", response.text());
    }
    let response = owner
        .post(&path, json!({"sort": {"field": "team_id"}}))
        .await;
    assert_eq!(response.status(), 400, "{}", response.text());
}

#[actix_web::test]
async fn test_every_workspace_resource_has_a_scoped_query() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    for resource in [
        "customers",
        "suppliers",
        "price-lists",
        "locations",
        "users",
        "roles",
        "accounts",
        "repeating-invoices",
        "proformas",
        "quotes",
        "payments",
        "bills",
        "invoices",
        "transfers",
        "picks",
        "deliveries",
        "inbound-orders",
        "purchase-orders",
        "sales-orders",
        "laybys",
        "returns",
        "credit-notes",
        "journals",
        "audit-events",
        "stock-by-bin",
        "sales-history",
        "purchase-history",
        "supplier-prices",
    ] {
        let result = query(&owner, resource, json!({"lifecycle": "all"})).await;
        assert!(result["items"].is_array(), "{resource}");
        let count = |name: &str| result["counts"][name].as_i64().unwrap();
        assert_eq!(
            Some(count("active") + count("archived")),
            result["total"].as_i64(),
            "{resource}"
        );
    }
}

#[actix_web::test]
async fn test_frozen_selection_exclusions_archive_and_replay() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let first = customer("Frozen selection first").create(&owner).await;
    let second = customer("Frozen selection second").create(&owner).await;
    let search = json!({"q": "Frozen selection"});
    let snapshot = query(&owner, "customers", search.clone()).await;
    let newer = customer("Frozen selection newer").create(&owner).await;
    let body = json!({
        "action": "archive",
        "selection_token": snapshot["selection_token"],
        "excluded_ids": [second["id"]],
    });
    let prepared = prepare(&owner, "customers", body).await;
    assert_eq!(prepared["eligible_count"], 1);
    let request_id = Uuid::new_v4();
    let result = execute_once(&owner, "customers", &prepared, request_id).await;
    assert_eq!(result["succeeded"], json!([first["id"]]));
    assert_eq!(result["replayed"], false);
    let again = execute_once(&owner, "customers", &prepared, request_id).await;
    assert_eq!(again["succeeded"], json!([first["id"]]));
    assert_eq!(again["replayed"], true);
    let active = query(&owner, "customers", search).await;
    let active: BTreeSet<&str> = active["items"].as_array().unwrap().iter().map(id).collect();
    assert_eq!(active, BTreeSet::from([id(&second), id(&newer)]));
    let body = json!({"q": "Frozen selection", "lifecycle": "archived"});
    let archived = query(&owner, "customers", body).await;
    assert_eq!(column(&archived, "id"), [&first["id"]]);
    let audit = app.rows(
        "SELECT selection, result FROM record_workspace_batches WHERE request_id = $1::uuid",
        &[&request_id.to_string()],
    );
    assert_eq!(audit.len(), 1);
    let revision = &snapshot["revisions"][id(&first)];
    assert!(revision.is_string());
    assert_eq!(
        audit[0]["selection"],
        json!([{"id": first["id"], "revision": revision}])
    );
    assert_eq!(audit[0]["result"]["succeeded"], json!([first["id"]]));
    let body = json!({"ids": [first["id"]], "action": "restore"});
    let restored = prepare(&owner, "customers", body).await;
    let outcome = execute(&owner, "customers", &restored).await;
    assert_eq!(outcome["succeeded"], json!([first["id"]]));
}

#[actix_web::test]
async fn test_stale_selection_and_post_review_changes_are_reported() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let record = customer("Workspace stale").create(&owner).await;
    let path = format!("/api/v1/customers/{}", id(&record));
    let snapshot = query(&owner, "customers", json!({"q": record["name"]})).await;
    let edit = async |phone: &str| {
        owner
            .patch(&path, json!({"phone": phone}))
            .await
            .expect(200)
    };
    edit("011 555 1111").await;
    let body = json!({
        "ids": [record["id"]],
        "action": "archive",
        "revisions": snapshot["revisions"],
    });
    let stale = prepare(&owner, "customers", body).await;
    assert_eq!(stale["eligible_count"], 0);
    assert_eq!(stale["blocked_count"], 1);
    let prepared = archive_customer(&owner, id(&record)).await;
    edit("011 555 2222").await;
    let result = execute(&owner, "customers", &prepared).await;
    assert_eq!(result["succeeded"], json!([]));
    let reason = result["failed"][0]["reason"].as_str().unwrap();
    assert!(reason.contains("changed after review"), "{reason}");
    assert_eq!(owner.get(&path).await.expect(200)["is_archived"], false);
}

#[actix_web::test]
async fn test_bulk_edit_clear_is_explicit_and_omitted_fields_survive() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let record = customer("Workspace field semantics")
        .with("email", "sample@example.com")
        .with("phone", "011 555 1000")
        .with("payment_terms_days", 10)
        .create(&owner)
        .await;
    let edit = |patch: Value| json!({"ids": [record["id"]], "action": "edit", "patch": patch});
    let body = edit(json!({"email": null, "payment_terms_days": 45}));
    let prepared = prepare(&owner, "customers", body).await;
    let outcome = execute(&owner, "customers", &prepared).await;
    assert_eq!(outcome["succeeded"], json!([record["id"]]));
    let current = get(&owner, &format!("customers/{}", id(&record))).await;
    assert_eq!(current.get("email"), Some(&Value::Null));
    assert_eq!(current["phone"], "011 555 1000");
    assert_eq!(current["payment_terms_days"], 45);
    let body = edit(json!({"price_classification": null}));
    let path = format!("{PREFIX}/customers/preflight");
    owner.post(&path, body).await.expect(400);
}

#[actix_web::test]
async fn test_role_delete_preflight_protects_presets_and_assigned_roles() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let unused = create_role(&owner, "Workspace unused", &[]).await;
    let assigned = create_role(&owner, "Workspace assigned", &[]).await;
    app.create_staff(
        "workspace-role@example.com",
        assigned["slug"].as_str().unwrap(),
    );
    let roles = query(&owner, "roles", json!({"limit": 100})).await;
    let body = json!({"ids": column(&roles, "id"), "action": "delete"});
    let prepared = prepare(&owner, "roles", body).await;
    assert_eq!(length(&prepared["eligible"]), 1);
    assert_eq!(prepared["eligible"][0]["id"], unused["id"]);
    assert!(prepared["blocked_count"].as_i64().unwrap() >= 6);
    let outcome = execute(&owner, "roles", &prepared).await;
    assert_eq!(outcome["succeeded"], json!([unused["id"]]));
    row(&get(&owner, "roles").await, "id", id(&assigned));
}

#[actix_web::test]
async fn test_pending_invite_blocks_direct_and_stale_bulk_delete() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let role = create_role(&owner, "Invited staff", &[]).await;
    let path = format!("/api/v1/roles/{}", id(&role));
    let delete = json!({"ids": [role["id"]], "action": "delete"});
    let prepared = prepare(&owner, "roles", delete.clone()).await;
    assert_eq!(prepared["eligible_count"], 1);

    let invite = json!({
        "team_id": app.team_id(),
        "email": "pending-staff@example.com",
        "role": role["slug"],
        "invited_by_user_id": owner_id(&app),
        "status": "pending",
        // Production's trigger revokes a pending invitation without approved permissions.
        "approved_keys": [],
    });
    let invite = insert(&app, "tenant_invitations", invite);

    const PENDING: &str = "pending staff invitation";
    let direct = owner.delete(&path).await;
    assert_eq!(direct.status(), 409);
    assert!(direct.detail().contains(PENDING), "{}", direct.detail());
    let blocked = prepare(&owner, "roles", delete).await;
    assert_eq!(blocked["eligible_count"], 0);
    let reason = blocked["blocked"][0]["reason"].as_str().unwrap();
    assert!(reason.contains(PENDING), "{reason}");
    let outcome = execute(&owner, "roles", &prepared).await;
    assert_eq!(outcome["succeeded"], json!([]));
    let reason = outcome["failed"][0]["reason"].as_str().unwrap();
    assert!(reason.contains(PENDING), "{reason}");

    app.sql(
        "UPDATE tenant_invitations SET status = 'revoked' WHERE id = $1::uuid",
        &[&invite],
    );
    assert_eq!(owner.delete(&path).await.status(), 204);
}

#[actix_web::test]
async fn test_bulk_role_delete_uses_current_manager_ceiling() {
    const MANAGE: &str = "users.manage";
    const QUOTES: &str = "sales.quotes";
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let manager = create_role(&owner, "Workspace quote manager", &[MANAGE, QUOTES]).await;
    let target = create_role(&owner, "Workspace quote assistant", &[QUOTES]).await;
    let colleague = app
        .staff(
            "workspace-quote-manager@example.com",
            manager["slug"].as_str().unwrap(),
        )
        .await;
    let body = json!({"ids": [target["id"]], "action": "delete"});
    let prepared = prepare(&colleague, "roles", body).await;
    assert_eq!(prepared["eligible_count"], 1);
    let path = format!("/api/v1/roles/{}", id(&manager));
    let body = json!({"permissions": [MANAGE]});
    owner.patch(&path, body).await.expect(200);

    let outcome = execute(&colleague, "roles", &prepared).await;
    assert_eq!(outcome["succeeded"], json!([]));
    assert_eq!(outcome["failed"][0]["id"], target["id"]);
    let reason = outcome["failed"][0]["reason"].as_str().unwrap();
    assert!(reason.contains("permissions you hold"), "{reason}");
    let roles = get(&colleague, "roles").await;
    assert_eq!(row(&roles, "id", id(&target)), &target);
}

#[actix_web::test]
async fn test_token_actor_binding_and_mutation_permissions() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = post(&owner, "suppliers", json!({"name": "Workspace supplier"})).await;
    let snapshot = query(&owner, "suppliers", json!({"q": "Workspace supplier"})).await;
    let buyer = app.staff("workspace-buyer@example.com", "buyer").await;
    let preflight = format!("{PREFIX}/suppliers/preflight");
    let body = json!({"selection_token": snapshot["selection_token"], "action": "archive"});
    buyer.post(&preflight, body).await.expect(403);
    let warehouse = app
        .staff("workspace-warehouse@example.com", "warehouse")
        .await;
    let body = json!({"ids": [supplier["id"]], "action": "archive"});
    warehouse.post(&preflight, body).await.expect(403);
    for hidden in ["roles", "users"] {
        let path = format!("{PREFIX}/{hidden}/query");
        warehouse.post(&path, json!({})).await.expect(403);
    }
    let on_hold = json!([{"field": "on_hold", "operator": "eq", "value": true}]);
    let path = format!("{PREFIX}/customers/query");
    let credit_filter = warehouse.post(&path, json!({"filters": on_hold})).await;
    credit_filter.expect(403);
}

#[actix_web::test]
async fn test_supplier_edit_currency_validation_and_archived_edit_protection() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = post(&owner, "suppliers", json!({"name": "Workspace currency"})).await;
    let path = format!("/api/v1/suppliers/{}", id(&supplier));
    let currency = |code: &str| json!({"default_currency": code});
    let changed = owner.patch(&path, currency("zar")).await.expect(200);
    assert_eq!(changed["default_currency"], "ZAR");
    owner.patch(&path, currency("Z")).await.expect(422);
    let archive = json!({"is_archived": true});
    let archived = owner.patch(&format!("{path}/archive"), archive).await;
    archived.expect(200);
    let body = json!({"ids": [supplier["id"]], "action": "edit", "patch": currency("USD")});
    let blocked = prepare(&owner, "suppliers", body).await;
    assert_eq!(blocked["blocked_count"], 1);
    assert_eq!(blocked["eligible_count"], 0);
}

#[actix_web::test]
async fn test_foreign_tenant_ids_are_not_enumerated_or_mutated() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let slug = "workspace-other-org";
    let other = app.add_team(slug);
    let foreign = json!({"team_id": other, "name": "Workspace foreign identity"});
    let foreign = insert(&app, "customers", foreign);
    let body = json!({"q": "Workspace foreign"});
    assert_eq!(query(&owner, "customers", body).await["total"], 0);
    let prepared = archive_customer(&owner, &foreign).await;
    assert_eq!(prepared["blocked_count"], 1);
    assert_eq!(prepared["blocked"][0]["label"], "Unavailable record");
    assert!(!prepared.to_string().contains("foreign identity"));

    // The same person in the other business cannot use a selection from this one.
    customer("Workspace own record").create(&owner).await;
    let snapshot = query(&owner, "customers", json!({})).await;
    insert(
        &app,
        "memberships",
        json!({"user_id": owner_id(&app), "team_id": other, "role": "owner", "is_disabled": false,
               "permission_source": "legacy", "is_legacy_home": false}),
    );
    let there = app
        .token_for(OWNER_EMAIL)
        .organisation(&format!("org_{slug}"), slug);
    let there = app.anonymous().with_bearer(&there.sign());
    let actor = get(&there, "auth/me").await;
    assert_eq!(actor["id"], owner_id(&app));
    let body = json!({"selection_token": snapshot["selection_token"], "action": "archive"});
    let path = format!("{PREFIX}/customers/preflight");
    let refused = there.post(&path, body).await;
    assert_eq!(refused.status(), 403);
    assert_eq!(
        refused.detail(),
        "This selection belongs to a different user or organisation"
    );
}

#[actix_web::test]
async fn test_tampered_token_and_reused_request_id_are_rejected() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let record = customer("Workspace replay identity").create(&owner).await;
    let prepared = archive_customer(&owner, id(&record)).await;
    let path = format!("{PREFIX}/customers/execute");
    let token = prepared["preflight_token"].as_str().unwrap();
    let tampered = format!("{}xxx", &token[..token.len() - 3]);
    let body = json!({"preflight_token": tampered, "request_id": Uuid::new_v4()});
    owner.post(&path, body).await.expect(409);
    let request_id = Uuid::new_v4();
    execute_once(&owner, "customers", &prepared, request_id).await;
    let body = json!({"ids": [record["id"]], "action": "restore"});
    let inverse = prepare(&owner, "customers", body).await;
    let body = json!({"preflight_token": inverse["preflight_token"], "request_id": request_id});
    owner.post(&path, body).await.expect(409);
}

#[actix_web::test]
async fn test_expired_preflight_does_not_apply_changes() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let record = customer("Workspace expiry").create(&owner).await;
    let prepared = archive_customer(&owner, id(&record)).await;
    let key = &app.state().config().jwt_secret;
    let mut payload = claims(&prepared["preflight_token"], key);
    payload["exp"] = json!(1);
    let expired = sign_claims(&payload, key);
    let body = json!({"preflight_token": expired, "request_id": Uuid::new_v4()});
    let path = format!("{PREFIX}/customers/execute");
    owner.post(&path, body).await.expect(409);
    let record = get(&owner, &format!("customers/{}", id(&record))).await;
    assert_eq!(record["is_archived"], false);
}

#[actix_web::test]
async fn test_parallel_execution_has_one_mutation_and_durable_outcomes() {
    for same_request in [true, false] {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let record = customer("Workspace concurrent").create(&owner).await;
        let prepared = archive_customer(&owner, id(&record)).await;
        let one = Uuid::new_v4();
        let other = if same_request { one } else { Uuid::new_v4() };
        // Both wait for the business, so neither has finished when the other starts.
        let team = app.team_id().to_string();
        let mut lock = RowLock::hold(&app, "SELECT id FROM teams WHERE id = $1::uuid", &team);
        let both = join(
            execute_once(&owner, "customers", &prepared, one),
            execute_once(&owner, "customers", &prepared, other),
        );
        let released = async {
            lock.wait_for_waiting(2).await;
            lock.release();
        };
        let ((first, second), ()) = join(both, released).await;

        let succeeded = [&first, &second].map(|outcome| length(&outcome["succeeded"]));
        if same_request {
            for outcome in [&first, &second] {
                assert_eq!(outcome["succeeded"], json!([record["id"]]));
            }
            assert_ne!(first["replayed"], second["replayed"]);
        } else {
            assert_eq!(succeeded.iter().sum::<usize>(), 1, "{succeeded:?}");
            let loser = if succeeded[0] == 0 { &first } else { &second };
            let reason = loser["failed"][0]["reason"].as_str().unwrap();
            assert!(reason.contains("changed after review"), "{reason}");
        }
        let batches = app.rows("SELECT result FROM record_workspace_batches", &[]);
        assert_eq!(batches.len(), if same_request { 1 } else { 2 });
        let saved = batches
            .iter()
            .map(|batch| length(&batch["result"]["succeeded"]));
        assert_eq!(saved.sum::<usize>(), 1);
        let record = get(&owner, &format!("customers/{}", id(&record))).await;
        assert_eq!(record["is_archived"], true);
    }
}

#[actix_web::test]
async fn test_archive_lock_serializes_new_references_and_refreshes_cached_records() {
    for resource in ["price-lists", "proformas"] {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let supplier = json!({"name": "Workspace reference", "default_currency": "ZAR"});
        let supplier = insert(&app, "suppliers", supplier);
        let (table, record_id, path, body) = if resource == "price-lists" {
            let record_id = insert(&app, "price_lists", json!({"name": "Workspace reference"}));
            let body = json!({"name": "Workspace linker", "price_list_id": record_id});
            ("price_lists", record_id, "/api/v1/customers", body)
        } else {
            let proforma = json!({
                "supplier_id": supplier,
                "invoice_number": "WS-REFERENCE",
                "invoice_date": day(0),
                "currency": "ZAR",
                "pdf_storage_key": "owned-test-reference.pdf",
            });
            let record_id = insert(&app, "proformas", proforma);
            let body = json!({
                "supplier_id": supplier,
                "proforma_id": record_id,
                "lines": [{"description": "Owned test", "qty": 1, "factory_unit_amount": "1"}],
            });
            ("proformas", record_id, "/api/v1/purchase-orders", body)
        };
        // The archive is under way but not committed: the new reference has to wait for it,
        // and then see it.
        let rows = format!("SELECT id FROM {table} WHERE id = $1::uuid");
        let mut archive = RowLock::hold(&app, &rows, &record_id);
        let change = format!("UPDATE {table} SET is_archived = true WHERE id = $1::uuid");
        archive.change(&change, &record_id);
        let commit = async {
            archive.wait_for_waiting(1).await;
            archive.release();
        };
        let (linked, ()) = join(owner.post(path, body), commit).await;
        assert_eq!(linked.status(), 400, "{resource}: {}", linked.text());
        assert!(linked.detail().contains("Restore"), "{}", linked.detail());
        // The direct archive endpoint takes the same lock.
        let restored = owner
            .patch(
                &format!("/api/v1/{resource}/{record_id}/archive"),
                json!({"is_archived": false}),
            )
            .await
            .expect(200);
        assert_eq!(restored["is_archived"], false);
    }
}

#[actix_web::test]
async fn test_owner_bulk_disable_is_blocked_and_regular_members_can_be_disabled() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let member = app.create_staff("workspace-disable@example.com", "buyer");
    let me = get(&owner, "auth/me").await;
    let body = json!({"ids": [me["id"], member], "action": "disable"});
    let prepared = prepare(&owner, "users", body).await;
    assert_eq!(prepared["eligible_count"], 1);
    assert_eq!(prepared["blocked_count"], 1);
    let outcome = execute(&owner, "users", &prepared).await;
    assert_eq!(outcome["succeeded"], json!([member]));
    let disabled = async || query(&owner, "users", json!({"lifecycle": "archived"})).await;
    let inactive = disabled().await;
    assert!(column(&inactive, "id").contains(&&json!(member)));
    let body = json!({"ids": [member], "action": "enable"});
    let enabled = prepare(&owner, "users", body).await;
    let outcome = execute(&owner, "users", &enabled).await;
    assert_eq!(outcome["succeeded"], json!([member]));
    let inactive = disabled().await;
    assert!(!column(&inactive, "id").contains(&&json!(member)));
}

#[actix_web::test]
async fn test_global_identity_block_cannot_be_enabled_by_tenant_bulk() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let member = app.create_staff("workspace-global-block@example.com", "buyer");
    app.sql(
        "UPDATE users SET is_disabled = true WHERE id = $1::uuid",
        &[&member.to_string()],
    );
    let body = json!({"ids": [member], "action": "enable"});
    let prepared = prepare(&owner, "users", body).await;
    assert_eq!(prepared["eligible_count"], 0);
    assert_eq!(prepared["blocked_count"], 1);
    let reason = prepared["blocked"][0]["reason"].as_str().unwrap();
    assert!(reason.contains("Global identity access"), "{reason}");
}

#[actix_web::test]
async fn test_price_list_archive_preserves_assignment_and_blocks_new_assignment() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let price = post(&owner, "price-lists", json!({"name": "Workspace terms"})).await;
    let record = customer("Workspace assigned price")
        .with("price_list_id", price["id"].clone())
        .create(&owner)
        .await;
    let body = json!({"ids": [price["id"]], "action": "delete"});
    let deletion = prepare(&owner, "price-lists", body).await;
    assert_eq!(deletion["blocked_count"], 1);
    let body = json!({"ids": [price["id"]], "action": "archive"});
    let prepared = prepare(&owner, "price-lists", body).await;
    let outcome = execute(&owner, "price-lists", &prepared).await;
    assert_eq!(outcome["succeeded"], json!([price["id"]]));
    let lists = get(&owner, "price-lists").await;
    let mut lists = lists.as_array().unwrap().iter();
    assert!(lists.all(|list| list["id"] != price["id"]));
    let archived = get(&owner, &format!("price-lists/{}", id(&price))).await;
    assert_eq!(archived["is_archived"], true);
    let path = format!("customers/{}", id(&record));
    assert_eq!(get(&owner, &path).await["price_list_id"], price["id"]);
    let body = json!({"name": "Workspace new price", "price_list_id": price["id"]});
    owner.post("/api/v1/customers", body).await.expect(400);
    let body = json!({"price_list_id": price["id"], "phone": "011 123 4567"});
    let unchanged = owner.patch(&format!("/api/v1/{path}"), body).await;
    unchanged.expect(200);
}

#[actix_web::test]
async fn test_proforma_archive_keeps_document_and_prevents_new_po_link() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = post(&owner, "suppliers", json!({"name": "Workspace source"})).await;
    let form = [
        ("supplier_id", id(&supplier)),
        ("invoice_number", "WS-001"),
        ("invoice_date", "2026-11-15"),
    ];
    let pdf: &[u8] = b"%PDF-1.4\nworkspace";
    let created = owner
        .request(Method::POST, "/api/v1/proformas")
        .multipart(&form, &[("file", "source.pdf", "application/pdf", pdf)])
        .send()
        .await;
    let record = created.expect(201);
    let body = json!({"ids": [record["id"]], "action": "archive"});
    let prepared = prepare(&owner, "proformas", body).await;
    let outcome = execute(&owner, "proformas", &prepared).await;
    assert_eq!(outcome["succeeded"], json!([record["id"]]));
    let file = owner
        .get(&format!("/api/v1/proformas/{}/file", id(&record)))
        .await;
    assert!(file.bytes().starts_with(b"%PDF"));
    let archived = query(&owner, "proformas", json!({"lifecycle": "archived"})).await;
    assert_eq!(archived["items"][0]["id"], record["id"]);
    let body = json!({
        "supplier_id": supplier["id"],
        "proforma_id": record["id"],
        "lines": [{"sku_id": Uuid::new_v4(), "qty": 1, "factory_unit_amount": "1"}],
    });
    let denied = owner.post("/api/v1/purchase-orders", body).await;
    assert_eq!(denied.status(), 400);
    assert!(denied.text().contains("Restore the proforma"));
}

#[actix_web::test]
async fn test_repeating_invoice_pause_resume_and_date_filter() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let party = customer("Workspace scheduled customer")
        .create(&owner)
        .await;
    let body = json!({
        "customer_id": party["id"],
        "name": "Workspace monthly",
        "day_of_month": 15,
        "next_date": "2026-12-15",
        "lines": [{"description": "Monthly", "qty": 1, "unit_ex_vat": "100"}],
    });
    let schedule = post(&owner, "repeating-invoices", body).await;
    let resource = "repeating-invoices";
    let later = json!([{"field": "next_date", "operator": "gt", "value": "2026-12-01"}]);
    let result = query(&owner, resource, json!({"filters": later})).await;
    assert_eq!(result["items"][0]["customer_name"], party["name"]);
    let act = async |action: &str| {
        let body = json!({"ids": [schedule["id"]], "action": action});
        let prepared = prepare(&owner, resource, body).await;
        execute(&owner, resource, &prepared).await
    };
    let outcome = act("pause").await;
    assert_eq!(outcome["succeeded"], json!([schedule["id"]]), "{outcome}");
    assert_eq!(query(&owner, resource, json!({})).await["total"], 0);
    let paused = query(&owner, resource, json!({"lifecycle": "archived"})).await;
    assert_eq!(paused["items"][0]["id"], schedule["id"]);
    act("resume").await;
    assert_eq!(query(&owner, resource, json!({})).await["total"], 1);
}
