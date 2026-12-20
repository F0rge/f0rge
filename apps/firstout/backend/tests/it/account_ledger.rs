//! One account's ledger: running balances, source documents, cost access and tenancy.

use std::collections::HashMap;

use rust_decimal::Decimal;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, Response, TestApp,
    factories::{
        customers::create_customer,
        invoices::create_invoice,
        ledger::{account_ids, foreign_account, id_of, list, post_empty},
        roles::create_role,
        values::{dec, decimal},
    },
};

type Ids = HashMap<String, String>;

struct Entry<'a> {
    debit: &'a str,
    credit: &'a str,
    amount: &'a str,
    date: &'a str,
    memo: &'a str,
    status: &'a str,
}

async fn journal_with(client: &Client, ids: &Ids, entry: Entry<'_>) -> Value {
    let body = json!({
        "entry_date": entry.date,
        "memo": entry.memo,
        "status": entry.status,
        "lines": [
            {"account_id": ids[entry.debit], "debit_zar": entry.amount, "credit_zar": "0"},
            {"account_id": ids[entry.credit], "debit_zar": "0", "credit_zar": entry.amount},
        ],
    });
    client.post("/api/v1/journals", body).await.expect(201)
}

async fn journal(
    client: &Client,
    ids: &Ids,
    (debit, credit): (&str, &str),
    amount: &str,
    date: &str,
    memo: &str,
) -> Value {
    let status = "posted";
    let entry = Entry {
        debit,
        credit,
        amount,
        date,
        memo,
        status,
    };
    journal_with(client, ids, entry).await
}

async fn ledger(client: &Client, account_id: &str) -> Response {
    let path = format!("/api/v1/accounts/{account_id}/ledger?from=2026-09-01&to=2026-09-30");
    client.get(&path).await
}

/// Python's `AccountCRUD.get_balances` for one account, from its journal lines.
fn balance(app: &TestApp, account_id: &str, from: &str, as_of: &str) -> Decimal {
    let net = app.value(
        "SELECT to_jsonb((coalesce(sum(l.debit_zar), 0) - coalesce(sum(l.credit_zar), 0))::text) AS value
         FROM journal_lines l JOIN journal_entries e ON e.id = l.entry_id
         WHERE e.status <> 'draft' AND l.account_id = $1::uuid
           AND e.entry_date >= $2::date AND e.entry_date <= $3::date",
        &[account_id, from, as_of],
    );
    decimal(&net)
}

#[actix_web::test]
async fn test_account_ledger_running_balance_is_right_for_every_row() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let ids = account_ids(&owner).await;
    let bank_to = |other| ("1100", other);
    journal(
        &owner,
        &ids,
        bank_to("3000"),
        "1000.00",
        "2026-08-15",
        "Opening cash",
    )
    .await;
    journal(
        &owner,
        &ids,
        bank_to("4000"),
        "200.00",
        "2026-09-02",
        "Cash sale",
    )
    .await;
    let paid = ("5000", "1100");
    let rent = journal(&owner, &ids, paid, "50.00", "2026-09-05", "Rent").await;
    journal(&owner, &ids, paid, "30.00", "2026-09-10", "Wages").await;
    let draft = Entry {
        debit: "5000",
        credit: "1100",
        amount: "999.00",
        date: "2026-09-11",
        memo: "Entry",
        status: "draft",
    };
    journal_with(&owner, &ids, draft).await;
    journal(
        &owner,
        &ids,
        bank_to("4000"),
        "7.00",
        "2026-10-01",
        "Next month",
    )
    .await;
    post_empty(&owner, &format!("/api/v1/journals/{}/void", id_of(&rent)))
        .await
        .expect(200);

    let page = ledger(&owner, &ids["1100"]).await.expect(200);
    assert!(page.get("total").is_none());
    // Every posting in the period; the draft and October left out.
    let rows = list(&page["items"]);
    let memos: Vec<&Value> = rows.iter().map(|row| &row["memo"]).collect();
    let void_memo = format!("Void of {}", rent["journal_number"].as_str().unwrap());
    assert_eq!(memos, ["Cash sale", "Rent", &void_memo, "Wages"]);
    assert_eq!(decimal(&page["opening_zar"]), dec("1000"));
    let balances: Vec<Decimal> = rows
        .iter()
        .map(|row| decimal(&row["balance_zar"]))
        .collect();
    assert_eq!(balances, [1200, 1150, 1200, 1170].map(Decimal::from));
    // Each row's balance is the opening plus every posting up to and including it.
    let mut running = decimal(&page["opening_zar"]);
    for row in rows {
        running += decimal(&row["debit_zar"]) - decimal(&row["credit_zar"]);
        assert_eq!(decimal(&row["balance_zar"]), running);
    }
    assert_eq!(running, decimal(&page["closing_zar"]));
    assert_eq!(running, dec("1170"));
    assert_eq!(rows[1]["status"], "voided");
    assert_eq!(rows[2]["status"], "posted");
    // A bank account says whether it is reconciled.
    assert_eq!(rows[0]["reconciled"], json!(false));

    let closing = balance(&app, &ids["1100"], "-infinity", "2026-09-30");
    let movement = balance(&app, &ids["1100"], "2026-09-01", "2026-09-30");
    assert_eq!(decimal(&page["closing_zar"]), closing);
    assert_eq!(
        decimal(&page["closing_zar"]) - decimal(&page["opening_zar"]),
        movement
    );
    assert_eq!(
        decimal(&page["debit_zar"]) - decimal(&page["credit_zar"]),
        movement
    );

    let sales = ledger(&owner, &ids["4000"]).await.expect(200);
    assert_eq!(list(&sales["items"])[0]["reconciled"], Value::Null);
    assert!(sales["items"][0].get("reconciled").is_some());
}

