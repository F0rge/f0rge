//! Follow purchase VAT through posting, voiding and VAT period locks.

use std::collections::BTreeMap;

use rust_decimal::Decimal;
use serde_json::{Value, json};

use super::vat201_late::{MAR, MAY, PERIODS, change, draft, pending};
use crate::support::{
    Client, Response, TestApp,
    factories::{
        customers::create_customer,
        invoices::create_invoice,
        ledger::{account_ids, id_of, list, post_empty, signed_journal},
        roles::create_role,
        values::{dec, decimal},
        vat201::{create_vat_period, foreign_vat_period},
    },
    pdf,
};

const JUL: (&str, &str) = ("2026-07-01", "2026-08-31");

/// Input tax and timing of a draft, and that all its totals agree with each other.
#[track_caller]
fn check(draft: &Value, amount: &str, timing: &str) {
    let (amount, timing) = (dec(amount), dec(timing));
    let control = &draft["control"];
    let fields: BTreeMap<&str, Decimal> = list(&draft["fields"])
        .iter()
        .map(|field| (field["number"].as_str().unwrap(), decimal(&field["amount"])))
        .collect();
    assert_eq!(decimal(&draft["input_tax"]), amount);
    assert_eq!(fields["15"], amount);
    assert_eq!(fields["19"], amount);
    let payable = fields["20"];
    assert_eq!(payable, decimal(&draft["net_vat_payable"]));
    assert_eq!(payable, decimal(&draft["output_tax"]) - amount);
    assert_eq!(decimal(&control["sales_difference"]), dec("0"));
    assert_eq!(decimal(&control["timing"]), timing);
    assert_eq!(
        decimal(&control["difference"]),
        decimal(&control["closing"]) - payable
    );
    assert_eq!(
        decimal(&control["closing"]),
        decimal(&control["opening"]) + payable - decimal(&control["settlements"])
            + decimal(&control["other_total"])
            + timing
    );
    assert!(control.get("purchase_ids").is_none());
}

async fn period(client: &Client, (from, to): (&str, &str)) -> Value {
    create_vat_period(client, from, to).await
}

async fn purchase_on(client: &Client, account: &str, status: &str) -> Value {
    let ids = account_ids(client).await;
    let lines = [(account, "1000"), ("2200", "150"), ("1100", "-1150")];
    signed_journal(client, &ids, &lines, "2026-03-15", status).await
}

async fn purchase(client: &Client) -> Value {
    purchase_on(client, "5000", "posted").await
}

/// A bill of R1000 plus standard VAT, dated like `purchase`.
async fn rent_bill(client: &Client, extra: Value) -> Value {
    let supplier = client
        .post(
            "/api/v1/suppliers",
            json!({"name": "Sample", "default_currency": "ZAR"}),
        )
        .await
        .expect(201);
    let mut body = json!({
        "supplier_id": supplier["id"],
        "supplier_ref": "RENT",
        "issue_date": "2026-03-15",
        "currency": "ZAR",
        "lines": [{"description": "Item", "qty": 1, "unit_amount": "1000", "vat": "standard"}],
    });
    for (name, value) in extra.as_object().unwrap() {
        body[name] = value.clone();
    }
    client.post("/api/v1/bills", body).await.expect(201)
}

async fn act(client: &Client, kind: &str, record: &Value, action: &str) -> Value {
    post_empty(
        client,
        &format!("/api/v1/{kind}/{}/{action}", id_of(record)),
    )
    .await
    .expect(200)
}

