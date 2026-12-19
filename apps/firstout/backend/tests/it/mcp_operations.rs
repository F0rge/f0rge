//! Durable receipts and safe replay across the change from reviewed to direct writes.

use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, TestApp,
    factories::{
        mcp::{self, Mcp, TOKENS, TwoBusinesses, issue},
        values::text,
    },
};

const ACTION: &str = "transfers_dispatch";

async fn fixture() -> (TestApp, TwoBusinesses) {
    let app = TestApp::with_config(mcp::settings).await;
    let businesses = TwoBusinesses::new(&app);
    (app, businesses)
}

/// A receipt written by the release that asked an employee to confirm each write.
struct Historical {
    id: String,
    request_id: String,
    arguments: Value,
    /// The token that made the request, as `POST /mcp-tokens` answered.
    issued: Value,
}

impl Historical {
    /// The row with exactly the fields that release stored. A confirmed operation has a
    /// `result`, a pending one a time after which it expires.
    async fn write(
        app: &TestApp,
        businesses: &TwoBusinesses,
        result: Option<Value>,
        expires_in: Option<&str>,
    ) -> Self {
        let (team, person) = (&businesses.teams[0], &businesses.people[0]);
        let staff = businesses.staff(app, 0, 0);
        let issued = issue(&staff, "Work laptop", 30).await.expect(201);
        mcp::grant(app, &team.id, &team.reader_role, "stock.transfer");
        let [id, request_id, transfer_id] = [(); 3].map(|()| Uuid::new_v4().to_string());
        let arguments = json!({"transfer_id": transfer_id});
        let operation = json!({
            "id": id,
            "team_id": team.id,
            "user_id": person.id,
            "token_id": issued["token"]["id"],
            "token_version": issued["token"]["version"],
            "request_id": request_id,
            "action_name": ACTION,
            "arguments": arguments,
            "preview": {"quantity": "2"},
            "result": result,
            "completed_at": result.as_ref().map(|_| "now"),
            "confirmed_by": result.as_ref().map(|_| &person.id),
            "created_at": "now",
        });
        app.sql(
            "INSERT INTO mcp_operations
             SELECT * FROM jsonb_populate_record(NULL::mcp_operations, $1::jsonb)",
            &[&operation.to_string()],
        );
        if let Some(interval) = expires_in {
            app.sql(
                "UPDATE mcp_operations SET expires_at = now() + $2::interval WHERE id = $1::uuid",
                &[&id, interval],
            );
        }
        let mut events = vec![("write_requested", "mcp")];
        if result.is_some() {
            events.push(("write_confirmed", "firstout"));
        }
        for (action, source) in events {
            app.sql(
                "INSERT INTO mcp_action_activity (id, team_id, user_id, token_id, token_name,
                     action, source, result, occurred_at, action_name, operation_id)
                 SELECT gen_random_uuid(), o.team_id, o.user_id, o.token_id, t.name,
                     $2, $3, 'success', now(), o.action_name, o.id
                 FROM mcp_operations o JOIN mcp_tokens t ON t.id = o.token_id
                 WHERE o.id = $1::uuid",
                &[&id, action, source],
            );
        }
        Self {
            id,
            request_id,
            arguments,
            issued,
        }
    }

    fn mcp(&self, app: &TestApp) -> Mcp {
        Mcp::new(app.anonymous(), text(&self.issued["secret"]))
    }

    fn lookup(&self) -> Value {
        json!({"request_id": self.request_id})
    }

    fn change(&self, arguments: Value) -> Value {
        json!({"action": ACTION, "request_id": self.request_id, "arguments": arguments})
    }

    fn replay(&self) -> Value {
        self.change(self.arguments.clone())
    }

    /// The summary and origin of each audit event of this operation.
    async fn audit_summaries(&self, staff: &Client) -> Vec<(String, String)> {
        let path = format!("/api/v1/audit/events?source=mcp&q={}", self.id);
        let events = staff.get(&path).await.expect(200);
        let events = events["items"].as_array().unwrap().iter();
        events
            .map(|event| {
                assert_eq!(event["operation_id"], self.id);
                let field = |name: &str| text(&event[name]).to_owned();
                (field("summary"), field("origin"))
            })
            .collect()
    }
}

