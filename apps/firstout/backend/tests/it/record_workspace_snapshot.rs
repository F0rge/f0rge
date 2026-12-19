//! Workspace matching and signed revisions share one database snapshot.

use serde_json::{Value, json};

use crate::support::{
    TestApp,
    factories::{record_workspace::prepare, rows::insert, values::text},
};

/// Python renames the record right after the request's first SELECT of its table. No hook
/// reaches into a request here, so the table is locked instead: the request has begun, and
/// its snapshot with it, when it waits to read the table; then the rename commits and it goes
/// on. A request that reads without a snapshot, or the index and the page in two, sees
/// "Renamed" and finds nothing.
#[actix_web::test]
async fn test_concurrent_renames_keep_selection_at_query_time() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let other = app.add_team("workspace-snapshot-other");
    for (resource, table) in [("suppliers", "suppliers"), ("price-lists", "price_lists")] {
        let record = insert(&app, table, json!({"name": "Before selection"}));
        let foreign = json!({"team_id": other, "name": "Before selection"});
        insert(&app, table, foreign);
        let rename = format!(
            "LOCK TABLE {table} IN ACCESS EXCLUSIVE MODE;
             UPDATE {table} SET name = 'Renamed' WHERE id = '{record}'"
        );
        let path = format!("/api/v1/record-workspaces/{resource}/query");
        let mut page = Value::Null;
        app.overtake(&rename, async {
            let body = json!({"q": "Before", "include_items": false});
            let answer = owner.post(&path, body).await;
            page = answer.expect(200);
            answer
        })
        .await;
        let names: Vec<&str> = page["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| text(&row["name"]))
            .collect();
        assert_eq!(names, ["Before selection"], "{resource}");
        assert_eq!(page["selection_ids"], json!([record]), "{resource}");
        let body = json!({"action": "archive", "selection_token": page["selection_token"]});
        let review = prepare(&owner, resource, body).await;
        assert_eq!(review["eligible_count"], 0, "{resource}");
        assert_eq!(
            review["blocked"][0]["reason"],
            "Record changed since selection; refresh and review again"
        );
    }
}