#[actix_web::test]
async fn test_void_after_lock_takes_back_claimed_vat() {
    for kind in ["bills", "journals"] {
        let app = TestApp::new().await;
        let client = app.owner().await;
        let bought = match kind {
            "bills" => rent_bill(&client, json!({})).await,
            _ => purchase(&client).await,
        };
        let a = period(&client, MAR).await;
        let frozen = change(&client, &a, "lock").await;
        assert_eq!(decimal(&frozen["input_tax"]), dec("150"));
        act(&client, kind, &bought, "void").await;
        assert_eq!(draft(&client, &a).await, frozen);
        let b = period(&client, MAY).await;
        assert_eq!(decimal(&b["draft"]["input_tax"]), dec("-150"));
        check(&b["draft"], "-150", "-150");
        let items = &b["draft"]["control"]["late_purchases"];
        assert_eq!(list(items).len(), 1, "{kind}");
        assert_eq!(items, &pending(&client).await);
        let item = &items[0];
        assert_eq!(item["source_id"], a["id"]);
        assert_eq!(item["target_id"], b["id"]);
        assert_eq!(item["date"], "2026-03-15");
        assert_eq!(decimal(&item["amount"]), dec("-150"));
        assert!(item["memo"].as_str().unwrap().starts_with("Void of "));
        client
            .get(&format!("/api/v1/journals/{}", id_of(item)))
            .await
            .expect(200);
        assert_eq!(change(&client, &b, "lock").await, b["draft"]);
        assert_eq!(pending(&client).await, json!([]));
        // The new lock owns the reversal. Reopening its source must keep the original debit.
        check(&change(&client, &a, "reopen").await, "150", "150");
        check(&change(&client, &a, "lock").await, "150", "150");
        assert_eq!(draft(&client, &b).await, b["draft"]);
        let july = period(&client, JUL).await;
        assert_eq!(july["draft"]["control"]["late_purchases"], json!([]));
        let reopened = change(&client, &b, "reopen").await;
        assert_eq!(&reopened["control"]["late_purchases"], items);
        // Reopen both before filing and the pair cancels in March.
        check(&change(&client, &a, "reopen").await, "0", "0");
        check(&change(&client, &a, "lock").await, "0", "0");
        assert_eq!(pending(&client).await, json!([]));
        check(&draft(&client, &b).await, "0", "0");
    }
}

#[actix_web::test]
async fn test_late_journal_adds_input() {
    let app = TestApp::new().await;
    let client = app.owner().await;
    let a = period(&client, MAR).await;
    let frozen = change(&client, &a, "lock").await;
    assert_eq!(decimal(&frozen["input_tax"]), dec("0"));
    let entry = purchase(&client).await;
    assert_eq!(draft(&client, &a).await, frozen);
    let b = period(&client, MAY).await;
    assert_eq!(decimal(&b["draft"]["input_tax"]), dec("150"));
    check(&b["draft"], "150", "150");
    let late = &b["draft"]["control"]["late_purchases"][0];
    assert_eq!(id_of(late), id_of(&entry));
    check(&change(&client, &a, "reopen").await, "150", "0");
    check(&change(&client, &a, "lock").await, "150", "0");
    check(&change(&client, &b, "lock").await, "0", "0");
    assert_eq!(pending(&client).await, json!([]));
}

#[actix_web::test]
async fn test_carried_purchase_then_later_void_do_not_duplicate() {
    let app = TestApp::new().await;
    let client = app.owner().await;
    let a = period(&client, MAR).await;
    change(&client, &a, "lock").await;
    let entry = purchase(&client).await;
    let waiting = pending(&client).await;
    assert_eq!(list(&waiting).len(), 1);
    assert_eq!(waiting[0].get("target_id"), Some(&Value::Null));
    assert_eq!(waiting[0]["id"], entry["id"]);
    assert_eq!(waiting[0]["source_id"], a["id"]);
    let c = period(&client, JUL).await;
    check(&c["draft"], "150", "150");
    let b = period(&client, MAY).await;
    check(&draft(&client, &c).await, "0", "0");
    check(&change(&client, &b, "lock").await, "150", "150");
    check(&change(&client, &a, "reopen").await, "0", "-150");
    check(&change(&client, &a, "lock").await, "0", "-150");
    assert_eq!(pending(&client).await, json!([]));
    let void = act(&client, "journals", &entry, "void").await;
    let result = change(&client, &c, "lock").await;
    check(&result, "-150", "-150");
    let late: Vec<&Value> = list(&result["control"]["late_purchases"])
        .iter()
        .map(|item| &item["id"])
        .collect();
    assert_eq!(late, [&void["voided_by_id"]]);
    check(&change(&client, &a, "reopen").await, "0", "0");
    check(&change(&client, &a, "lock").await, "0", "0");
    assert_eq!(pending(&client).await, json!([]));
}

