//! Stock transfers made by staff and through MCP at the same time.
//!
//! Python calls the action handlers in sessions of its own. Here the same person uses their
//! MCP token and the staff API, so every step is a real request.

use futures_util::future::join;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, Response, TestApp,
    factories::{
        concurrency::RowLock,
        ledger::{id_of, post_empty},
        mcp::{self, Mcp, remove_trigger, write},
        rows::{business_with_owner, insert, owner_id},
        skus::insert_sku,
        stock::add_receipt,
        values::{dec, decimal, text},
    },
};

const TRANSFERS: &str = "/api/v1/transfers";

/// 1.25 of one SKU at Kramerville, which costs R40.00, and the owner with a token.
struct Warehouse {
    app: TestApp,
    owner: Client,
    mcp: Mcp,
    sku_id: String,
    source: String,
    destination: String,
}

impl Warehouse {
    async fn new() -> Self {
        let app = TestApp::with_config(mcp::settings).await;
        let owner = app.owner().await;
        let (mcp, _) = mcp::connect(&app, &owner).await;
        let sku_id = insert_sku(&app, "RACE-EXISTING").to_string();
        let source = app.location_id(&owner, "Kramerville").await;
        let destination = app.location_id(&owner, "Bedfordview").await;
        add_receipt(&app, &sku_id, &source, None, "1.25", "40.00");
        Self {
            app,
            owner,
            mcp,
            sku_id,
            source,
            destination,
        }
    }

    fn draft_body(&self, lines: usize) -> Value {
        let line = json!({"sku_id": self.sku_id, "qty": 1.25});
        json!({
            "from_location_id": self.source,
            "to_location_id": self.destination,
            "lines": vec![line; lines],
        })
    }

    /// A draft made through MCP, with its whole receipt.
    async fn mcp_draft(&self) -> Value {
        let mut arguments = self.draft_body(1);
        arguments["lines"][0]["qty"] = json!("1.25");
        let change = write("transfers_create_draft", arguments);
        self.mcp.write(&change).await["result"].clone()
    }

    /// A draft made by staff. Returns its ID.
    async fn staff_draft(&self, lines: usize) -> String {
        let body = self.draft_body(lines);
        let draft = self.owner.post(TRANSFERS, body).await.expect(201);
        id_of(&draft).to_owned()
    }

    /// Only picking makes linked transfers, so the link is written as a row.
    fn link_to_a_pick(&self, transfer_id: &str) {
        let pick = insert(
            &self.app,
            "picks",
            json!({"number": "PICK-TEST", "source_type": "till", "status": "confirmed"}),
        );
        self.app.sql(
            "UPDATE transfers SET pick_id = $2::uuid WHERE id = $1::uuid",
            &[transfer_id, &pick],
        );
    }

    async fn staff_dispatch(&self, transfer_id: &str) -> Response {
        post_empty(&self.owner, &format!("{TRANSFERS}/{transfer_id}/dispatch")).await
    }

    fn status(&self, transfer_id: &str) -> Value {
        self.app.value(
            "SELECT to_jsonb(status) AS value FROM transfers WHERE id = $1::uuid",
            &[transfer_id],
        )
    }

    fn on_hand(&self, location_id: &str) -> Value {
        self.app.value(
            "SELECT to_jsonb(on_hand::text) AS value FROM location_stock
             WHERE sku_id = $1::uuid AND location_id = $2::uuid",
            &[&self.sku_id, location_id],
        )
    }
}

fn change(action: &str, transfer_id: &str) -> Value {
    write(action, json!({"transfer_id": transfer_id}))
}

/// Exactly one of the two must be done. The other is a conflict, which staff get as a 409
/// and MCP as a refused tool call with the same sentence. Returns whether MCP won.
#[track_caller]
fn one_conflict(mcp: &Value, staff: &Response, conflict: &str) -> bool {
    if mcp["isError"] == false {
        assert_eq!(mcp["structuredContent"]["status"], "completed");
        assert_eq!((staff.status(), staff.detail().as_str()), (409, conflict));
        return true;
    }
    assert_eq!(mcp["isError"], true, "{mcp}");
    let message = text(&mcp["content"][0]["text"]);
    assert!(message.ends_with(conflict), "{message}");
    staff.expect(200);
    false
}

