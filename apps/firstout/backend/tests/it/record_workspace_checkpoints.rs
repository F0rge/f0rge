//! Faults at the mutation/response boundary, through the restricted application role.

use actix_web::http::Method;
use diesel::connection::SimpleConnection;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, TestApp,
    factories::{
        record_workspace::prepare,
        rows::{column, insert},
        skus::{id, sku},
        values::day,
    },
};

const WORKSPACES: &str = "/api/v1/record-workspaces";

#[derive(Clone, Copy)]
enum Resource {
    Customers,
    PriceLists,
    Proformas,
}

impl Resource {
    fn name(self) -> &'static str {
        match self {
            Self::Customers => "customers",
            Self::PriceLists => "price-lists",
            Self::Proformas => "proformas",
        }
    }
    fn table(self) -> &'static str {
        match self {
            Self::PriceLists => "price_lists",
            _ => self.name(),
        }
    }
    fn projection_table(self) -> &'static str {
        match self {
            Self::Customers => "tax_invoices",
            Self::PriceLists => "price_list_items",
            Self::Proformas => "suppliers",
        }
    }
}

async fn fixture(app: &TestApp, owner: &Client, resource: Resource) -> String {
    match resource {
        Resource::Customers => {
            let customer = insert(app, "customers", json!({"name":"Checkpoint original"}));
            insert(
                app,
                "tax_invoices",
                json!({
                    "customer_id": customer, "invoice_number":"CHECKPOINT-INV", "issue_date": day(0),
                    "subtotal_ex_vat": "1.00", "vat_amount":"0.00", "total_inc_vat":"1.00",
                }),
            );
            customer
        }
        Resource::PriceLists => {
            let case = owner
                .post("/api/v1/price-lists", json!({"name":"Checkpoint original"}))
                .await
                .expect(201);
            let record = sku("CHECKPOINT-PRICE").create(owner).await;
            owner
                .put(
                    &format!("/api/v1/price-lists/{}/items", id(&case)),
                    json!({"sku_id": record["id"], "unit_ex_vat": "1.00"}),
                )
                .await
                .expect(200);
            id(&case).to_owned()
        }
        Resource::Proformas => {
            let supplier = insert(app, "suppliers", json!({"name":"Checkpoint supplier"}));
            insert(
                app,
                "proformas",
                json!({
                    "supplier_id":supplier, "invoice_number":"CHECKPOINT-PF", "invoice_date":day(0),
                    "currency":"ZAR", "pdf_storage_key":"synthetic.pdf",
                }),
            )
        }
    }
}

fn arm_fault(app: &TestApp, resource: Resource) {
    // The trigger marker becomes durable with the mutation. The projection is readable for
    // review and for the mutation's checks, then fails on the subsequent response read.
    app.admin()
        .batch_execute(&format!(
            "CREATE TABLE workspace_test_response_fault (armed boolean NOT NULL);
         CREATE FUNCTION workspace_test_arm_response_fault() RETURNS trigger LANGUAGE plpgsql
             SECURITY DEFINER SET search_path = pg_catalog, public AS $$
         BEGIN INSERT INTO workspace_test_response_fault VALUES (true); RETURN NEW; END $$;
         CREATE TRIGGER workspace_test_arm_response_fault AFTER UPDATE ON {}
             FOR EACH ROW EXECUTE FUNCTION workspace_test_arm_response_fault();
         CREATE FUNCTION workspace_test_can_read_response() RETURNS boolean LANGUAGE plpgsql
             SECURITY DEFINER SET search_path = pg_catalog, public AS $$
         BEGIN
             IF EXISTS (SELECT FROM workspace_test_response_fault WHERE armed) THEN
                 RAISE EXCEPTION USING ERRCODE = '40001', MESSAGE = 'synthetic response read fault';
             END IF;
             RETURN true;
         END $$;
         CREATE POLICY workspace_test_response_fault ON {} AS RESTRICTIVE
             FOR SELECT TO fo_test_app USING (workspace_test_can_read_response());",
            resource.table(),
            resource.projection_table(),
        ))
        .unwrap();
}

fn clear_fault(app: &TestApp) {
    app.sql("DELETE FROM workspace_test_response_fault", &[]);
}

fn outcome(app: &TestApp, request: Uuid) -> Value {
    app.value(
        "SELECT result AS value FROM record_workspace_batches WHERE request_id = $1::uuid",
        &[&request.to_string()],
    )
}

