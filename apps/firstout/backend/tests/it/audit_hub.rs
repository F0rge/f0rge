//! Unified audit hub.

use std::collections::HashSet;

use serde_json::json;

use crate::support::{
    TestApp,
    factories::{
        customers::create_customer,
        invoices::create_invoice,
        ledger::{id_of, list},
        skus::sku,
    },
};

const EVENTS: &str = "/api/v1/audit/events";

#[actix_web::test]
async fn test_till_user_does_not_see_cost_rows() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let warehouse_id = app.location_id(&owner, "Kramerville").await;
    let item = sku("AUDIT-COST")
        .with("name", "Audit cost SKU")
        .with("design", "Audit")
        .with("fabric", "Fabric")
        .with("opening_location_id", warehouse_id.as_str())
        .with("opening_qty", 1)
        .with("opening_unit_cost_zar", "100.00")
        .create(&owner)
        .await;
    owner
        .patch(
            &format!("/api/v1/skus/{}/unit-cost", id_of(&item)),
            json!({"location_id": warehouse_id, "unit_cost_zar": "110.00", "note": "audit hub test"}),
        )
        .await
        .expect(200);

    let till = app.sign_in("till@example.com").await;
    let till_view = till.get(EVENTS).await.expect(200);
    assert!(
        list(&till_view["items"])
            .iter()
            .all(|row| row["source"] != "cost")
    );

    let customer = create_customer(&owner, "Invoice Customer").await;
    let invoice = create_invoice(&owner, &customer, "2026-09-01", "50.00", "Audit merge").await;

    let owner_view = owner.get(EVENTS).await.expect(200);
    let sources: HashSet<&str> = list(&owner_view["items"])
        .iter()
        .map(|row| row["source"].as_str().unwrap())
        .collect();
    assert!(sources.contains("books"));
    assert!(sources.contains("cost"));

    let invoice_id = id_of(&invoice);
    let matched = owner
        .get(&format!("{EVENTS}?source=books&q={invoice_id}&limit=1"))
        .await
        .expect(200);
    assert!(matched["total"].as_i64().unwrap() >= 1);
    assert_eq!(
        matched["items"][0]["href"],
        format!("/invoices/{invoice_id}")
    );
    let costs = owner
        .get(&format!("{EVENTS}?source=cost&q=correction"))
        .await
        .expect(200);
    assert!(costs["total"].as_i64().unwrap() >= 1);
    assert!(
        list(&costs["items"])
            .iter()
            .all(|row| row["source"] == "cost")
    );
}

#[actix_web::test]
async fn audit_scopes_both_mcp_tables_and_pages_the_union() {
    use crate::support::{OWNER_EMAIL, factories::rows::business_with_owner};
    use uuid::Uuid;

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let till = app.sign_in("till@example.com").await;
    let owner_id = app.person(OWNER_EMAIL).to_string();
    let till_id = app.person("till@example.com").to_string();
    let (other_team, _) = business_with_owner(&app, "audit-other");
    let other_id = app.person("audit-other-owner@example.com").to_string();
    let document = Uuid::new_v4().to_string();

    let issue_token = |team: &str, user: &str, name: &str| {
        let id = Uuid::new_v4().to_string();
        app.sql(
            "INSERT INTO mcp_tokens (id, team_id, user_id, name, suffix, version, expires_at)
             VALUES ($1::uuid, $2::uuid, $3::uuid, $4, 'test', 1, '2027-01-01T00:00:00Z')",
            &[&id, team, user, name],
        );
        id
    };
    let team_id = app.team_id().to_string();
    let till_token = issue_token(&team_id, &till_id, "Fixture till");
    let owner_token = issue_token(&team_id, &owner_id, "Fixture owner");
    let foreign_token = issue_token(&other_team, &other_id, "Foreign audit fixture");

    app.sql(
        "INSERT INTO books_events (id, document_type, document_id, action, actor_user_id, note, created_at)
         VALUES (gen_random_uuid(), 'bank_import', $1::uuid, 'updated', $2::uuid, 'Updated batch', '2026-09-01 10:00:00')",
        &[&document, &owner_id],
    );
    app.sql(
        "INSERT INTO mcp_token_activity (id, user_id, token_id, token_name, action, source, result, occurred_at)
         VALUES (gen_random_uuid(), $1::uuid, $2::uuid, 'Fixture till', 'token_created', 'firstout', 'success', '2026-09-01 11:00:00Z')",
        &[&till_id, &till_token],
    );
    app.sql(
        "INSERT INTO mcp_token_activity (id, team_id, user_id, token_id, token_name, action, source, result, occurred_at)
         VALUES (gen_random_uuid(), $1::uuid, $2::uuid, $3::uuid, 'Foreign audit fixture', 'token_created', 'firstout', 'success', '2026-09-01 13:00:00Z')",
        &[&other_team, &other_id, &foreign_token],
    );

    let operation = Uuid::new_v4().to_string();
    app.sql(
        "INSERT INTO mcp_operations (id, user_id, token_id, token_version, request_id, action_name, arguments, result, completed_at)
         VALUES ($1::uuid, $2::uuid, $4::uuid, 1, gen_random_uuid(), 'journals_create_draft', '{}',
                 jsonb_build_object('id', $3::text, 'number', 'J-AUDIT'), '2026-09-01 12:00:00Z')",
        &[&operation, &owner_id, &document, &owner_token],
    );
    app.sql(
        "INSERT INTO mcp_action_activity (id, user_id, token_id, token_name, action, action_name, operation_id, source, result, occurred_at)
         VALUES (gen_random_uuid(), $1::uuid, $3::uuid, 'Fixture owner', 'write_requested',
                 'journals_create_draft', $2::uuid, 'mcp', 'success', '2026-09-01 12:00:00Z')",
        &[&owner_id, &operation, &owner_token],
    );

    let manager = owner
        .get(&format!("{EVENTS}?source=mcp&limit=1"))
        .await
        .expect(200);
    assert_eq!(manager["total"], 2);
    let newest = &manager["items"][0];
    assert_eq!(newest["source"], "mcp");
    assert_eq!(newest["origin"], "mcp");
    assert_eq!(newest["at"], "2026-09-01T12:00:00Z");
    assert_eq!(
        newest["summary"],
        "Fixture owner · write completed · journals create draft · J-AUDIT · success"
    );
    assert_eq!(newest["href"], format!("/ledger?record={document}"));
    assert_eq!(newest["operation_id"], operation);
    let non_manager = till.get(&format!("{EVENTS}?source=mcp")).await.expect(200);
    assert_eq!(non_manager["total"], 1);
    assert_eq!(non_manager["items"][0]["origin"], "firstout");
    assert_eq!(
        non_manager["items"][0]["operation_id"],
        serde_json::Value::Null
    );
    let found = owner
        .get(&format!("{EVENTS}?q={document}"))
        .await
        .expect(200);
    assert_eq!(found["total"], 2);
    assert_eq!(found["items"][1]["href"], "/bank-reconciliation");
    assert_eq!(found["items"][1]["summary"], "Updated batch");
}

