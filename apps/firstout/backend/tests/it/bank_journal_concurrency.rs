//! Competing bank journal matches on separate PostgreSQL connections.

use actix_web::rt::spawn;
use serde_json::json;

use crate::support::{
    TestApp,
    factories::{
        bank::{import_path, line_path, upload},
        concurrency::RowLock,
        ledger::{account_ids, id_of, list},
    },
};

#[actix_web::test]
async fn test_concurrent_manual_matches_can_only_claim_one_journal_side() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let accounts = account_ids(&owner).await;
    let journal = json!({
        "entry_date": "2026-09-02",
        "status": "posted",
        "lines": [
            {"account_id": accounts["5000"], "debit_zar": "250"},
            {"account_id": accounts["1100"], "credit_zar": "250"},
        ],
    });
    let journal = owner.post("/api/v1/journals", journal).await.expect(201);
    let csv = "Date,Description,Amount\n2026-09-02,First,-250\n2026-09-02,Second,-250\n";
    let statement = upload(&owner, csv).await;
    assert_eq!(list(&statement["lines"]).len(), 2);

    let entry = "SELECT id FROM journal_entries WHERE id = $1::uuid";
    let mut lock = RowLock::hold(&app, entry, id_of(&journal));
    let requests = [0, 1].map(|index| {
        let (owner, path) = (owner.clone(), line_path(&statement, index));
        let body = json!({"journal_id": journal["id"]});
        spawn(async move { owner.post(&format!("{path}/match"), body).await })
    });
    lock.wait_for_waiting(2).await;
    lock.release();
    let mut statuses = Vec::new();
    for request in requests {
        statuses.push(request.await.unwrap().status());
    }
    statuses.sort_unstable();
    assert_eq!(statuses, [200, 400]);

    let after = owner.get(&import_path(&statement)).await.expect(200);
    let matched = list(&after["lines"])
        .iter()
        .filter(|line| line["matched_journal_id"] == journal["id"])
        .count();
    assert_eq!(matched, 1);
}