#[actix_web::test]
async fn test_account_ledger_names_source_document_and_reconciliation() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let ids = account_ids(&owner).await;
    let customer = create_customer(&owner, "Invoice Customer").await;
    let invoice = create_invoice(&owner, &customer, "2026-09-03", "100.00", "Table").await;
    let debtors = ledger(&owner, &ids["1200"]).await.expect(200);
    let rows: Vec<&Value> = list(&debtors["items"])
        .iter()
        .filter(|row| row["document_type"] == "invoice")
        .collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["document_number"], invoice["invoice_number"]);
    assert_eq!(rows[0]["document_id"], invoice["id"]);
    assert_eq!(rows[0]["party"], invoice["customer_name"]);
    assert!(invoice["customer_name"].is_string());

    let cash = journal(
        &owner,
        &ids,
        ("1100", "4000"),
        "40.00",
        "2026-09-04",
        "Banked",
    )
    .await;
    let statement = Uuid::new_v4().to_string();
    app.sql(
        "INSERT INTO bank_imports (id, filename, line_count, account_id, created_at, updated_at)
         VALUES ($1::uuid, 's.csv', 1, $2::uuid, now(), now())",
        &[&statement, &ids["1100"]],
    );
    app.sql(
        "INSERT INTO bank_import_lines (id, import_id, transaction_date, description, amount_zar, matched_journal_id, created_at, updated_at)
         VALUES (gen_random_uuid(), $1::uuid, '2026-09-04', 'Deposit', 40.00, $2::uuid, now(), now())",
        &[&statement, id_of(&cash)],
    );
    let bank = ledger(&owner, &ids["1100"]).await.expect(200);
    let banked: Vec<&Value> = list(&bank["items"])
        .iter()
        .filter(|row| row["memo"] == "Banked")
        .collect();
    assert_eq!(banked.len(), 1);
    assert_eq!(banked[0]["reconciled"], json!(true));
}

#[actix_web::test]
async fn test_account_ledger_follows_cost_access_and_tenancy() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let ids = account_ids(&owner).await;
    let bought = ("1300", "1100");
    journal(&owner, &ids, bought, "60.00", "2026-09-02", "Stock bought").await;
    journal(
        &owner,
        &ids,
        ("5000", "1100"),
        "10.00",
        "2026-09-03",
        "Rent",
    )
    .await;
    let other = app.add_team("account-ledger-other");
    let stranger = foreign_account(&app, other, "9900", "Theirs", false);
    let hidden = ledger(&owner, &stranger).await;
    assert_eq!(hidden.status(), 404);
    assert_eq!(hidden.detail(), "Account not found");
    let bank = ledger(&owner, &ids["1100"]).await.expect(200);
    assert_eq!(list(&bank["items"]).len(), 2);

    let role = create_role(&owner, "Ledger clerk", &["books.mutate"]).await;
    let clerk = app
        .staff("ledger-nocost@example.com", role["slug"].as_str().unwrap())
        .await;
    let bank = ledger(&clerk, &ids["1100"]).await.expect(200);
    let memos: Vec<&Value> = list(&bank["items"])
        .iter()
        .map(|row| &row["memo"])
        .collect();
    assert_eq!(memos, ["Rent"]);
    assert_eq!(decimal(&bank["closing_zar"]), dec("-10"));
    assert_eq!(ledger(&clerk, &ids["1300"]).await.status(), 404);
}

pub(crate) async fn wait_for_advisory(app: &TestApp, sql: &str) {
    use std::time::Duration;

    actix_web::rt::time::timeout(Duration::from_secs(8), async {
        while app.value(
            "SELECT to_jsonb(EXISTS (
                 SELECT 1 FROM pg_stat_activity
                 WHERE datname = current_database() AND wait_event = 'advisory'
                   AND query LIKE $1
             )) AS value",
            &[sql],
        ) != true
        {
            actix_web::rt::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("the report never reached its database barrier: {sql}"));
}