#[actix_web::test]
async fn test_vt1_lock_identifies_claims_and_legacy_lock_uses_posting_events() {
    let app = TestApp::new().await;
    let client = app.owner().await;
    let old = purchase(&client).await;
    let saved = purchase_on(&client, "5000", "draft").await;
    let cancelled = purchase(&client).await;
    act(&client, "journals", &cancelled, "void").await;
    let a = period(&client, MAR).await;
    change(&client, &a, "lock").await;
    // The combined PR snapshot contains purchases but no explicit list of all IDs.
    let changed = app.sql(
        "UPDATE vat201_periods
         SET snapshot_json = snapshot_json #- '{control,purchase_ids}' #- '{control,late_purchases}'
         WHERE id = $1::uuid",
        &[id_of(&a)],
    );
    assert_eq!(changed, 1);
    assert_eq!(pending(&client).await, json!([]));
    act(&client, "journals", &saved, "post").await;
    let void = act(&client, "journals", &old, "void").await;
    let reversal_id = void["voided_by_id"].as_str().unwrap();
    for entry_id in [id_of(&saved), reversal_id] {
        let changed = app.sql(
            "UPDATE journal_entries e SET created_at = p.locked_at - interval '1 day'
             FROM vat201_periods p WHERE e.id = $1::uuid AND p.id = $2::uuid",
            &[entry_id, id_of(&a)],
        );
        assert_eq!(changed, 1);
    }
    let b = period(&client, MAY).await;
    let expected = BTreeMap::from([
        (id_of(&saved).to_owned(), dec("150")),
        (reversal_id.to_owned(), dec("-150")),
    ]);
    for without_control in [false, true] {
        if without_control {
            app.sql(
                "UPDATE vat201_periods SET snapshot_json = jsonb_set(snapshot_json, '{control}', 'null')
                 WHERE id = $1::uuid",
                &[id_of(&a)],
            );
        }
        let result = draft(&client, &b).await;
        check(&result, "0", "0");
        let late: BTreeMap<String, Decimal> = list(&result["control"]["late_purchases"])
            .iter()
            .map(|item| (id_of(item).to_owned(), decimal(&item["amount"])))
            .collect();
        assert_eq!(late, expected, "without control: {without_control}");
    }
}

#[actix_web::test]
async fn test_late_sales_and_purchases_reconcile_together_and_export() {
    let app = TestApp::new().await;
    let client = app.owner().await;
    let a = period(&client, MAR).await;
    change(&client, &a, "lock").await;
    let customer = create_customer(&client, "Sample").await;
    create_invoice(&client, &customer, MAR.0, "200", "Sale").await;
    let ids = account_ids(&client).await;
    let bought = [("5000", "1001"), ("2200", "150.15"), ("1100", "-1151.15")];
    let entry = signed_journal(&client, &ids, &bought, MAR.0, "posted").await;
    for lines in [
        [("2200", "25"), ("1100", "-25")],
        [("2200", "10"), ("3000", "-10")],
    ] {
        signed_journal(&client, &ids, &lines, MAR.0, "posted").await;
    }
    let b = period(&client, MAY).await;
    purchase_on(&client, "5000", "draft").await;
    let result = draft(&client, &b).await;
    check(&result, "150.15", "120.15");
    assert_eq!(list(&pending(&client).await).len(), 2);
    assert_eq!(result["invoice_count"], 1);
    let late = &result["control"]["late_purchases"][0];
    assert_eq!(id_of(late), id_of(&entry));
    assert_eq!(change(&client, &b, "lock").await, result);
    assert_eq!(pending(&client).await, json!([]));
    let url = format!("{PERIODS}{}", id_of(&b));
    let number = entry["journal_number"].as_str().unwrap();
    let csv = client.get(&format!("{url}/csv")).await.text();
    assert!(
        csv.contains(&format!("15,Late item {number} (2026-03-01),150.15")),
        "{csv}"
    );
    let pdf = client.get(&format!("{url}/pdf")).await;
    assert_eq!(pdf.status(), 200);
    assert!(pdf::pages(pdf.bytes()).concat().contains(number));
}

