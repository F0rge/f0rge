//! Public transfers cannot move stock attached to a pick.

use std::time::Duration;

use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{
        concurrency::RowLock,
        fulfilment::{confirmed_kit_pick, kit_on_hand, pick_transfers, unheld_kit_sale},
        ledger::{id_of, post_empty},
        rows::create,
        skus::{Kit, stocked_kit},
    },
};

/// A transfer of one kit's parts from the showroom to the warehouse.
fn kit_transfer(kit: &Kit, showroom: &str, warehouse: &str) -> Value {
    json!({
        "from_location_id": showroom,
        "to_location_id": warehouse,
        "lines": [{"sku_id": kit.table, "qty": 1}, {"sku_id": kit.chairs, "qty": 4}],
    })
}

/// Links a transfer to the only pick there is, as an earlier release or an import left it.
/// Production's `firstout_kit_rollback_guard` trigger, which Python's test schema lacks,
/// refuses this unless the writer says it knows kit history, as the app does in each transaction.
const LINK: &str = "UPDATE transfers SET pick_id = (SELECT id FROM picks)
    WHERE id = $1::uuid AND set_config('firstout.kit_snapshot_writer', '1', true) = '1'";

async fn status(client: &Client, transfer_id: &str) -> Value {
    let path = format!("/api/v1/transfers/{transfer_id}");
    client.get(&path).await.json()["status"].clone()
}

#[actix_web::test]
async fn test_public_transfer_cannot_attach_or_dispatch_a_sold_pick() {
    for kind in ["layby", "order"] {
        println!("{kind}");
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let showroom = app.location_id(&owner, "Bedfordview").await;
        let warehouse = app.location_id(&owner, "Kramerville").await;
        let kit = stocked_kit(&owner, "LINKED-TRANSFER", (&showroom, 2), (&showroom, 8)).await;
        let sale = unheld_kit_sale(&owner, kind, &kit.parent, &showroom).await;
        let pick = confirmed_kit_pick(&owner, &sale).await;
        let mut payload = kit_transfer(&kit, &showroom, &warehouse);
        let transfer = create(&owner, "transfers", payload.clone()).await;
        post_empty(&owner, &sale.issue).await.expect(200);
        // The normal issue path expects no pending staging transfer when issuing a confirmed
        // pick, so the draft is linked afterwards.
        assert_eq!(app.sql(LINK, &[&transfer]), 1);

        payload["pick_id"] = pick["id"].clone();
        let created = owner.post("/api/v1/transfers", payload).await;
        let dispatched =
            post_empty(&owner, &format!("/api/v1/transfers/{transfer}/dispatch")).await;
        created.expect(409);
        dispatched.expect(409);
        assert_eq!(status(&owner, &transfer).await, "draft");
        let linked = pick_transfers(&owner, id_of(&pick)).await;
        let linked: Vec<&str> = linked.iter().map(id_of).collect();
        assert_eq!(linked, [transfer.as_str()]);
        assert_eq!(kit_on_hand(&owner, &kit, &showroom).await, [0.0, 1.0, 4.0]);
        assert_eq!(kit_on_hand(&owner, &kit, &warehouse).await, [0.0; 3]);
    }
}

/// Python runs the invoice in a connection it keeps open and links the draft there. Here the
/// invoice is issued first and the transaction that links the draft is the one kept open: the
/// dispatch must wait for the transfer's row and decide from what it says afterwards.
#[actix_web::test]
async fn test_public_dispatch_rechecks_linkage_during_invoice_commit() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let warehouse = app.location_id(&owner, "Kramerville").await;
    let kit = stocked_kit(&owner, "TRANSFER-RACE", (&showroom, 2), (&showroom, 8)).await;
    let sale = unheld_kit_sale(&owner, "order", &kit.parent, &showroom).await;
    confirmed_kit_pick(&owner, &sale).await;
    let payload = kit_transfer(&kit, &showroom, &warehouse);
    let transfer = create(&owner, "transfers", payload).await;
    post_empty(&owner, &sale.issue).await.expect(200);

    let row = "SELECT id FROM transfers WHERE id = $1::uuid";
    let mut lock = RowLock::hold(&app, row, &transfer);
    lock.change(LINK, &transfer);
    let (client, path) = (
        owner.clone(),
        format!("/api/v1/transfers/{transfer}/dispatch"),
    );
    let dispatch = actix_web::rt::spawn(async move { post_empty(&client, &path).await });
    lock.wait_for_waiting(1).await;
    lock.release();
    let rejected = actix_web::rt::time::timeout(Duration::from_secs(10), dispatch)
        .await
        .expect("no answer")
        .unwrap();
    rejected.expect(409);

    assert_eq!(kit_on_hand(&owner, &kit, &showroom).await, [0.0, 1.0, 4.0]);
    assert_eq!(kit_on_hand(&owner, &kit, &warehouse).await, [0.0; 3]);
    assert_eq!(status(&owner, &transfer).await, "draft");
}

#[actix_web::test]
async fn test_cancel_legacy_pick_draft_then_retry_through_staging() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let warehouse = app.location_id(&owner, "Kramerville").await;
    let kit = stocked_kit(&owner, "LEGACY-PICK-DRAFT", (&warehouse, 1), (&showroom, 8)).await;
    let sale = unheld_kit_sale(&owner, "layby", &kit.parent, &showroom).await;
    let pick = confirmed_kit_pick(&owner, &sale).await;
    let chairs = json!({
        "from_location_id": showroom,
        "to_location_id": warehouse,
        "lines": [{"sku_id": kit.chairs, "qty": 4}],
    });
    let transfer = create(&owner, "transfers", chairs).await;
    assert_eq!(app.sql(LINK, &[&transfer]), 1);

    let path = format!("/api/v1/transfers/{transfer}");
    post_empty(&owner, &format!("{path}/dispatch"))
        .await
        .expect(409);
    let cancelled = post_empty(&owner, &format!("{path}/cancel"))
        .await
        .expect(200);
    assert_eq!(cancelled["status"], "cancelled");

    let staged = owner
        .post(
            &format!("/api/v1/picks/{}/complete", id_of(&pick)),
            json!({"staging_location_id": warehouse}),
        )
        .await
        .expect(200);
    assert_eq!(staged["status"], "picking");
    let transfers = pick_transfers(&owner, id_of(&pick)).await;
    let mut statuses: Vec<&str> = transfers
        .iter()
        .map(|row| row["status"].as_str().unwrap())
        .collect();
    statuses.sort_unstable();
    assert_eq!(statuses, ["cancelled", "in_transit"]);
    assert_eq!(kit_on_hand(&owner, &kit, &showroom).await, [0.0, 0.0, 4.0]);
    assert_eq!(kit_on_hand(&owner, &kit, &warehouse).await, [0.0, 1.0, 0.0]);
}
