//! The Books screens: ledger overview, pre-lock check, VAT sources and locking a range.

use rust_decimal::Decimal;
use serde_json::{Value, json};

use crate::support::{
    TestApp,
    factories::{
        customers::create_customer,
        invoices::create_invoice,
        ledger::{
            account_ids, foreign_account, foreign_books_period, id_of, list, manual_body,
            post_empty,
        },
        roles::create_role,
        values::{dec, decimal},
        vat201::{create_vat_period, foreign_vat_period},
    },
    row,
};

const RANGE: &str = "?from=2026-09-01&to=2026-09-30";
const REPORTS: &str = "/api/v1/reports/";
const LOCK: &str = "/api/v1/books-periods/lock-through";

fn dates(period_to: &str) -> Value {
    json!({"period_from": "2026-09-01", "period_to": period_to})
}

#[actix_web::test]
async fn test_books_ledger_balances_chart_and_comparison() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let ids = account_ids(&owner).await;
    for (date, amount, debit, credit) in [
        ("2026-08-31", "80", "1100", "4000"),
        ("2026-09-01", "140", "1100", "4000"),
        ("2026-09-01", "60", "5000", "1100"),
    ] {
        let mut body = manual_body(&ids, "posted");
        body["entry_date"] = json!(date);
        body["lines"][0]["debit_zar"] = json!(amount);
        body["lines"][1]["credit_zar"] = json!(amount);
        body["lines"][0]["account_id"] = json!(ids[debit]);
        body["lines"][1]["account_id"] = json!(ids[credit]);
        owner.post("/api/v1/journals", body).await.expect(201);
    }
    owner
        .post("/api/v1/journals", manual_body(&ids, "draft"))
        .await
        .expect(201);
    let other = app.add_team("ledger-other");
    foreign_account(&app, other, "9977", "Another tenant", true);

    let response = owner.get(&format!("{REPORTS}ledger{RANGE}")).await;
    let data = response.expect(200);
    assert!(!response.text().contains("Another tenant"));
    let bank = row(&data["accounts"], "code", "1100");
    let figures =
        ["opening", "debit", "credit", "movement", "closing"].map(|key| decimal(&bank[key]));
    assert_eq!(figures, [80, 140, 60, 80, 160].map(Decimal::from));
    let month_ends = list(&bank["month_ends"]);
    let last_two: Vec<Decimal> = month_ends[month_ends.len() - 2..]
        .iter()
        .map(decimal)
        .collect();
    assert_eq!(last_two, [80, 160].map(Decimal::from));
    assert_eq!(decimal(&data["profit"]["gross_profit"]), dec("80"));
    let months = list(&data["months"]);
    assert_eq!(months.len(), 12);
    let previous = owner
        .get(&format!("{REPORTS}ledger?from=2026-08-01&to=2026-08-31"))
        .await
        .expect(200);
    assert_eq!(decimal(&months[10]["sales"]), dec("80"));
    assert_eq!(decimal(&previous["profit"]["sales"]), dec("80"));
    assert_eq!(decimal(&months[11]["net_profit"]), dec("80"));
    assert_eq!(decimal(&data["profit"]["net_profit"]), dec("80"));

    let late = owner.get(&format!("{REPORTS}pre-lock{RANGE}")).await;
    let checks = late.expect(200);
    assert!(!late.text().contains("Another tenant"));
    assert_eq!(checks["late_count"], 2);
    let backwards = owner
        .get(&format!("{REPORTS}ledger?from=2026-09-02&to=2026-09-01"))
        .await;
    assert_eq!(backwards.status(), 400);
}

