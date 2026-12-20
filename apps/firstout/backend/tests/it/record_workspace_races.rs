//! Workspace behavior while ordinary staff operations hold or change state.

use firstout_backend::{
    application::record_workspace::{Execution, Render},
    domain::{
        error::Error, identity::StaffIdentity, permissions::PERMISSION_CATALOG,
        record_workspace::WorkspaceResource,
    },
};
use futures_util::future::join;
use serde_json::json;
use uuid::Uuid;

use crate::support::{
    OWNER_EMAIL, TestApp,
    factories::{
        concurrency::RowLock,
        record_workspace::prepare,
        roles::create_role,
        rows::{column, insert},
        skus::{id, sku},
        values::day,
    },
};

const WORKSPACES: &str = "/api/v1/record-workspaces";

#[actix_web::test]
async fn workspace_refreshes_pending_authority_but_preserves_an_admitted_receipt() {
    for replay in [false, true] {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let role = create_role(
            &owner,
            "Workspace temporary customer access",
            &["sales.customers"],
        )
        .await;
        let staff = app
            .staff(
                "workspace-revoked@example.com",
                role["slug"].as_str().unwrap(),
            )
            .await;
        let record = insert(
            &app,
            "customers",
            json!({"name":"Synthetic permission race"}),
        );
        let preview = prepare(
            &staff,
            "customers",
            json!({"ids":[record], "action":"archive"}),
        )
        .await;
        let request = Uuid::new_v4();
        let body = json!({"preflight_token": preview["preflight_token"], "request_id": request});
        let path = format!("{WORKSPACES}/customers/execute");
        if replay {
            let committed = staff.post(&path, body.clone()).await.expect(200);
            assert_eq!(committed["succeeded"], json!([record]));
        }

        let mut team = RowLock::hold(
            &app,
            "SELECT id FROM teams WHERE id = $1::uuid",
            &app.team_id().to_string(),
        );
        let release = async {
            team.wait_for_waiting(1).await;
            let at_team_lock = app.value(
                "SELECT to_jsonb(count(*)) AS value FROM pg_stat_activity
                 WHERE datname=current_database() AND wait_event_type='Lock'
                 AND lower(query) LIKE '%from teams%' AND lower(query) LIKE '%for update%'",
                &[],
            );
            assert_eq!(at_team_lock, 1);
            team.change(
                "DELETE FROM role_permissions WHERE role_id = $1::uuid AND key = 'sales.customers'",
                id(&role),
            );
            team.release();
        };
        let (reply, ()) = join(staff.post(&path, body.clone()), release).await;
        let batch = reply.expect(200);
        assert_eq!(batch["replayed"], replay);
        if replay {
            assert_eq!(batch["succeeded"], json!([record]));
            assert_eq!(batch["failed"], json!([]));
        } else {
            assert_eq!(batch["succeeded"], json!([]));
            assert_eq!(batch["failed"][0]["id"], record);
            assert_eq!(
                batch["failed"][0]["reason"],
                "You do not have permission to perform this action"
            );
        }
        assert_eq!(
            column(&app, "customers", "is_archived", &record),
            replay.to_string()
        );
        assert_eq!(staff.post(&path, body).await.status(), 403);
    }
}

#[actix_web::test]
async fn workspace_price_list_archive_keeps_a_concurrent_existing_price_edit() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let record = sku("WORKSPACE-COMPETING-PRICE").create(&owner).await;
    let list = owner
        .post(
            "/api/v1/price-lists",
            json!({"name":"Synthetic price race"}),
        )
        .await
        .expect(201);
    let list_id = id(&list);
    let item_path = format!("/api/v1/price-lists/{list_id}/items");
    owner
        .put(
            &item_path,
            json!({"sku_id": record["id"], "unit_ex_vat":"1.00"}),
        )
        .await
        .expect(200);
    let reviewed = prepare(
        &owner,
        "price-lists",
        json!({"ids":[list_id], "action":"archive"}),
    )
    .await;

    const GUARD: &str = "78325422";
    app.sql(
        "CREATE FUNCTION workspace_test_wait_for_item_write() RETURNS trigger LANGUAGE plpgsql
         AS $$ BEGIN PERFORM pg_advisory_xact_lock(78325422::bigint); RETURN NEW; END $$",
        &[],
    );
    app.sql(
        "CREATE TRIGGER workspace_test_wait_for_item_write BEFORE UPDATE ON price_lists
         FOR EACH ROW EXECUTE FUNCTION workspace_test_wait_for_item_write()",
        &[],
    );
    let mut pause =
        RowLock::hold_as_written(&app, "SELECT pg_advisory_xact_lock($1::bigint)", GUARD);
    let path = format!("{WORKSPACES}/price-lists/execute");
    let execution = owner.post(
        &path,
        json!({
            "preflight_token": reviewed["preflight_token"], "request_id": Uuid::new_v4(),
        }),
    );
    let edit = async {
        pause.wait_for_waiting(1).await;
        // The archive passed its revision check and is waiting in the write trigger.
        // An existing item's price update has no reference change to lock its parent for.
        let edited = owner
            .put(
                &item_path,
                json!({"sku_id": record["id"], "unit_ex_vat":"2.00"}),
            )
            .await;
        pause.release();
        edited.expect(200)
    };
    let (archived, edited) = join(execution, edit).await;
    assert_eq!(edited["is_archived"], false);
    assert_eq!(edited["items"][0]["unit_ex_vat"], "2.00");
    let outcome = archived.expect(200);
    assert_eq!(outcome["succeeded"], json!([list_id]));
    let after = owner
        .get(&format!("/api/v1/price-lists/{list_id}"))
        .await
        .expect(200);
    assert_eq!(after["is_archived"], true);
    assert_eq!(after["items"][0]["unit_ex_vat"], "2.00");
}

