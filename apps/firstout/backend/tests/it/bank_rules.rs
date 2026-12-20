//! B5 bank rules: suggest on unmatched CSV lines, apply journal, recode (#566).

use std::collections::{BTreeSet, HashMap};

use actix_web::rt::spawn;
use serde_json::{Value, json};

use crate::support::{
    Client, Response, TestApp,
    factories::{
        bank::{BANK_IMPORTS, import_path, line_path, upload},
        concurrency::RowLock,
        ledger::{account_balances, account_ids, create_books_period, id_of, list, post_empty},
    },
    row,
};

const BANK_RULES: &str = "/api/v1/bank-rules";

pub const TELEPHONE_CSV: &str = "Date,Description,Reference,Amount
2026-09-10,TELKOM TELEPHONE 082,TEL001,-450.00
";

pub async fn create_telephone_rule(owner: &Client, accounts: &HashMap<String, String>) -> Value {
    let rule = json!({
        "bank_account_id": accounts["1100"],
        "pattern": "TELEPHONE",
        "target_account_id": accounts["5000"],
    });
    owner.post(BANK_RULES, rule).await.expect(201)
}

/// A statement with one line the telephone rule posted to 5000.
struct Coded {
    app: TestApp,
    owner: Client,
    accounts: HashMap<String, String>,
    rule: Value,
    statement: Value,
    line: String,
    journal_id: String,
}

impl Coded {
    async fn new() -> Self {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let accounts = account_ids(&owner).await;
        let rule = create_telephone_rule(&owner, &accounts).await;
        let statement = upload(&owner, TELEPHONE_CSV).await;
        let line = line_path(&statement, 0);
        let applied = apply(&owner, &line, &rule).await.expect(200);
        let journal_id = applied["matched_journal_id"].as_str().unwrap().to_owned();
        Self {
            app,
            owner,
            accounts,
            rule,
            statement,
            line,
            journal_id,
        }
    }

    async fn recode(&self, account_id: &str) -> Response {
        recode(&self.owner, &self.line, account_id).await
    }

    async fn journal(&self) -> Value {
        let path = format!("/api/v1/journals/{}", self.journal_id);
        self.owner.get(&path).await.expect(200)
    }
}

async fn apply(owner: &Client, line: &str, rule: &Value) -> Response {
    let body = json!({"rule_id": rule["id"]});
    owner.post(&format!("{line}/apply-rule"), body).await
}

async fn recode(owner: &Client, line: &str, account_id: &str) -> Response {
    let body = json!({"account_id": account_id});
    owner.post(&format!("{line}/recode"), body).await
}

fn codes(journal: &Value) -> BTreeSet<&str> {
    list(&journal["lines"])
        .iter()
        .map(|line| line["account_code"].as_str().unwrap())
        .collect()
}

async fn unmatched_count(owner: &Client, code: &str) -> Value {
    let path = format!("{BANK_IMPORTS}/unmatched-counts");
    let counts = owner.get(&path).await.expect(200);
    row(&counts, "account_code", code)["unmatched_count"].clone()
}

/// A new expense account. Returns its ID.
async fn expense_account(owner: &Client, code: &str, name: &str) -> String {
    let body = json!({"code": code, "name": name, "type": "expense"});
    let account = owner.post("/api/v1/accounts", body).await.expect(201);
    id_of(&account).to_owned()
}

async fn archive(owner: &Client, account_id: &str) {
    let path = format!("/api/v1/accounts/{account_id}");
    owner
        .patch(&path, json!({"is_archived": true}))
        .await
        .expect(200);
}