#[actix_web::test]
async fn test_books_ledger_masks_cost_and_scopes_late_journals() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let ids = account_ids(&owner).await;
    let mut body = manual_body(&ids, "posted");
    body["lines"][1]["account_id"] = json!(ids["1300"]);
    owner.post("/api/v1/journals", body).await.expect(201);
    let role = create_role(&owner, "Clerk only", &["books.mutate"]).await;
    let clerk = app
        .staff("nocostbooks@example.com", role["slug"].as_str().unwrap())
        .await;

    let data = clerk
        .get(&format!("{REPORTS}ledger{RANGE}"))
        .await
        .expect(200);
    for key in [
        "cost_of_sales",
        "gross_profit",
        "net_profit",
        "operating_expenses",
    ] {
        assert_eq!(data["profit"].get(key), Some(&Value::Null), "{key}");
    }
    for month in list(&data["months"]) {
        assert_eq!(month.get("net_profit"), Some(&Value::Null));
    }
    for code in ["1300", "5000"] {
        let account = row(&data["accounts"], "code", code);
        assert_eq!(account.get("closing"), Some(&Value::Null), "{code}");
        assert_eq!(account["month_ends"], json!([]), "{code}");
    }
    let checks = clerk
        .get(&format!("{REPORTS}pre-lock{RANGE}"))
        .await
        .expect(200);
    assert_eq!(checks["late_count"], 0);
}

#[actix_web::test]
async fn test_vat_period_documents_history_and_tenant() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = create_customer(&owner, "Test furniture").await;
    let invoice = create_invoice(&owner, &customer, "2026-09-10", "100", "Table").await;
    let period = create_vat_period(&owner, "2026-09-01", "2026-10-31").await;
    let period_id = id_of(&period);
    post_empty(&owner, &format!("/api/v1/vat201/periods/{period_id}/lock"))
        .await
        .expect(200);
    let sources = owner
        .get(&format!("{REPORTS}vat-sources/{period_id}"))
        .await
        .expect(200);
    assert_eq!(sources["events"][0]["action"], "lock");
    let documents = list(&sources["documents"]);
    assert_eq!(documents.len(), 1);
    assert_eq!(documents[0]["id"], invoice["id"]);
    assert_eq!(decimal(&documents[0]["vat"]), dec("15"));

    let other = app.add_team("vat-other");
    let hidden = foreign_vat_period(&app, other, "2026-01-01", "2026-02-28", None);
    let refused = owner.get(&format!("{REPORTS}vat-sources/{hidden}")).await;
    assert_eq!(refused.status(), 404);
    assert_eq!(refused.detail(), "VAT201 period not found");
}

#[actix_web::test]
async fn test_lock_through_is_atomic_and_team_year_is_editable() {
    const SETTINGS: &str = "/api/v1/settings";
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let other = app.add_team("other-year");
    let untouched = foreign_books_period(&app, other, "2026-09-12", "2026-09-18");
    let settings = owner.get(SETTINGS).await.expect(200);
    assert_eq!(settings["financial_year_start_month"], 3);
    let month = |number: i64| json!({"financial_year_start_month": number});
    let changed = owner.patch(SETTINGS, month(7)).await.expect(200);
    assert_eq!(changed["financial_year_start_month"], 7);
    assert_eq!(owner.patch(SETTINGS, month(13)).await.status(), 422);

    let response = owner.post(LOCK, dates("2026-10-31")).await;
    let locked = response.expect(200);
    let statuses: Vec<&Value> = list(&locked)
        .iter()
        .map(|period| &period["status"])
        .collect();
    assert_eq!(statuses, ["locked", "locked"]);
    assert!(!response.text().contains(&untouched));
    let status = app.value(
        "SELECT to_jsonb(status) AS value FROM books_periods WHERE id = $1::uuid",
        &[&untouched],
    );
    assert_eq!(status, "open");
    let again = owner.post(LOCK, dates("2026-10-31")).await.expect(200);
    assert_eq!(again, locked);
    let ids = account_ids(&owner).await;
    let refused = owner
        .post("/api/v1/journals", manual_body(&ids, "posted"))
        .await;
    assert_eq!(refused.status(), 409);

    owner
        .post(
            "/api/v1/books-periods",
            json!({"period_from": "2026-11-15", "period_to": "2026-12-15"}),
        )
        .await
        .expect(201);
    let before = owner.get("/api/v1/books-periods").await.expect(200);
    assert_eq!(owner.post(LOCK, dates("2026-11-30")).await.status(), 409);
    let after = owner.get("/api/v1/books-periods").await.expect(200);
    assert_eq!(after, before);
    assert_eq!(owner.post(LOCK, dates("2026-10-12")).await.status(), 400);
    let till = app.staff("till-only@example.com", "till").await;
    assert_eq!(till.post(LOCK, dates("2026-10-31")).await.status(), 403);
}