#[actix_web::test]
async fn test_inventory_entry_hidden_in_notice_live_exports_and_lock() {
    const REPORT: &str = "/api/v1/reports/vat201";
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let a = period(&owner, MAR).await;
    change(&owner, &a, "lock").await;
    let bought = purchase_on(&owner, "1300", "posted").await;
    let number = bought["journal_number"].as_str().unwrap();
    let b = period(&owner, MAY).await;
    assert_eq!(pending(&owner).await[0]["id"], bought["id"]);
    let role = create_role(&owner, "VAT clerk", &["books.mutate"]).await;
    let clerk = app
        .staff("vat@example.com", role["slug"].as_str().unwrap())
        .await;
    assert_eq!(pending(&clerk).await, json!([]));
    let url = format!("{PERIODS}{}", id_of(&b));
    let range = format!("?from={}&to={}", MAY.0, MAY.1);

    let check_export = async |path: &str, query: &str| {
        let csv = clerk.get(&format!("{path}/csv{query}")).await;
        assert_eq!(csv.status(), 200);
        let csv = csv.text();
        assert!(csv.contains("150.00") && !csv.contains(number), "{csv}");
        let pdf = clerk.get(&format!("{path}/pdf{query}")).await;
        assert_eq!(pdf.status(), 200);
        assert!(!pdf::pages(pdf.bytes()).concat().contains(number));
    };

    let check_hidden = |response: Response| {
        let body = response.expect(200);
        let text = response.text();
        assert!(!text.contains(id_of(&bought)) && !text.contains(number));
        let draft = body.get("draft").unwrap_or(&body);
        check(draft, "150", "150");
        assert_eq!(draft["control"]["restricted"], json!(true));
        assert_eq!(draft["control"]["late_purchases"], json!([]));
    };
    check_export(REPORT, &range).await;
    check_hidden(clerk.get(&format!("{REPORT}{range}")).await);
    check_hidden(clerk.get(&url).await);
    check_hidden(post_empty(&clerk, &format!("{url}/lock")).await);
    check_hidden(clerk.get(&url).await);
    check_export(&url, "").await;
    let seen = draft(&owner, &b).await;
    assert_eq!(seen["control"]["late_purchases"][0]["id"], bought["id"]);
}

#[actix_web::test]
async fn test_late_bill_and_its_void_both_listed_once() {
    let app = TestApp::new().await;
    let client = app.owner().await;
    let a = period(&client, MAR).await;
    change(&client, &a, "lock").await;
    let bill = rent_bill(&client, json!({"approval_status": "draft"})).await;
    let b = period(&client, MAY).await;
    check(&b["draft"], "0", "0");
    act(&client, "bills", &bill, "approve").await;
    check(&draft(&client, &b).await, "150", "150");
    act(&client, "bills", &bill, "void").await;
    let result = change(&client, &b, "lock").await;
    check(&result, "0", "0");
    let amounts: Vec<Decimal> = list(&result["control"]["late_purchases"])
        .iter()
        .map(|item| decimal(&item["amount"]))
        .collect();
    assert_eq!(amounts, [dec("150"), dec("-150")]);
    assert_eq!(pending(&client).await, json!([]));
    check(&change(&client, &a, "reopen").await, "0", "0");
    check(&change(&client, &a, "lock").await, "0", "0");
    assert_eq!(pending(&client).await, json!([]));
}