#[actix_web::test]
async fn test_apply_telephone_rule_posts_journal_and_drops_unmatched() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let accounts = account_ids(&owner).await;
    let rule = create_telephone_rule(&owner, &accounts).await;

    let statement = upload(&owner, TELEPHONE_CSV).await;
    let line = &statement["lines"][0];
    assert_eq!(line["suggested_rule_id"], rule["id"]);
    assert_eq!(line["suggested_rule_pattern"], "TELEPHONE");
    assert_eq!(line["suggested_account_code"], "5000");
    assert_eq!(line["matched_journal_id"], Value::Null);
    assert_eq!(unmatched_count(&owner, "1100").await, 1);

    let applied = apply(&owner, &line_path(&statement, 0), &rule)
        .await
        .expect(200);
    assert_ne!(applied["matched_journal_id"], Value::Null);
    assert_eq!(applied["suggested_rule_id"], Value::Null);
    assert_eq!(unmatched_count(&owner, "1100").await, 0);

    let journal_id = applied["matched_journal_id"].as_str().unwrap();
    let posted = owner
        .get(&format!("/api/v1/journals/{journal_id}"))
        .await
        .expect(200);
    assert_eq!(posted["status"], "posted");
    assert_eq!(posted["document_type"], "manual");
    assert_eq!(posted["source"], "bank-rule");
    let number = posted["journal_number"].as_str().unwrap();
    assert!(number.starts_with("JE-"), "{number}");
    let expense = row(&posted["lines"], "account_code", "5000");
    assert_eq!(expense["debit_zar"], "450.00");
    assert_eq!(expense["credit_zar"], "0.00");
    let bank = row(&posted["lines"], "account_code", "1100");
    assert_eq!(bank["debit_zar"], "0.00");
    assert_eq!(bank["credit_zar"], "450.00");
}

#[actix_web::test]
async fn test_recode_journal_matched_line_to_other_expense() {
    let coded = Coded::new().await;

    // A rejected target leaves the original posting available for a valid recode.
    let archived = expense_account(&coded.owner, "9930", "Former expense").await;
    archive(&coded.owner, &archived).await;
    coded.recode(&archived).await.expect(409);
    let unchanged = coded.journal().await;
    assert_eq!(codes(&unchanged), BTreeSet::from(["1100", "5000"]));

    coded.recode(&coded.accounts["5010"]).await.expect(200);
    let journal = coded.journal().await;
    let line = |code: &str| row(&journal["lines"], "account_code", code);
    assert_eq!(line("5010")["debit_zar"], "450.00");
    assert_eq!(line("1100")["credit_zar"], "450.00");
    assert!(!codes(&journal).contains("5000"));
}

/// An earlier recode becomes visible after this request read the line and while it waits for
/// the journal. Python shows the same by changing the row under a cached object.
#[actix_web::test]
async fn test_recode_reloads_current_source_before_checking_postability() {
    let coded = Coded::new().await;
    let current = expense_account(&coded.owner, "9931", "B4 expense").await;
    archive(&coded.owner, &current).await;

    let entry = "SELECT id FROM journal_entries WHERE id = $1::uuid";
    let mut lock = RowLock::hold(&coded.app, entry, &coded.journal_id);
    let (owner, line) = (coded.owner.clone(), coded.line.clone());
    let target = coded.accounts["5010"].clone();
    let request = spawn(async move { recode(&owner, &line, &target).await });
    lock.wait_for_waiting(1).await;
    let recoded = coded.app.sql(
        "UPDATE journal_lines SET account_id = $1::uuid WHERE entry_id = $2::uuid AND account_id = $3::uuid",
        &[&current, &coded.journal_id, &coded.accounts["5000"]],
    );
    assert_eq!(recoded, 1);
    lock.release();

    let response = request.await.unwrap();
    assert_eq!(response.status(), 409);
    assert_eq!(response.detail(), "Account 9931 is archived");
}

#[actix_web::test]
async fn test_recode_refuses_a_journal_in_a_locked_books_period() {
    let coded = Coded::new().await;
    let period = create_books_period(&coded.owner, "2026-09-01", "2026-09-30").await;
    let lock = format!("/api/v1/books-periods/{}/lock", id_of(&period));
    post_empty(&coded.owner, &lock).await.expect(200);

    let refused = coded.recode(&coded.accounts["5010"]).await;
    assert_eq!(refused.status(), 409);
    assert_eq!(refused.detail(), "Books period is locked for this date");
    let journal = coded.journal().await;
    assert_eq!(codes(&journal), BTreeSet::from(["1100", "5000"]));
}