#[actix_web::test]
async fn test_pre_lock_ignores_excluded_bank_lines_until_restored() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    // The statement is a fixture so this report check also runs before the bank lane lands.
    let ids = account_ids(&owner).await;
    let statement = uuid::Uuid::new_v4().to_string();
    app.sql(
        "INSERT INTO bank_imports (id, filename, line_count, account_id, created_at, updated_at)
         VALUES ($1::uuid, 'pre-lock-fixture.csv', 3, $2::uuid, now(), now())",
        &[&statement, &ids["1100"]],
    );
    app.sql(
        "INSERT INTO bank_import_lines (id, import_id, transaction_date, description, amount_zar, excluded_at, created_at, updated_at)
         VALUES (gen_random_uuid(), $1::uuid, '2026-09-04', 'Excluded synthetic line', 50, now(), now(), now()),
                (gen_random_uuid(), $1::uuid, '2026-09-09', 'Synthetic gap', 20, NULL, now(), now()),
                (gen_random_uuid(), $1::uuid, '2026-10-01', 'After period end', 20, NULL, now(), now())",
        &[&statement],
    );
    let report = async || {
        let path = format!("{REPORTS}pre-lock{RANGE}");
        let report = owner.get(&path).await.expect(200);
        let bank = row(&report["banks"], "code", "1100");
        json!([
            bank["last_imported"],
            bank["first_unmatched"],
            bank["matched_through"]
        ])
    };
    assert_eq!(
        report().await,
        json!(["2026-09-09", "2026-09-09", "2026-09-04"])
    );
    app.sql(
        "UPDATE bank_import_lines SET excluded_at = NULL WHERE import_id = $1::uuid",
        &[&statement],
    );
    assert_eq!(report().await, json!(["2026-09-09", "2026-09-04", null]));
}

#[actix_web::test]
async fn test_pre_lock_uses_johannesburg_posting_month_and_caps_scoped_journals() {
    use crate::support::factories::ledger::post_pair;

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let ids = account_ids(&owner).await;
    let mut late = Vec::new();
    for day in 1..=23 {
        let cost = day == 1;
        let journal = post_pair(
            &owner,
            &ids,
            &format!("2026-09-{day:02}"),
            "1100",
            if cost { "1300" } else { "4000" },
            "10",
        )
        .await;
        let id = id_of(&journal);
        // The journal itself is created in September. The posting event controls the cutoff.
        app.sql(
            "UPDATE journal_entries SET created_at = '2026-09-10 10:00:00' WHERE id = $1::uuid",
            &[id],
        );
        let posted = if day == 23 {
            "2026-09-30 21:59:59"
        } else {
            "2026-09-30 22:00:00"
        };
        assert_eq!(
            app.sql(
                "UPDATE books_events SET created_at = $2::timestamp
             WHERE document_type = 'journal' AND action = 'posted' AND document_id = $1::uuid",
                &[id, posted],
            ),
            1
        );
        if day != 23 {
            late.push(journal["id"].clone());
        }
    }
    let report = format!("{REPORTS}pre-lock{RANGE}");
    let checks = owner.get(&report).await.expect(200);
    assert_eq!(checks["late_count"], 22);
    assert_eq!(list(&checks["late_journals"]), &late[..20]);
    let role = create_role(&owner, "Pre-lock reader", &["books.mutate"]).await;
    let clerk = app
        .staff(
            "pre-lock-reader@example.com",
            role["slug"].as_str().unwrap(),
        )
        .await;
    let checks = clerk.get(&report).await.expect(200);
    assert_eq!(checks["late_count"], 21);
    assert_eq!(list(&checks["late_journals"]), &late[1..21]);
}