async fn competing(same_draft: bool) {
    let shop = Warehouse::new().await;
    let first = shop.mcp_draft().await;
    let second = if same_draft {
        first.clone()
    } else {
        shop.mcp_draft().await
    };
    let (first, second) = (text(&first["transfer_id"]), text(&second["transfer_id"]));

    // Both have read their transfer before either may move the stock.
    let lock_stock = || {
        let stock = "SELECT id FROM location_stock WHERE sku_id = $1::uuid";
        RowLock::hold(&shop.app, stock, &shop.sku_id)
    };
    let mut stock = lock_stock();
    let dispatch = change("transfers_dispatch", first);
    let (by_mcp, (by_staff, ())) = join(
        shop.mcp.tool("run_write", dispatch),
        join(shop.staff_dispatch(second), async {
            stock.wait_for_waiting(2).await;
            stock.release();
        }),
    )
    .await;
    let conflict = match same_draft {
        true => "Transfer is not a draft",
        false => "Insufficient on-hand quantity",
    };
    let shipped = match one_conflict(&by_mcp, &by_staff, conflict) {
        true => first,
        false => second,
    };

    let path = format!("{TRANSFERS}/{shipped}");
    let actor = owner_id(&shop.app);
    let transfer = shop.owner.get(&path).await.expect(200);
    assert_eq!(transfer["dispatched_by_user_id"], actor);
    let counted = |quantity: &str| {
        let line = json!({"line_id": transfer["lines"][0]["id"], "qty_received": quantity});
        json!({"transfer_id": shipped, "lines": [line]})
    };
    shop.mcp
        .write_refused(
            &write("transfers_receive", counted("1.20")),
            "qty_received must equal qty_dispatched",
        )
        .await;

    let mut row = RowLock::hold(
        &shop.app,
        "SELECT id FROM transfers WHERE id = $1::uuid",
        shipped,
    );
    let by_hand = json!({"lines": [
        {"line_id": transfer["lines"][0]["id"], "qty_received": 1.25},
    ]});
    let (by_mcp, (by_staff, ())) = join(
        shop.mcp
            .tool("run_write", write("transfers_receive", counted("1.25"))),
        join(
            shop.owner.post(&format!("{path}/receive"), by_hand),
            async {
                row.wait_for_waiting(2).await;
                row.release();
            },
        ),
    )
    .await;
    one_conflict(&by_mcp, &by_staff, "Transfer is not in transit");
    assert_eq!(decimal(&shop.on_hand(&shop.source)), dec("0"));
    assert_eq!(decimal(&shop.on_hand(&shop.destination)), dec("1.25"));
    let transfer = shop.owner.get(&path).await.expect(200);
    assert_eq!(transfer["received_by_user_id"], actor);
    assert_eq!(transfer["lines"][0]["qty_received"], 1.25);
}

#[actix_web::test]
async fn test_mcp_and_staff_competing_for_stock() {
    // One draft for both, then a draft each for the last units.
    competing(true).await;
    competing(false).await;
}

#[actix_web::test]
async fn test_stocktake_start_waits_for_committed_dispatch() {
    let shop = Warehouse::new().await;
    let receipt = shop.mcp_draft().await;
    assert_eq!(receipt["href"], "/transfers");
    let dispatch = change("transfers_dispatch", text(&receipt["transfer_id"]));

    // The dispatch has moved the stock and is about to save its receipt and audit entry. A
    // count that starts now must not take the opening quantity from before.
    let sku = shop.sku_id.parse::<Uuid>().unwrap();
    let source = shop.source.parse::<Uuid>().unwrap();
    let moved = format!(
        "IF (SELECT on_hand FROM location_stock
             WHERE sku_id = '{sku}' AND location_id = '{source}') IS DISTINCT FROM 0 THEN
             RAISE EXCEPTION 'receipt before stock movement';
         END IF;"
    );
    let mut receipts = mcp::pause_inserts_after(&shop.app, "mcp_operations", &moved);
    let count = json!({"location_id": shop.source});
    let (dispatched, sheet) = join(shop.mcp.write(&dispatch), async {
        receipts.wait_for_waiting(1).await;
        // The movement is visible to the receipt writer but still private to it.
        assert_eq!(decimal(&shop.on_hand(&shop.source)), dec("1.25"));
        let start = shop.owner.post("/api/v1/stocktakes", count);
        let (sheet, ()) = join(start, async {
            receipts.wait_for_waiting(2).await;
            receipts.release();
        })
        .await;
        sheet.expect(201)
    })
    .await;
    remove_trigger(&shop.app);
    assert_eq!(dispatched["status"], "completed");
    assert_eq!(dispatched["result"]["status"], "in_transit");
    let lines = sheet["lines"].as_array().unwrap();
    let line = lines.iter().find(|line| line["sku_id"] == shop.sku_id);
    assert_eq!(line.unwrap()["expected_qty"], 0.0);
}

#[actix_web::test]
async fn test_direct_dispatch_keeps_nonstandalone_or_large_transfers_in_warehouse() {
    let shop = Warehouse::new().await;
    let linked = shop.staff_draft(1).await;
    shop.link_to_a_pick(&linked);
    let large = shop.staff_draft(51).await;
    for (transfer, message) in [(&linked, "linked to a pick"), (&large, "50 lines")] {
        shop.mcp
            .write_refused(&change("transfers_dispatch", transfer), message)
            .await;
        assert_eq!(shop.status(transfer), "draft");
    }
    assert_eq!(decimal(&shop.on_hand(&shop.source)), dec("1.25"));
}

