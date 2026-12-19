//! B0 manual journals (#561).

use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    TestApp,
    factories::{
        ledger::{account_balances, account_ids, id_of, list, manual_body, post_empty},
        roles::create_role,
        values::{dec, decimal},
    },
    row,
};

const JOURNALS: &str = "/api/v1/journals";

fn path_of(journal_id: &str) -> String {
    format!("{JOURNALS}/{journal_id}")
}

#[actix_web::test]
async fn test_owner_posts_balanced_journal_moves_coa_and_pnl() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let accounts = account_ids(&owner).await;
    let body = owner
        .post(JOURNALS, manual_body(&accounts, "posted"))
        .await
        .expect(201);
    assert_eq!(body["journal_number"], "JE-0001");
    assert_eq!(body["status"], "posted");
    assert_eq!(body["document_type"], "manual");
    assert_eq!(body["source"], "manual");
    assert_eq!(body["debit_total_zar"], "100.00");
    assert_eq!(body["credit_total_zar"], "100.00");

    let balances = account_balances(&owner).await;
    assert_eq!(balances["5000"], "100.00");
    assert_eq!(balances["1100"], "-100.00");

    let report = owner
        .get("/api/v1/reports/profit-loss?from=2026-09-01&to=2026-09-30")
        .await
        .expect(200);
    let cost = row(&report["expenses"], "code", "5000");
    assert_eq!(cost["amount_zar"], "100.00");
}

#[actix_web::test]
async fn test_unbalanced_journal_rejected() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let mut body = manual_body(&account_ids(&owner).await, "posted");
    body["lines"][1]["credit_zar"] = json!("50.00");
    assert_eq!(owner.post(JOURNALS, body).await.status(), 400);
}

#[actix_web::test]
async fn test_draft_excluded_from_balances_until_posted() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let accounts = account_ids(&owner).await;
    let before = account_balances(&owner).await;
    let created = owner
        .post(JOURNALS, manual_body(&accounts, "draft"))
        .await
        .expect(201);
    assert_eq!(created["status"], "draft");
    assert_eq!(created["journal_number"], "JE-0001");

    let after_draft = account_balances(&owner).await;
    assert_eq!(after_draft["5000"], before["5000"]);
    assert_eq!(after_draft["1100"], before["1100"]);

    let post = format!("{}/post", path_of(id_of(&created)));
    let posted = post_empty(&owner, &post).await.expect(200);
    assert_eq!(posted["status"], "posted");

    let after_post = account_balances(&owner).await;
    assert_eq!(after_post["5000"], "100.00");
    assert_eq!(after_post["1100"], "-100.00");
}

#[actix_web::test]
async fn test_void_keeps_history_and_nets_to_zero() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let accounts = account_ids(&owner).await;
    let created = owner
        .post(JOURNALS, manual_body(&accounts, "posted"))
        .await
        .expect(201);
    let original_id = id_of(&created);

    let voided = post_empty(&owner, &format!("{}/void", path_of(original_id)))
        .await
        .expect(200);
    assert_eq!(voided["status"], "voided");
    assert_eq!(voided["id"], original_id);
    let reversing_id = voided["voided_by_id"].as_str().unwrap();

    let original = owner.get(&path_of(original_id)).await.expect(200);
    assert_eq!(original["status"], "voided");

    let reversing = owner.get(&path_of(reversing_id)).await.expect(200);
    assert_eq!(reversing["status"], "posted");
    assert_eq!(reversing["memo"], "Void of JE-0001");
    assert_eq!(reversing["source"], "void");
    assert_eq!(reversing["journal_number"], "JE-0002");

    let listed = owner.get(JOURNALS).await.expect(200);
    row(&listed["items"], "id", original_id);
    row(&listed["items"], "id", reversing_id);

    let balances = account_balances(&owner).await;
    for code in ["5000", "1100"] {
        assert!(
            matches!(balances[code].as_str(), "0" | "0.00"),
            "{code}: {}",
            balances[code]
        );
    }
}

/// A Books role without stock.cost.view cannot reach a journal on Inventory by id, so it
/// cannot post or void one either; other journals work as before.
#[actix_web::test]
async fn test_journals_with_stock_cost_need_cost_access_to_post_or_void() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let accounts = account_ids(&owner).await;
    let journal = async |status: &str, debit_code: &str| -> String {
        let mut body = manual_body(&accounts, status);
        body["lines"][0]["account_id"] = json!(accounts[debit_code]);
        let created = owner.post(JOURNALS, body).await.expect(201);
        id_of(&created).to_owned()
    };
    let stock_draft = path_of(&journal("draft", "1300").await);
    let stock_posted = path_of(&journal("posted", "1300").await);
    let rent_draft = path_of(&journal("draft", "5000").await);

    let role = create_role(&owner, "Journal clerk", &["books.mutate"]).await;
    let clerk = app
        .staff("journal-clerk@example.com", role["slug"].as_str().unwrap())
        .await;
    for refused in [
        clerk.get(&stock_draft).await,
        post_empty(&clerk, &format!("{stock_draft}/post")).await,
        post_empty(&clerk, &format!("{stock_posted}/void")).await,
    ] {
        assert_eq!(refused.status(), 404);
        assert_eq!(refused.detail(), "Journal not found");
    }
    post_empty(&clerk, &format!("{rent_draft}/post"))
        .await
        .expect(200);

    let posted = post_empty(&owner, &format!("{stock_draft}/post"))
        .await
        .expect(200);
    let voided = post_empty(&owner, &format!("{stock_posted}/void"))
        .await
        .expect(200);
    assert_eq!(posted["status"], "posted");
    assert_eq!(voided["status"], "voided");
}