async fn assert_postwrite_checkpoint(resource: Resource, edit: bool) {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let record = fixture(&app, &owner, resource).await;
    arm_fault(&app, resource);
    let change = if edit {
        json!({"ids":[record], "action":"edit", "patch":{"name":"Workspace checkpoint"}})
    } else {
        json!({"ids":[record], "action":"archive"})
    };
    let review = prepare(&owner, resource.name(), change).await;
    assert_eq!(review["eligible_count"], 1, "{}", review["blocked"]);
    let request = Uuid::new_v4();
    let body = json!({"preflight_token": review["preflight_token"], "request_id": request});
    let path = format!("{WORKSPACES}/{}/execute", resource.name());
    let response = owner.post(&path, body.clone()).await;
    assert_eq!(
        response.status(),
        500,
        "{} edit={edit}: {}",
        resource.name(),
        response.text()
    );
    if edit {
        assert_eq!(
            column(&app, resource.table(), "name", &record),
            "Workspace checkpoint"
        );
    } else {
        assert_eq!(
            column(&app, resource.table(), "is_archived", &record),
            "true"
        );
    }
    assert_eq!(
        outcome(&app, request),
        json!({"succeeded":[record], "failed":[]})
    );

    // The mock response read is still failing. A completed outcome bypasses that read.
    let replay = owner.post(&path, body).await.expect(200);
    assert_eq!(replay["succeeded"], json!([record]));
    assert_eq!(replay["failed"], json!([]));
    assert_eq!(replay["replayed"], true);
    assert_eq!(
        outcome(&app, request),
        json!({"succeeded":[record], "failed":[]})
    );

    clear_fault(&app);
    let root = format!("/api/v1/{}/{record}", resource.name());
    let (method, direct, payload) = if edit {
        (
            Method::PATCH,
            root.clone(),
            json!({"name":"Direct checkpoint"}),
        )
    } else {
        (
            Method::PATCH,
            format!("{root}/archive"),
            json!({"is_archived": false}),
        )
    };
    let response = owner.request(method, &direct).json(payload).send().await;
    assert_eq!(
        response.status(),
        500,
        "{} edit={edit}: {}",
        resource.name(),
        response.text()
    );
    clear_fault(&app);
    let updated = owner.get(&root).await.expect(200);
    if edit {
        assert_eq!(updated["name"], "Direct checkpoint");
    } else {
        assert_eq!(updated["is_archived"], false);
    }
}

#[actix_web::test]
async fn workspace_customer_archive_checkpoints_before_response() {
    assert_postwrite_checkpoint(Resource::Customers, false).await;
}

#[actix_web::test]
async fn workspace_customer_edit_checkpoints_before_response() {
    assert_postwrite_checkpoint(Resource::Customers, true).await;
}

#[actix_web::test]
async fn workspace_price_list_archive_checkpoints_before_response() {
    assert_postwrite_checkpoint(Resource::PriceLists, false).await;
}

#[actix_web::test]
async fn workspace_price_list_edit_checkpoints_before_response() {
    assert_postwrite_checkpoint(Resource::PriceLists, true).await;
}

#[actix_web::test]
async fn workspace_proforma_archive_checkpoints_before_response() {
    assert_postwrite_checkpoint(Resource::Proformas, false).await;
}

#[actix_web::test]
async fn workspace_precommit_refusal_rolls_back_one_item_and_replays_both_outcomes() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let refused = insert(
        &app,
        "customers",
        json!({"name":"Reject write before commit"}),
    );
    let accepted = insert(&app, "customers", json!({"name":"Accept later write"}));
    app.admin().batch_execute(
        "CREATE FUNCTION workspace_test_refuse_before_write() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN IF OLD.name = 'Reject write before commit' THEN
             RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'synthetic precommit refusal';
         END IF; RETURN NEW; END $$;
         CREATE TRIGGER workspace_test_refuse_before_write BEFORE UPDATE ON customers
             FOR EACH ROW EXECUTE FUNCTION workspace_test_refuse_before_write();",
    ).unwrap();
    let review = prepare(
        &owner,
        "customers",
        json!({"ids":[refused, accepted], "action":"archive"}),
    )
    .await;
    assert_eq!(review["eligible_count"], 2);
    let request = Uuid::new_v4();
    let body = json!({"preflight_token": review["preflight_token"], "request_id": request});
    let path = format!("{WORKSPACES}/customers/execute");
    let result = owner.post(&path, body.clone()).await.expect(200);
    assert_eq!(result["succeeded"], json!([accepted]));
    assert_eq!(result["failed"].as_array().unwrap().len(), 1);
    assert_eq!(result["failed"][0]["id"], refused);
    let reason = "Record is linked to other data or violates a constraint";
    assert_eq!(result["failed"][0]["reason"], reason);
    assert_eq!(result["replayed"], false);
    assert_eq!(column(&app, "customers", "is_archived", &refused), "false");
    assert_eq!(column(&app, "customers", "is_archived", &accepted), "true");
    let durable = outcome(&app, request);
    assert_eq!(durable["succeeded"], json!([accepted]));
    assert_eq!(durable["failed"].as_array().unwrap().len(), 1);
    assert_eq!(
        durable["failed"][0]["reason"],
        result["failed"][0]["reason"]
    );
    let replay = owner.post(&path, body).await.expect(200);
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["succeeded"], result["succeeded"]);
    assert_eq!(replay["failed"], result["failed"]);
    assert_eq!(replay["failed"][0]["reason"], reason);

    // Direct edits translate integrity errors. Archiving leaves that to its caller.
    let customer = format!("/api/v1/customers/{refused}");
    let archive = owner
        .patch(&format!("{customer}/archive"), json!({"is_archived": true}))
        .await;
    assert_eq!(archive.status(), 500);
    let edit = owner
        .patch(&customer, json!({"name":"Refused new name"}))
        .await
        .expect(409);
    assert_eq!(edit["detail"], "Customer could not be updated");
    let stored = owner.get(&customer).await.expect(200);
    assert_eq!(stored["name"], "Reject write before commit");
    assert_eq!(stored["is_archived"], false);
}