#[actix_web::test]
async fn audit_names_a_former_member_only_through_the_tenants_events() {
    use crate::support::{OWNER_EMAIL, factories::rows::business_with_owner};

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let till = app.sign_in("till@example.com").await;
    let (other_team, other_owner) = business_with_owner(&app, "former-home");
    let (_, _) = business_with_owner(&app, "unrelated-home");
    let team = app.team_id().to_string();
    let former = app.person("former-home-owner@example.com").to_string();
    let unrelated = app.person("unrelated-home-owner@example.com").to_string();
    let owner_id = app.person(OWNER_EMAIL).to_string();
    for (id, name) in [
        (&former, "Fictional Former Clerk"),
        (&unrelated, "Fictional Unrelated Person"),
    ] {
        app.sql(
            "UPDATE users SET display_name = $2 WHERE id = $1::uuid",
            &[id, name],
        );
    }
    app.sql(
        "INSERT INTO memberships (id, user_id, team_id, role, permission_source, is_disabled, is_legacy_home, created_at, updated_at)
        VALUES (gen_random_uuid(), $1::uuid, $2::uuid, 'till', 'legacy', false, false, now(), now())",
        &[&former, &team],
    );
    let place = app.location_id(&owner, "Kramerville").await;
    let product = sku("FORMER-ACTOR-AUDIT").create(&owner).await;
    app.sql(
        "INSERT INTO books_events (id, team_id, document_type, document_id, action, actor_user_id, note, created_at)
         VALUES (gen_random_uuid(), $1::uuid, 'bank_import', gen_random_uuid(), 'updated', $2::uuid, 'Local history fixture', now()),
                (gen_random_uuid(), $3::uuid, 'bank_import', gen_random_uuid(), 'updated', $4::uuid, 'Foreign history fixture', now()),
                (gen_random_uuid(), $3::uuid, 'bank_import', gen_random_uuid(), 'updated', $5::uuid, 'Foreign unrelated actor fixture', now())",
        &[&team, &former, &other_team, &owner_id, &unrelated],
    );
    app.sql(
        "INSERT INTO unit_cost_audit (id, team_id, sku_id, location_id, new_cost_zar, changed_by_user_id, source, created_at, updated_at)
        VALUES (gen_random_uuid(), $1::uuid, $2::uuid, $3::uuid, 20, $4::uuid, 'correction', now(), now())",
        &[&team, id_of(&product), &place, &former],
    );
    app.sql(
        "DELETE FROM memberships WHERE user_id = $1::uuid AND team_id = $2::uuid",
        &[&former, &team],
    );
    #[derive(diesel::QueryableByName)]
    struct Boundary {
        #[diesel(sql_type = diesel::sql_types::Bool)]
        confined: bool,
    }

    use diesel::RunQueryDsl as _;
    let boundary: Boundary = diesel::sql_query(
        "SELECT NOT (rolsuper OR rolbypassrls) AND NOT EXISTS (
            SELECT 1 FROM books_events WHERE note = 'Local history fixture'
         ) AS confined FROM pg_roles WHERE rolname = current_user",
    )
    .get_result(&mut app.app_connection())
    .unwrap();
    assert!(boundary.confined);
    let found = owner
        .get(&format!("{EVENTS}?q=Fictional%20Former"))
        .await
        .expect(200);
    assert_eq!(found["total"], 2);
    assert!(
        list(&found["items"])
            .iter()
            .all(|row| row["actor"] == "Fictional Former Clerk")
    );
    let hidden_cost = till
        .get(&format!("{EVENTS}?q=Fictional%20Former"))
        .await
        .expect(200);
    assert_eq!(hidden_cost["total"], 1);
    assert_eq!(hidden_cost["items"][0]["summary"], "Local history fixture");
    for q in ["Foreign%20history", "Fictional%20Unrelated"] {
        assert_eq!(
            owner.get(&format!("{EVENTS}?q={q}")).await.expect(200)["total"],
            0
        );
    }
    assert_eq!(
        other_owner
            .get(&format!("{EVENTS}?q=Local%20history"))
            .await
            .expect(200)["total"],
        0
    );
}