#[actix_web::test]
async fn test_inactive_rule_does_not_suggest() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let accounts = account_ids(&owner).await;
    let rule = create_telephone_rule(&owner, &accounts).await;
    let patched = owner
        .patch(
            &format!("{BANK_RULES}/{}", id_of(&rule)),
            json!({"is_active": false}),
        )
        .await
        .expect(200);
    assert_eq!(patched["is_active"], false);

    let statement = upload(&owner, TELEPHONE_CSV).await;
    let line = statement["lines"][0].as_object().unwrap();
    for field in [
        "suggested_rule_id",
        "suggested_rule_pattern",
        "suggested_account_code",
    ] {
        assert_eq!(line[field], Value::Null, "{field}");
    }
}

/// BR10: rules and recode never post straight to receivables, payables or VAT.
#[actix_web::test]
async fn test_bank_coding_refuses_control_accounts() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let accounts = account_ids(&owner).await;
    for code in ["1200", "2100", "2200"] {
        let rule = json!({
            "bank_account_id": accounts["1100"],
            "pattern": format!("SUPPLIER {code}"),
            "target_account_id": accounts[code],
        });
        let refused = owner.post(BANK_RULES, rule).await;
        assert_eq!(refused.status(), 400, "{}", refused.text());
        let detail = refused.detail();
        assert!(
            detail.ends_with("Use Match to settle an invoice or bill."),
            "{detail}"
        );
    }

    let rule = create_telephone_rule(&owner, &accounts).await;
    let edit = owner
        .patch(
            &format!("{BANK_RULES}/{}", id_of(&rule)),
            json!({"target_account_id": accounts["2100"]}),
        )
        .await;
    assert_eq!(edit.status(), 400);
    assert_eq!(
        edit.detail(),
        "2100 Accounts payable is a control account. Use Match to settle an invoice or bill."
    );

    // A rule saved before the check: it stays, but stops posting and the line says why.
    let saved = app.sql(
        "UPDATE bank_rules SET target_account_id = $1::uuid WHERE id = $2::uuid",
        &[&accounts["2100"], id_of(&rule)],
    );
    assert_eq!(saved, 1);
    let statement = upload(&owner, TELEPHONE_CSV).await;
    let line = &statement["lines"][0];
    assert_eq!(line["suggested_rule_id"], rule["id"]);
    let blocked = line["suggested_rule_blocked"].as_str().unwrap();
    assert!(
        blocked.starts_with("2100 Accounts payable is a control account"),
        "{blocked}"
    );
    let applied = apply(&owner, &line_path(&statement, 0), &rule).await;
    assert_eq!(applied.status(), 400);
    assert!(
        applied.detail().contains("Use Match"),
        "{}",
        applied.detail()
    );
    let after = owner.get(&import_path(&statement)).await.expect(200);
    assert_eq!(after["lines"][0]["matched_journal_id"], Value::Null);
    let payable = &account_balances(&owner).await["2100"];
    assert!(matches!(payable.as_str(), "0" | "0.00"), "{payable}");
    let rules = owner.get(BANK_RULES).await.expect(200);
    assert_eq!(rules[0]["id"], rule["id"]);
}

#[actix_web::test]
async fn test_recode_refuses_control_accounts() {
    let coded = Coded::new().await;
    let refused = coded.recode(&coded.accounts["1200"]).await;
    assert_eq!(refused.status(), 400);
    let detail = refused.detail();
    assert!(
        detail.starts_with("1200 Accounts receivable is a control account"),
        "{detail}"
    );
    let journal = coded.journal().await;
    assert_eq!(codes(&journal), BTreeSet::from(["1100", "5000"]));
}