#[actix_web::test]
async fn nested_customer_and_price_list_mutations_keep_the_callers_rollback() {
    use firstout_backend::{
        application::{customers, price_lists},
        domain::{customers::CustomerChange, error::Error, identity::StaffIdentity},
    };
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = fixture(&app, &owner, Resource::Customers).await;
    let price_list = fixture(&app, &owner, Resource::PriceLists).await;
    let declined = app
        .state()
        .tx(Some(app.team_id()), |tx| {
            tx.enter_staff(StaffIdentity {
                user_id: app.person(crate::support::OWNER_EMAIL),
                team_id: app.team_id(),
                team_name: "Firstout".into(),
                team_slug: "firstout".into(),
                role: "owner".into(),
                default_location_id: None,
                permissions: ["sales.customers".into()].into(),
            })?;
            tx.unit_of_work(|tx| {
                let customer = customer.parse().unwrap();
                let price_list = price_list.parse().unwrap();
                customers::update(
                    tx,
                    customer,
                    &CustomerChange {
                        name: Some(Some("Nested customer".into())),
                        ..Default::default()
                    },
                )?;
                customers::set_archived(tx, customer, true)?;
                price_lists::update(tx, price_list, "Nested price list", None)?;
                price_lists::set_archived(tx, price_list, true)?;
                Err::<(), _>(Error::conflict("synthetic caller rejection"))
            })
        })
        .unwrap_err();
    assert_eq!(declined.to_string(), "synthetic caller rejection");
    for (table, record) in [("customers", &customer), ("price_lists", &price_list)] {
        assert_eq!(column(&app, table, "name", record), "Checkpoint original");
        assert_eq!(column(&app, table, "is_archived", record), "false");
    }
}

#[actix_web::test]
async fn workspace_customer_archive_succeeds_when_the_committed_customer_becomes_invisible() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let record = insert(
        &app,
        "customers",
        json!({"name":"Workspace committed response failure"}),
    );
    let review = prepare(
        &owner,
        "customers",
        json!({"ids":[record], "action":"archive"}),
    )
    .await;
    assert_eq!(review["eligible_count"], 1);

    // Keep the write and its RETURNING row visible. The next transaction's reload sees
    // "Customer not found", a domain refusal, after the success is already durable.
    app.admin()
        .batch_execute(
            "CREATE TABLE workspace_test_archived (customer_id uuid PRIMARY KEY);
             GRANT SELECT ON workspace_test_archived TO fo_test_app;
             CREATE FUNCTION workspace_test_mark_archived() RETURNS trigger LANGUAGE plpgsql
             SECURITY DEFINER SET search_path = pg_catalog, public AS $$
             BEGIN INSERT INTO workspace_test_archived VALUES (NEW.id); RETURN NEW; END $$;
             CREATE TRIGGER workspace_test_mark_archived AFTER UPDATE ON customers
                 FOR EACH ROW WHEN (NEW.is_archived) EXECUTE FUNCTION workspace_test_mark_archived();
             CREATE POLICY workspace_test_hide_archived ON customers AS RESTRICTIVE
                 FOR SELECT TO fo_test_app USING (
                     NOT EXISTS (SELECT FROM workspace_test_archived WHERE customer_id = customers.id)
                 );",
        )
        .unwrap();

    let request = Uuid::new_v4();
    let body = json!({"preflight_token":review["preflight_token"], "request_id":request});
    let path = format!("{WORKSPACES}/customers/execute");
    let result = owner.post(&path, body.clone()).await.expect(200);
    assert_eq!(result["replayed"], false);
    assert_eq!(result["succeeded"], json!([record]));
    assert_eq!(result["failed"], json!([]));
    let customer = format!("/api/v1/customers/{record}");
    assert_eq!(owner.get(&customer).await.status(), 404);
    app.admin()
        .batch_execute("DROP POLICY workspace_test_hide_archived ON customers")
        .unwrap();
    assert_eq!(owner.get(&customer).await.expect(200)["is_archived"], true);
    let replay = owner.post(&path, body).await.expect(200);
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["succeeded"], result["succeeded"]);
    assert_eq!(replay["failed"], json!([]));
}