#[actix_web::test]
async fn test_other_team_cannot_claim_a_purchase_or_supply_its_destination() {
    let app = TestApp::new().await;
    let client = app.owner().await;
    let a = period(&client, MAR).await;
    change(&client, &a, "lock").await;
    let bought = purchase(&client).await;
    let other = app.add_team("other-input-vat");
    let claim = json!({"control": {"purchase_ids": [bought["id"]]}});
    foreign_vat_period(&app, other, MAR.0, MAR.1, Some(claim));
    foreign_vat_period(&app, other, MAY.0, MAY.1, None);
    let c = period(&client, JUL).await;
    check(&c["draft"], "150", "150");
    let waiting = pending(&client).await;
    assert_eq!(list(&waiting).len(), 1);
    assert_eq!(waiting[0]["id"], bought["id"]);
    assert_eq!(waiting[0]["target_id"], c["id"]);
}

#[actix_web::test]
async fn test_reversal_of_an_adjustment_does_not_create_purchase_vat() {
    let app = TestApp::new().await;
    let client = app.owner().await;
    let ids = account_ids(&client).await;
    let lines = [("5000", "-1000"), ("2200", "-150"), ("1100", "1150")];
    let adjustment = signed_journal(&client, &ids, &lines, MAR.0, "posted").await;
    let a = period(&client, MAR).await;
    change(&client, &a, "lock").await;
    // The mirror looks like a purchase, but the original was not purchase VAT.
    act(&client, "journals", &adjustment, "void").await;
    assert_eq!(pending(&client).await, json!([]));
    let b = period(&client, MAY).await;
    check(&b["draft"], "0", "0");
}

#[actix_web::test]
async fn test_historical_cross_date_vat_void_matches_legacy_range_boundary() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let original = purchase(&owner).await;
    act(&owner, "journals", &original, "void").await;
    assert_eq!(
        app.sql(
            "UPDATE journal_entries SET entry_date = '2026-04-04'
             WHERE id = (SELECT voided_by_id FROM journal_entries WHERE id = $1::uuid)",
            &[id_of(&original)],
        ),
        1
    );
    let report = "/api/v1/reports/vat201";
    let original_only = owner
        .get(&format!("{report}?from=2026-03-01&to=2026-03-31"))
        .await;
    assert_eq!(original_only.status(), 500, "{}", original_only.text());
    let reversal_only = owner
        .get(&format!("{report}?from=2026-04-01&to=2026-04-30"))
        .await
        .expect(200);
    assert_eq!(reversal_only["input_tax"], "0.00");
    let paired = owner
        .get(&format!("{report}?from=2026-03-01&to=2026-04-30"))
        .await
        .expect(200);
    assert_eq!(paired["input_tax"], "0.00");
    assert_eq!(paired["control"]["purchases"], json!([]));
}