#[actix_web::test]
async fn test_old_unconfirmed_operation_is_terminal_and_staff_confirm_route_is_retired() {
    for expires_in in ["-60 minutes", "10 minutes"] {
        let (app, businesses) = fixture().await;
        let staff = businesses.staff(&app, 0, 0);
        let op = Historical::write(&app, &businesses, None, Some(expires_in)).await;
        let mcp = op.mcp(&app);
        let receipt = mcp.read("operations_lookup", op.lookup()).await;
        assert_eq!(receipt["status"], "not_executed", "{expires_in}");
        assert_eq!(
            (receipt.get("review_url"), receipt.get("result")),
            (None, None)
        );
        let summaries = op.audit_summaries(&staff).await;
        assert_eq!(summaries.len(), 1);
        assert!(summaries[0].0.contains("write requested"), "{summaries:?}");
        assert_eq!(summaries[0].1, "mcp");
        assert_eq!(mcp.write(&op.replay()).await, receipt);
        let conflicting = op.change(json!({"transfer_id": Uuid::new_v4()}));
        mcp.write_refused(&conflicting, "different change").await;

        let path = format!("/api/v1/mcp-operations/{}", op.id);
        assert_eq!(staff.get(&path).await.status(), 404);
        let confirm = format!("{path}/confirm");
        assert_eq!(staff.post(&confirm, Value::Null).await.status(), 404);
        let old = app.rows(
            "SELECT completed_at, result, confirmed_by FROM mcp_operations WHERE id = $1::uuid",
            &[&op.id],
        );
        assert_eq!(
            old,
            [json!({"completed_at": null, "result": null, "confirmed_by": null})]
        );
        let confirmed = app.rows(
            "SELECT id FROM mcp_action_activity
             WHERE operation_id = $1::uuid AND action = 'write_confirmed'",
            &[&op.id],
        );
        assert!(confirmed.is_empty());
    }
}

#[actix_web::test]
async fn test_completed_receipt_revalidates_scope_token_version_and_current_permissions() {
    let (app, businesses) = fixture().await;
    let home = &businesses.teams[0];
    let owner = businesses.staff(&app, 0, 0);
    let moved = json!({"status": "in_transit"});
    let op = Historical::write(&app, &businesses, Some(moved.clone()), None).await;
    let mcp = op.mcp(&app);
    let expected = json!({
        "operation_id": op.id,
        "request_id": op.request_id,
        "action": ACTION,
        "status": "completed",
        "result": moved,
    });
    let lookup = || op.lookup();
    assert_eq!(mcp.read("operations_lookup", lookup()).await, expected);
    assert_eq!(mcp.write(&op.replay()).await, expected);
    let summaries = op.audit_summaries(&owner).await;
    let has = |words: &str, origin: &str| {
        let mut events = summaries.iter();
        events.any(|(summary, from)| summary.contains(words) && from == origin)
    };
    assert!(has("write requested", "mcp"), "{summaries:?}");
    assert!(has("write confirmed", "firstout"), "{summaries:?}");
    assert!(
        summaries
            .iter()
            .all(|(summary, _)| !summary.contains("write completed"))
    );
    let paused = mcp.on(app
        .reconfigured(|config| config.mcp_writes_enabled = false)
        .await);
    assert_eq!(paused.read("operations_lookup", lookup()).await, expected);

    // Another token of the same person, a colleague's, and the same person's elsewhere.
    for (person, team) in [(0, 0), (1, 0), (0, 1)] {
        let staff = businesses.staff(&app, person, team);
        let other = issue(&staff, "Other token", 30).await.expect(201);
        let other = Mcp::new(app.anonymous(), text(&other["secret"]));
        other.read_refused("operations_lookup", lookup(), "").await;
    }

    let clerk = &app.fakes().clerk;
    clerk.records().removed_membership = Some((
        businesses.people[0].clerk_user_id.to_owned(),
        home.clerk_org_id(),
    ));
    let call = json!({
        "name": "run_read",
        "arguments": {"action": "operations_lookup", "arguments": lookup()},
    });
    assert_eq!(mcp.send("tools/call", call).await.status(), 401);
    clerk.records().removed_membership = None;

    let revoked = app.sql(
        "DELETE FROM role_permissions WHERE team_id = $1::uuid AND key = 'stock.transfer'",
        &[&home.id],
    );
    assert_eq!(revoked, 1);
    mcp.read_refused("operations_lookup", lookup(), "").await;
    mcp.write_refused(&op.replay(), "").await;
    mcp::grant(&app, &home.id, &home.reader_role, "stock.transfer");
    // Proves the refusals below come from the rotation.
    assert_eq!(mcp.read("operations_lookup", lookup()).await, expected);

    let token = &op.issued["token"];
    let path = format!("{TOKENS}/{}/rotate", text(&token["id"]));
    let rotated = owner
        .post(&path, json!({"version": token["version"]}))
        .await;
    let rotated = Mcp::new(app.anonymous(), text(&rotated.expect(200)["secret"]));
    rotated
        .read_refused("operations_lookup", lookup(), "")
        .await;
    rotated.write_refused(&op.replay(), "").await;
}