#[actix_web::test]
async fn workspace_schedule_pause_and_run_can_contend_in_opposite_order() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = insert(
        &app,
        "customers",
        json!({"name":"Synthetic repeating lock race"}),
    );
    let schedule = owner
        .post(
            "/api/v1/repeating-invoices",
            json!({
                "customer_id":customer, "name":"Repeating race", "day_of_month":1,
                "next_date":day(0), "lines":[{"description":"Fee","qty":1,"unit_ex_vat":"10.00"}],
            }),
        )
        .await
        .expect(201);
    let schedule_id = id(&schedule);
    let id = schedule_id.parse().unwrap();
    let review = prepare(
        &owner,
        "repeating-invoices",
        json!({"ids":[id], "action":"pause"}),
    )
    .await;
    let token = review["preflight_token"].as_str().unwrap();
    let request = Uuid::new_v4();

    let state = app.state().clone();
    let team_id = app.team_id();
    let identity = StaffIdentity {
        user_id: app.person(OWNER_EMAIL),
        team_id,
        team_name: "Firstout".into(),
        team_slug: "firstout".into(),
        role: "owner".into(),
        default_location_id: None,
        permissions: PERMISSION_CATALOG
            .iter()
            .map(|key| (*key).to_owned())
            .collect(),
    };
    let execution = state
        .tx(Some(team_id), |tx| {
            tx.enter_staff(identity.clone())?;
            Execution::start(
                tx,
                WorkspaceResource::RepeatingInvoices,
                token,
                request,
                |_, _| Err(Error::internal("Pause does not decode edit fields")),
            )
        })
        .unwrap();

    // Start the workspace at its real per-record transaction, after its batch-start commit.
    // This puts it first in the tenant-lock queue while the normal run holds the schedule.
    let mut team = RowLock::hold(
        &app,
        "SELECT id FROM teams WHERE id = $1::uuid",
        &team_id.to_string(),
    );
    let paused = actix_web::rt::task::spawn_blocking(move || {
        let render = Render {
            customer: |_| Err(Error::internal("Unexpected customer projection")),
            supplier: |_| Err(Error::internal("Unexpected supplier projection")),
            price_list: |_| Err(Error::internal("Unexpected price list projection")),
            user: |_| Err(Error::internal("Unexpected user projection")),
        };
        state.tx(Some(team_id), |tx| {
            tx.enter_staff(identity)?;
            execution.apply(tx, id, &render, &mut String::new())
        })
    });
    team.wait_for_waiting(1).await;
    let run_path = format!("/api/v1/repeating-invoices/{schedule_id}/run");
    let period = json!({"expected_next_date":schedule["next_date"]});
    let release = async {
        team.wait_for_waiting(2).await;
        team.release();
    };
    let (ran, ()) = join(owner.post(&run_path, period), release).await;
    let paused = paused.await.unwrap();
    let invoices = app.value(
        "SELECT to_jsonb(count(*)) AS value FROM tax_invoices WHERE customer_id = $1::uuid",
        &[&customer],
    );
    let response_path = format!("{WORKSPACES}/repeating-invoices/execute");
    let body = json!({"preflight_token":token, "request_id":request});
    let receipt = owner.post(&response_path, body).await.expect(200);
    assert_eq!(receipt["replayed"], true);
    match paused {
        Ok(()) => {
            assert_eq!(ran.status(), 500, "{}", ran.text());
            assert_eq!(invoices, 0);
            assert_eq!(receipt["succeeded"], json!([schedule_id]));
            assert_eq!(receipt["failed"], json!([]));
            assert_eq!(
                column(&app, "repeating_invoices", "is_active", schedule_id),
                "false"
            );
        }
        Err(error) => {
            assert!(error.to_string().contains("deadlock"), "{error:?}");
            assert_eq!(ran.status(), 201, "{}", ran.text());
            assert_eq!(invoices, 1);
            assert_eq!(receipt["succeeded"], json!([]));
            assert_eq!(
                receipt["failed"][0]["reason"],
                "Record changed after review; refresh and review again"
            );
            assert_eq!(
                column(&app, "repeating_invoices", "is_active", schedule_id),
                "true"
            );
        }
    }
    let stored = app.value(
        "SELECT result AS value FROM record_workspace_batches WHERE request_id = $1::uuid",
        &[&request.to_string()],
    );
    assert_eq!(stored["succeeded"], receipt["succeeded"]);
    assert_eq!(
        stored["failed"].as_array().unwrap().len(),
        receipt["failed"].as_array().unwrap().len()
    );
}