/// Holds the server query on a disposable database until a separate writer commits.
async fn after_advisory_wait<T>(
    app: &TestApp,
    sql: &str,
    key: i64,
    request: impl std::future::Future<Output = T>,
    write: impl std::future::Future<Output = ()>,
) -> T {
    use diesel::connection::SimpleConnection;
    use futures_util::future::join;

    let mut blocker = app.admin();
    blocker
        .batch_execute(&format!("BEGIN; SELECT pg_advisory_xact_lock({key})"))
        .unwrap();
    let writer = async {
        wait_for_advisory(app, sql).await;
        write.await;
        blocker.batch_execute("COMMIT").unwrap();
    };
    join(request, writer).await.0
}

#[actix_web::test]
async fn test_void_during_report_keeps_eligibility_balances_and_status_together() {
    let range = "?from=2026-09-01&to=2026-09-30";
    let key = 592017;
    for report in ["journal", "journal-csv", "account"] {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let ids = account_ids(&owner).await;
        let original = journal(
            &owner,
            &ids,
            ("1100", "4000"),
            "100.00",
            "2026-09-07",
            "Concurrent void",
        )
        .await;
        let statement = Uuid::new_v4().to_string();
        app.sql(
            "INSERT INTO bank_imports (id, filename, line_count, account_id, created_at, updated_at)
             VALUES ($1::uuid, 'race.csv', 1, $2::uuid, now(), now())",
            &[&statement, &ids["1100"]],
        );
        app.sql(
            "INSERT INTO bank_import_lines (id, import_id, transaction_date, description, amount_zar, matched_journal_id, created_at, updated_at)
             VALUES (gen_random_uuid(), $1::uuid, '2026-09-07', 'Deposit', 100.00, $2::uuid, now(), now())",
            &[&statement, id_of(&original)],
        );
        let (path, prefix) = match report {
            "journal" => (
                format!("/api/v1/reports/journals{range}"),
                r#"SELECT "journal_entries"."id" FROM%"#,
            ),
            "journal-csv" => (
                format!("/api/v1/reports/journals/csv{range}"),
                r#"SELECT "journal_entries"."id" FROM%"#,
            ),
            _ => (
                format!("/api/v1/accounts/{}/ledger{range}", ids["1100"]),
                r#"SELECT "journal_lines"."id" FROM%"#,
            ),
        };
        // A restrictive, always-true fixture policy pauses the first read after
        // PostgreSQL has acquired its statement snapshot.
        app.sql(
            &format!(
                "CREATE FUNCTION report_fixture_barrier() RETURNS boolean VOLATILE
                 LANGUAGE plpgsql AS $fixture$
                 BEGIN
                   IF current_query() LIKE '{prefix}' THEN
                     PERFORM pg_advisory_xact_lock({key});
                   END IF;
                   RETURN true;
                 END
                 $fixture$"
            ),
            &[],
        );
        app.sql(
            "CREATE POLICY report_fixture_barrier ON journal_entries AS RESTRICTIVE
             FOR SELECT USING (report_fixture_barrier())",
            &[],
        );
        let void = format!("/api/v1/journals/{}/void", id_of(&original));
        let answer = after_advisory_wait(&app, prefix, key, owner.get(&path), async {
            post_empty(&owner, &void).await.expect(200);
        })
        .await;
        if report == "journal-csv" {
            assert_eq!(answer.status(), 200);
            let csv = answer.text();
            assert!(csv.contains(",Concurrent void,posted,") || csv.contains(",void,Void of "));
            if csv.contains(",Concurrent void,voided,") {
                assert!(csv.contains(",void,Void of "), "{csv}");
            }
            continue;
        }
        let body = answer.expect(200);
        let rows = list(
            &body[if report == "account" {
                "items"
            } else {
                "entries"
            }],
        );
        match rows.as_slice() {
            [row] => {
                assert_eq!(row["status"], "posted", "{report}: {body}");
                if report == "account" {
                    assert_eq!(decimal(&body["closing_zar"]), dec("100.00"));
                    assert_eq!(row["reconciled"], true);
                }
            }
            [first, second] => {
                assert_eq!(first["status"], "voided", "{report}: {body}");
                assert_eq!(second["status"], "posted", "{report}: {body}");
                if report == "account" {
                    assert_eq!(decimal(&body["closing_zar"]), Decimal::ZERO);
                    assert_eq!(first["reconciled"], false);
                    assert_eq!(second["reconciled"], false);
                }
            }
            _ => panic!("{report}: unexpected number of rows: {body}"),
        }
    }
}