/// BR9: a recode edits the posted journal in place, so it leaves a history entry.
#[actix_web::test]
async fn test_recode_records_who_and_which_accounts() {
    let coded = Coded::new().await;
    let journal = coded.journal().await;
    let journal_number = journal["journal_number"].as_str().unwrap();
    coded.recode(&coded.accounts["5010"]).await.expect(200);

    let note = format!(
        "Recoded bank line TELKOM TELEPHONE 082 (R -450.00) on {journal_number} \
         from 5000 Cost of goods sold to 5010 COGS – Seating."
    );
    for (document_type, document_id) in [
        ("journal", coded.journal_id.as_str()),
        ("bank_import", id_of(&coded.statement)),
    ] {
        let path =
            format!("/api/v1/books-events?document_type={document_type}&document_id={document_id}");
        let events = coded.owner.get(&path).await.expect(200);
        let recodes: Vec<&Value> = list(&events)
            .iter()
            .filter(|event| event["action"] == "updated")
            .collect();
        assert_eq!(recodes.len(), 1, "{document_type}: {events}");
        assert_eq!(recodes[0]["note"], note);
        assert_ne!(recodes[0]["actor_email"], Value::Null);
    }
    let history = coded
        .owner
        .get("/api/v1/audit/events?source=books")
        .await
        .expect(200);
    row(&history["items"], "summary", &note);

    coded.recode(&coded.accounts["5010"]).await.expect(400);
}

/// BR3: the voided journal no longer explains the bank line, so it is unmatched again.
#[actix_web::test]
async fn test_voiding_a_matched_journal_returns_the_line_to_the_queue() {
    let coded = Coded::new().await;
    let owner = &coded.owner;
    let void = format!("/api/v1/journals/{}/void", coded.journal_id);
    post_empty(owner, &void).await.expect(200);

    let statement = owner.get(&import_path(&coded.statement)).await.expect(200);
    let line = &statement["lines"][0];
    assert_eq!(line["matched_journal_id"], Value::Null);
    assert_eq!(line["suggested_rule_id"], coded.rule["id"]);
    let queue = owner
        .get(&format!("{BANK_IMPORTS}/unmatched-lines"))
        .await
        .expect(200);
    let queue: Vec<&str> = list(&queue).iter().map(id_of).collect();
    assert_eq!(queue, [id_of(&coded.statement["lines"][0])]);
    assert_eq!(unmatched_count(owner, "1100").await, 1);
    // The line can be coded again.
    let again = apply(owner, &coded.line, &coded.rule).await.expect(200);
    assert_ne!(again["matched_journal_id"], Value::Null);
    assert_ne!(again["matched_journal_id"], coded.journal_id);
}

#[actix_web::test]
async fn test_bank_rule_create_commits_before_a_failed_response_read() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let accounts = account_ids(&owner).await;
    app.sql(
        "CREATE FUNCTION public.deny_created_rule_read() RETURNS trigger
         LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public AS $$
         BEGIN
             REVOKE SELECT ON public.bank_rules FROM fo_test_app;
             RETURN NEW;
         END $$",
        &[],
    );
    app.sql(
        "CREATE CONSTRAINT TRIGGER deny_created_rule_read AFTER INSERT ON bank_rules
         DEFERRABLE INITIALLY DEFERRED FOR EACH ROW
         EXECUTE FUNCTION public.deny_created_rule_read()",
        &[],
    );
    let body = json!({
        "bank_account_id": accounts["1100"],
        "target_account_id": accounts["5000"],
        "pattern": "Post-commit read",
    });
    let failed = owner.post(BANK_RULES, body.clone()).await;
    assert_eq!(failed.status(), 500, "{}", failed.text());
    app.sql("GRANT SELECT ON public.bank_rules TO fo_test_app", &[]);
    let rules = owner.get(BANK_RULES).await.expect(200);
    assert_eq!(list(&rules).len(), 1);
    assert_eq!(rules[0]["pattern"], "Post-commit read");
    let retry = owner.post(BANK_RULES, body).await;
    assert_eq!(retry.status(), 409, "{}", retry.text());
}