#[actix_web::test]
async fn test_late_vat_materializes_only_unfiled_candidates_across_many_locks() {
    use chrono::{Months, NaiveDate};
    use diesel::{
        QueryableByName, RunQueryDsl, sql_query,
        sql_types::{Date, Json, Nullable, Uuid as SqlUuid},
    };

    let app = TestApp::new().await;
    let client = app.owner().await;
    let customer = create_customer(&client, "Synthetic history customer").await;
    let accounts = account_ids(&client).await;
    let purchase_lines = [("5000", "100"), ("2200", "15"), ("1100", "-115")];
    let first = NaiveDate::from_ymd_opt(2020, 1, 1).unwrap();
    let mut oldest = Value::Null;
    for index in 0..24 {
        let start = first
            .checked_add_months(Months::new(2 * (index + u32::from(index >= 12))))
            .unwrap();
        let end = start
            .checked_add_months(Months::new(2))
            .unwrap()
            .pred_opt()
            .unwrap();
        let (from, to) = (start.to_string(), end.to_string());
        let sale = create_invoice(&client, &customer, &from, "100.00", "Already filed sale").await;
        let purchase = signed_journal(&client, &accounts, &purchase_lines, &from, "posted").await;
        let filed = period(&client, (&from, &to)).await;
        let mut snapshot = filed["draft"].clone();
        snapshot["document_ids"] = json!([sale["id"]]);
        snapshot["control"]["purchase_ids"] = json!([purchase["id"]]);
        app.sql(
            "UPDATE vat201_periods SET status = 'locked', snapshot_json = $2::jsonb, locked_at = '2020-01-01'
             WHERE id = $1::uuid",
            &[id_of(&filed), &snapshot.to_string()],
        );
        if index == 0 {
            oldest = filed["id"].clone();
        }
    }

    create_invoice(
        &client,
        &customer,
        "2022-01-02",
        "900.00",
        "Sale in unfiled gap",
    )
    .await;
    signed_journal(&client, &accounts, &purchase_lines, "2022-01-02", "posted").await;
    let late_sale = create_invoice(&client, &customer, "2020-01-02", "100.00", "Late sale").await;
    let late_purchase =
        signed_journal(&client, &accounts, &purchase_lines, "2020-01-03", "posted").await;
    let now = period(&client, ("2024-03-01", "2024-04-30")).await;
    assert_eq!(now["draft"]["late_items"][0]["id"], late_sale["id"]);
    assert_eq!(
        now["draft"]["control"]["late_purchases"][0]["id"],
        late_purchase["id"]
    );

    app.take_statements();
    let started = std::time::Instant::now();
    let pending = pending(&client).await;
    let elapsed = started.elapsed();
    let statements = app.take_statements();
    let items = list(&pending);
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["id"], late_sale["id"]);
    assert_eq!(items[1]["id"], late_purchase["id"]);
    for item in items {
        assert_eq!(item["source_id"], oldest);
        assert_eq!(item["target_id"], now["id"]);
    }

    let preview_started = std::time::Instant::now();
    let preview = draft(&client, &now).await;
    println!(
        "Worksheet preview across 24 locks took {:?}",
        preview_started.elapsed()
    );
    assert_eq!(preview["late_items"], now["draft"]["late_items"]);

    // The paired HTTP oracle executes all the membership assertions above.
    // On Rust also assert the actual number of rows crossing the DB boundary.
    let rows = if std::env::var_os("FO_BRIDGE").is_none() {
        #[derive(QueryableByName)]
        struct Plan {
            #[diesel(column_name = "QUERY PLAN", sql_type = Json)]
            plan: Value,
        }

        let rows: Vec<f64> = statements
            .iter()
            .filter(|sql| {
                sql.contains("tax_invoices i")
                    || (sql.contains("journal_entries j") && sql.contains("bool_or"))
            })
            .map(|statement| {
                let (sql, _) = statement
                    .split_once(" -- binds:")
                    .unwrap_or((statement, ""));
                let query = format!("EXPLAIN (ANALYZE, FORMAT JSON) {sql}");
                let plan = app.tx(|tx| {
                    let query = sql_query(query).bind::<SqlUuid, _>(app.team_id());
                    let plan = if sql.contains("$3") {
                        // The original implementation fetched the entire outer date span.
                        query
                            .bind::<Date, _>(first)
                            .bind::<Date, _>(NaiveDate::from_ymd_opt(2024, 2, 29).unwrap())
                            .get_result::<Plan>(&mut **tx)?
                    } else {
                        query
                            .bind::<Nullable<SqlUuid>, _>(None::<uuid::Uuid>)
                            .get_result::<Plan>(&mut **tx)?
                    };
                    Ok(plan.plan)
                });
                println!(
                    "Pending plan emitted {} rows in {} ms",
                    plan[0]["Plan"]["Actual Rows"], plan[0]["Execution Time"]
                );
                plan[0]["Plan"]["Actual Rows"].as_f64().unwrap()
            })
            .collect();
        println!("Late-items request across 24 locks took {elapsed:?}; rows emitted {rows:?}");
        Some(rows)
    } else {
        None
    };
    let lock_started = std::time::Instant::now();
    let filed = change(&client, &now, "lock").await;
    println!(
        "Worksheet lock across 24 locks took {:?}",
        lock_started.elapsed()
    );
    assert_eq!(filed["late_items"], preview["late_items"]);
    assert_eq!(
        filed["control"]["late_purchases"],
        preview["control"]["late_purchases"]
    );

    if let Some(rows) = rows {
        assert_eq!(rows, [1.0, 1.0]);
    }
}