#[actix_web::test]
async fn test_cancel_draft_leaves_shipped_and_pick_linked_transfers() {
    let shop = Warehouse::new().await;
    let plain = shop.staff_draft(1).await;
    let linked = shop.staff_draft(1).await;
    shop.link_to_a_pick(&linked);
    let shipped = shop.staff_draft(1).await;
    shop.staff_dispatch(&shipped).await.expect(200);
    let cancel = |transfer: &str| change("transfers_cancel_draft", transfer);

    // A token of another business does not reach the transfer.
    let (_, stranger) = business_with_owner(&shop.app, "elsewhere");
    let (elsewhere, _) = mcp::connect(&shop.app, &stranger).await;
    elsewhere
        .write_refused(&cancel(&plain), "Transfer not found")
        .await;
    assert_eq!(shop.status(&plain), "draft");

    let receipt = shop.mcp.write(&cancel(&plain)).await["result"].clone();
    assert_eq!(receipt["status"], "cancelled");
    assert_eq!(receipt["transfer_id"], plain);
    for (transfer, message) in [
        (&linked, "linked to a pick"),
        (&shipped, "Transfer is not a draft"),
        (&plain, "Transfer is not a draft"),
    ] {
        shop.mcp.write_refused(&cancel(transfer), message).await;
    }
    assert_eq!(shop.status(&plain), "cancelled");
    assert_eq!(shop.status(&linked), "draft");
    assert_eq!(shop.status(&shipped), "in_transit");
    // Only the dispatch moved stock: nothing was restocked or taken by a cancel.
    assert_eq!(decimal(&shop.on_hand(&shop.source)), dec("0"));
}

/// The second half of the Python test makes actions with broken declarations. It is a unit
/// test of the code that declares them.
#[actix_web::test]
async fn test_catalogue_fails_closed() {
    let shop = Warehouse::new().await;
    let name = "transfers_cancel_draft";
    let listed = shop.mcp.listed().await;
    let matching: Vec<_> = listed.iter().filter(|it| it.name == name).collect();
    assert_eq!(matching.len(), 1);
    assert_eq!(matching[0].effect, "write");
    let permissions = mcp::action_permissions(&shop.app).await;
    assert_eq!(
        permissions[name].iter().copied().collect::<Vec<_>>(),
        ["stock.transfer"]
    );
    let transfer_id = Uuid::new_v4().to_string();
    // Accepted arguments: the action looks for the transfer.
    shop.mcp
        .write_refused(&change(name, &transfer_id), "Transfer not found")
        .await;
    for arguments in [
        json!({}),
        json!({"transfer_id": "TRF-0001"}),
        json!({"transfer_id": transfer_id, "force": true}),
    ] {
        shop.mcp
            .write_refused(&write(name, arguments), "Invalid arguments")
            .await;
    }
}

#[actix_web::test]
async fn cancel_checks_token_team_even_when_the_draft_is_visible() {
    use firstout_backend::{
        application::{mcp_domains, transfers},
        domain::error::{Error, Kind},
    };

    let shop = Warehouse::new().await;
    let team = shop.app.team_id();
    let user = owner_id(&shop.app).parse().unwrap();
    let mismatched = shop.app.add_team("mcp-token-other-team");
    let plain = shop.staff_draft(1).await;
    let linked = shop.staff_draft(1).await;
    shop.link_to_a_pick(&linked);
    let large = shop.staff_draft(51).await;
    let inventory = shop.on_hand(&shop.source);
    let plain_id = plain.parse().unwrap();
    let assert_refusal = |error: Error, expected, message: &str| {
        let Error::Refused(error) = error else {
            panic!("expected a typed MCP domain refusal");
        };
        assert_eq!(error.kind, expected);
        assert_eq!(error.detail, message);
    };

    shop.app.tx(|tx| {
        // This transaction can see the target even though the token disagrees with it.
        assert_eq!(transfers::get(tx, plain_id, user)?.id, plain_id);
        for (error, kind, message) in [
            (
                mcp_domains::cancel_draft(tx, mismatched, plain_id).unwrap_err(),
                Kind::NotFound,
                "Transfer not found",
            ),
            (
                mcp_domains::dispatch(tx, team, user, linked.parse().unwrap()).unwrap_err(),
                Kind::Conflict,
                "Complete transfers linked to a pick in the warehouse",
            ),
            (
                mcp_domains::dispatch(tx, team, user, large.parse().unwrap()).unwrap_err(),
                Kind::Validation,
                "Process transfers with more than 50 lines in the warehouse",
            ),
        ] {
            assert_refusal(error, kind, message);
        }
        Ok(())
    });
    assert_eq!(shop.status(&plain), "draft");
    assert_eq!(shop.status(&linked), "draft");
    assert_eq!(shop.status(&large), "draft");
    assert_eq!(shop.on_hand(&shop.source), inventory);

    let cancelled = shop
        .app
        .tx(|tx| mcp_domains::cancel_draft(tx, team, plain_id));
    assert_eq!(cancelled["transfer_id"], plain);
    assert_eq!(cancelled["status"], "cancelled");
    assert_eq!(shop.status(&plain), "cancelled");
    assert_eq!(shop.on_hand(&shop.source), inventory);
}