/// Voiding the reversal would put the voided journal's money back while it reads Voided.
#[actix_web::test]
async fn test_reversal_of_a_voided_journal_cannot_be_voided() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let accounts = account_ids(&owner).await;
    let original = owner
        .post(JOURNALS, manual_body(&accounts, "posted"))
        .await
        .expect(201);
    let original_path = path_of(id_of(&original));
    let voided = post_empty(&owner, &format!("{original_path}/void"))
        .await
        .expect(200);
    let reversal_path = path_of(voided["voided_by_id"].as_str().unwrap());
    let reversal = owner.get(&reversal_path).await.expect(200);
    assert_eq!(reversal["reverses_id"], original["id"]);
    assert_eq!(reversal["reverses_number"], original["journal_number"]);

    let again = post_empty(&owner, &format!("{reversal_path}/void")).await;
    assert_eq!(again.status(), 400);
    let number = original["journal_number"].as_str().unwrap();
    let reversal_number = reversal["journal_number"].as_str().unwrap();
    assert_eq!(
        again.detail(),
        format!(
            "{reversal_number} reverses {number} and cannot be reversed. To bring {number} back, \
             copy it to a new journal."
        )
    );
    let balances = account_balances(&owner).await;
    assert_eq!(dec(&balances["5000"]), dec("0"));
    let reversal = owner.get(&reversal_path).await.expect(200);
    assert_eq!(reversal["status"], "posted");
    let original = owner.get(&original_path).await.expect(200);
    assert_eq!(original.get("reverses_id"), Some(&Value::Null));
}

#[actix_web::test]
async fn test_draft_journal_can_be_edited_then_posted() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let accounts = account_ids(&owner).await;
    let draft = owner
        .post(JOURNALS, manual_body(&accounts, "draft"))
        .await
        .expect(201);
    let path = path_of(id_of(&draft));
    let edit = json!({
        "entry_date": "2026-09-15",
        "memo": "Rent, corrected",
        "lines": [
            {"account_id": accounts["5000"], "debit_zar": "120.00", "credit_zar": "0"},
            {"account_id": accounts["2100"], "debit_zar": "0", "credit_zar": "120.00"},
        ],
    });
    let body = owner.patch(&path, edit.clone()).await.expect(200);
    assert_eq!(body["journal_number"], draft["journal_number"]);
    assert_eq!(body["status"], "draft");
    assert_eq!(body["entry_date"], "2026-09-15");
    assert_eq!(body["memo"], "Rent, corrected");
    let mut lines: Vec<[&str; 3]> = list(&body["lines"])
        .iter()
        .map(|line| {
            ["account_code", "debit_zar", "credit_zar"].map(|name| line[name].as_str().unwrap())
        })
        .collect();
    lines.sort_unstable();
    assert_eq!(
        lines,
        [["2100", "0.00", "120.00"], ["5000", "120.00", "0.00"]]
    );
    let mut unbalanced = edit.clone();
    unbalanced["lines"][0]["debit_zar"] = json!("1.00");
    assert_eq!(owner.patch(&path, unbalanced).await.status(), 400);

    post_empty(&owner, &format!("{path}/post"))
        .await
        .expect(200);
    let balances = account_balances(&owner).await;
    assert_eq!(dec(&balances["5000"]), dec("120"));
    assert_eq!(dec(&balances["2100"]), dec("-120"));
    assert_eq!(dec(&balances["1100"]), dec("0"));

    assert_eq!(owner.patch(&path, edit.clone()).await.status(), 400);
    assert_eq!(owner.delete(&path).await.status(), 400);
    post_empty(&owner, &format!("{path}/void"))
        .await
        .expect(200);
    assert_eq!(owner.delete(&path).await.status(), 400);
    assert_eq!(owner.patch(&path, edit).await.status(), 400);
}

#[actix_web::test]
async fn test_draft_journal_can_be_deleted() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let accounts = account_ids(&owner).await;
    let new_draft = || manual_body(&accounts, "draft");
    let draft = owner.post(JOURNALS, new_draft()).await.expect(201);
    let path = path_of(id_of(&draft));
    assert_eq!(owner.delete(&path).await.status(), 204);
    let gone = owner.get(&path).await;
    assert_eq!(gone.status(), 404);
    assert_eq!(gone.detail(), "Journal not found");
    let listed = owner.get(JOURNALS).await.expect(200);
    assert!(
        list(&listed["items"])
            .iter()
            .all(|item| item["id"] != draft["id"])
    );
    // The number is not reused: the next journal leaves a gap.
    let following = owner.post(JOURNALS, new_draft()).await.expect(201);
    assert!(following["journal_number"].is_string());
    assert_ne!(following["journal_number"], draft["journal_number"]);

    let other = app.add_team("journal-draft-other").to_string();
    let stranger_id = Uuid::new_v4().to_string();
    app.sql(
        "INSERT INTO journal_entries (id, team_id, document_type, document_id, status, entry_date, journal_number, created_at)
         VALUES ($1::uuid, $2::uuid, 'manual', $1::uuid, 'draft', '2026-09-01', 'JE-OTHER-1', now())",
        &[&stranger_id, &other],
    );
    let stranger = path_of(&stranger_id);
    assert_eq!(owner.delete(&stranger).await.status(), 404);
    let edit = json!({"entry_date": "2026-09-01", "lines": new_draft()["lines"]});
    assert_eq!(owner.patch(&stranger, edit).await.status(), 404);
    let kept = app.rows(
        "SELECT id FROM journal_entries WHERE id = $1::uuid",
        &[&stranger_id],
    );
    assert_eq!(kept.len(), 1);
}

/// `money` reads JSON amounts; a missing field must not pass for zero.
#[test]
#[should_panic(expected = "not a decimal string")]
fn money_refuses_a_missing_amount() {
    decimal(&Value::Null);
}
