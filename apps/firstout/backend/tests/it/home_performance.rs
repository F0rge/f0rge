//! Home performance uses the same documents and stock costs as the retail journeys.
//!
//! Home leaves out today. Where Python moves only Home's calendar to tomorrow, `view` here
//! moves the app's clock for that one request: everything else happens today.

use actix_web::http::Method;
use chrono::{Days, NaiveDate, TimeDelta};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, Response, TestApp,
    factories::{
        catalogue::ensure_category,
        customers::create_customer,
        laybys::layby_payload,
        ledger::{id_of, list},
        rows::insert,
        till_baskets::{return_of, sell_from_basket, stocked_with},
        transfers::complete_transfer,
        values::{day, decimal, text},
    },
    row,
};

const PERFORMANCE: &str = "/api/v1/home/performance";
const LOW_STOCK: &str = "/api/v1/home/low-stock";

async fn ask(client: &Client, path: &str, query: &[(&str, &str)]) -> Response {
    client.request(Method::GET, path).query(query).send().await
}

async fn view(client: &Client, query: &[(&str, &str)]) -> Value {
    ask(client, PERFORMANCE, query).await.expect(200)
}

/// The page as it is tomorrow, when today's documents count.
async fn view_tomorrow(app: &TestApp, client: &Client, query: &[(&str, &str)]) -> Value {
    let clock = &app.fakes().clock;
    clock.advance(TimeDelta::days(1));
    let page = view(client, query).await;
    clock.advance(TimeDelta::days(-1));
    page
}

/// The row Python reads as `data["locations"][-1]`.
#[track_caller]
fn last(rows: &Value) -> &Value {
    list(rows).last().unwrap()
}

#[actix_web::test]
async fn fx_core_6_home_keeps_the_sign_of_a_small_loss() {
    let app = TestApp::new().await;
    app.fakes().clock.freeze("2026-03-16T22:30:00Z");
    let owner = app.owner().await;
    let customer = create_customer(&owner, "Margin check").await;
    let invoice = insert(
        &app,
        "tax_invoices",
        json!({
            "invoice_number": "HOME-MARGIN", "customer_id": customer,
            "issue_date": "2026-03-15", "subtotal_ex_vat": "100000.00", "vat_amount": "0",
            "total_inc_vat": "100000.00", "amount_paid": "0", "is_archive": false,
            "payment_status": "unpaid", "source": "manual", "amount_credited": "0",
            "vat_rate": "0.15", "prices_include_vat": true, "reminders_paused": false,
            "on_account": false
        }),
    );
    let entry = Uuid::new_v4().to_string();
    let team = app.team_id().to_string();
    app.sql(
        "INSERT INTO journal_entries (id, team_id, document_type, document_id, status, entry_date)
         VALUES ($1::uuid, $2::uuid, 'invoice', $3::uuid, 'posted', '2026-03-15')",
        &[&entry, &team, &invoice],
    );
    app.sql(
        "INSERT INTO journal_lines (id, team_id, entry_id, account_id, debit_zar, credit_zar)
         SELECT gen_random_uuid(), team_id, $1::uuid, id, 0, 100001.00
         FROM accounts WHERE team_id = $2::uuid AND code = '1300'",
        &[&entry, &team],
    );
    let data = view(&owner, &[("days", "30")]).await;
    let current = &data["current"];
    assert_eq!(current["totals"]["net_sales_zar"], "100000.00");
    assert_eq!(current["totals"]["gross_margin_percent"], "-0.00");
    let yesterday = row(&current["daily"], "date", "2026-03-15");
    assert_eq!(yesterday["gross_margin_percent"], "-0.00");
}

#[actix_web::test]
async fn test_empty_days_and_invalid_filters() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let data = view(&owner, &[("days", "30")]).await;
    assert_eq!(list(&data["current"]["daily"]).len(), 30);
    assert_eq!(list(&data["previous"]["daily"]).len(), 30);
    assert_eq!(
        data["current"]["totals"],
        json!({
            "net_sales_zar": "0.00",
            "orders": 0,
            "average_order_zar": null,
            "gross_margin_percent": null,
        })
    );
    assert_eq!(data["categories"], json!([]));
    assert_eq!(data["low_stock"], json!([]));
    assert_eq!(data["low_stock_count"], 0);
    let status = async |query: (&str, &str)| ask(&owner, PERFORMANCE, &[query]).await.status();
    assert_eq!(status(("days", "28")).await, 422);
    assert_eq!(status(("location_id", "bad-id")).await, 422);
    let nowhere = Uuid::new_v4().to_string();
    assert_eq!(status(("location_id", &nowhere)).await, 404);
}

#[actix_web::test]
async fn test_other_team_cannot_be_selected() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let team_id = app.add_team("outside");
    let location = json!({"team_id": team_id, "name": "Outside", "type": "showroom"});
    let location = insert(&app, "locations", location);
    let data = view(&owner, &[]).await;
    let mut locations = list(&data["locations"]).iter();
    assert!(locations.all(|row| row["name"] != "Outside"));
    for path in [PERFORMANCE, LOW_STOCK] {
        let response = ask(&owner, path, &[("location_id", &location)]).await;
        assert_eq!(response.status(), 404, "{path}");
    }
}

#[actix_web::test]
async fn test_net_sales_follow_issue_dates_and_exclude_today() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let today: NaiveDate = "2026-12-12".parse().unwrap();
    let ago = |days: u64| (today - Days::new(days)).to_string();
    let clock = &app.fakes().clock;
    clock.freeze("2026-12-12T10:00:00Z");
    let customer_id = create_customer(&owner, "Layby Customer").await;
    for age in [15, 14, 8, 7, 0] {
        let body = json!({
            "customer_id": customer_id,
            "issue_date": ago(age),
            "lines": [
                {"description": "Manual", "qty": 1, "unit_ex_vat": (100 + age).to_string()},
                {"description": "Service", "qty": 1, "unit_ex_vat": "20"},
            ],
        });
        let invoice = owner.post("/api/v1/invoices", body).await.expect(201);
        if age == 8 {
            // Credited yesterday.
            clock.freeze("2026-12-11T10:00:00Z");
            let body = json!({"invoice_id": invoice["id"]});
            let credit = owner.post("/api/v1/credit-notes", body).await;
            credit.expect(201);
            clock.freeze("2026-12-12T10:00:00Z");
        }
    }

    let data = view(&owner, &[]).await;
    let (current, previous) = (&data["current"], &data["previous"]);
    assert_eq!(current["totals"]["orders"], 1);
    assert_eq!(current["totals"]["net_sales_zar"], "-1.00");
    let margin = |period: &Value| period["totals"].get("gross_margin_percent").cloned();
    assert_eq!(margin(current), Some(Value::Null));
    assert_eq!(previous["totals"]["orders"], 2);
    assert_eq!(previous["totals"]["net_sales_zar"], "262.00");
    assert_eq!(previous["totals"]["average_order_zar"], "131.00");
    // No posted cost on manual invoices.
    assert_eq!(margin(previous), Some(Value::Null));
    let yesterday = last(&current["daily"]);
    assert_eq!(yesterday["net_sales_zar"], "-128.00");
    assert_eq!(yesterday.get("average_order_zar"), Some(&Value::Null));
    let dates: Vec<&str> = list(&current["daily"])
        .iter()
        .map(|row| text(&row["date"]))
        .collect();
    let week: Vec<String> = (1..=7).rev().map(ago).collect();
    assert_eq!(dates, week);
    assert_eq!(last(&data["locations"])["name"], "Unassigned");
    assert_eq!(last(&data["locations"])["previous_net_sales_zar"], "262.00");
    assert_eq!(
        data["categories"],
        json!([{
            "name": "Uncategorised",
            "sales_zar": "127.00",
            "locations": [{"location_id": null, "sales_zar": "127.00"}],
        }])
    );
}

#[actix_web::test]
async fn test_home_counts_match_the_positive_balances_in_stock() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let branch = app.location_id(&owner, "Bedfordview").await;
    let warehouse = app.location_id(&owner, "Kramerville").await;
    let sku_id = stocked_with(&owner, "HOME-MIXED", &branch, 5).await;
    // Production refuses a negative balance; Python's test tables do not.
    app.sql(
        "ALTER TABLE location_stock DROP CONSTRAINT ck_location_stock_on_hand",
        &[],
    );
    let oversold = json!({"sku_id": sku_id, "location_id": warehouse, "on_hand": -3});
    insert(&app, "location_stock", oversold);
    assert_eq!(view(&owner, &[]).await["low_stock_count"], 0);
    let home = owner.get("/api/v1/home").await.json();
    assert_eq!(home["low_stock_count"], 0);
}

#[actix_web::test]
async fn test_branch_layby_and_unassigned_till_with_cost_grant() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let branch = app.location_id(&owner, "Bedfordview").await;
    let warehouse = app.location_id(&owner, "Kramerville").await;
    let sku_id = stocked_with(&owner, "HOME-CHAIR", &branch, 4).await;
    let customer_id = create_customer(&owner, "Layby Customer").await;
    let mut layby = layby_payload(&customer_id, &branch, &sku_id, "115.00");
    layby["due_date"] = json!(day(1));
    let created = owner.post("/api/v1/laybys", layby).await.expect(201);
    let complete = format!("/api/v1/laybys/{}/complete", id_of(&created));
    owner.post(&complete, Value::Null).await.expect(200);
    let sale = sell_from_basket(&owner, &branch, &sku_id, 2).await;
    sale.expect(201);

    let data = view_tomorrow(&app, &owner, &[]).await;
    assert_eq!(data["can_view_margin"], true);
    assert_eq!(
        data["current"]["totals"],
        json!({
            "net_sales_zar": "300.00",
            "orders": 2,
            "average_order_zar": "150.00",
            "gross_margin_percent": "60.00",
        })
    );
    assert_eq!(data["low_stock_count"], 1);
    let low_stock = list(&data["low_stock"]);
    assert_eq!(low_stock.len(), 1);
    assert_eq!(low_stock[0]["sku_id"], sku_id);
    assert_eq!(low_stock[0]["on_hand"], 1.0);
    assert_eq!(low_stock[0]["location_name"], "Bedfordview");
    assert_eq!(last(&data["locations"])["name"], "Unassigned");
    assert_eq!(last(&data["locations"])["net_sales_zar"], "200.00");
    let filtered = view_tomorrow(&app, &owner, &[("location_id", &branch)]).await;
    assert_eq!(filtered["locations"], data["locations"]);
    assert_eq!(filtered["current"]["totals"]["net_sales_zar"], "100.00");
    let branch_sales = json!({"location_id": branch, "sales_zar": "100.00"});
    assert_eq!(
        data["categories"][0]["locations"],
        json!([branch_sales, {"location_id": null, "sales_zar": "200.00"}])
    );
    assert_eq!(filtered["categories"][0]["sales_zar"], "100.00");
    assert_eq!(
        filtered["categories"][0]["locations"],
        json!([branch_sales])
    );
    let elsewhere = view_tomorrow(&app, &owner, &[("location_id", &warehouse)]).await;
    assert_eq!(elsewhere["low_stock_count"], 0);

    let role = json!({"name": "No costs", "permissions": ["po.raise"]});
    let role = owner.post("/api/v1/roles", role).await.expect(201);
    let role = role["slug"].as_str().unwrap();
    let reader = app.staff("reader@example.com", role).await;
    let redacted = view_tomorrow(&app, &reader, &[]).await;
    assert_eq!(redacted["can_view_margin"], false);
    assert_eq!(redacted["current"]["totals"]["net_sales_zar"], "300.00");
    for period in [&redacted["current"], &redacted["previous"]] {
        for metrics in list(&period["daily"]).iter().chain([&period["totals"]]) {
            assert_eq!(metrics.get("gross_margin_percent"), Some(&Value::Null));
        }
    }
}

#[actix_web::test]
async fn test_till_pending_pick_does_not_inflate_margin() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let branch = app.location_id(&owner, "Bedfordview").await;
    let warehouse = app.location_id(&owner, "Kramerville").await;
    let sku_id = stocked_with(&owner, "HOME-PICK", &warehouse, 4).await;
    complete_transfer(&owner, &warehouse, &branch, &sku_id, 1).await;
    let sale = sell_from_basket(&owner, &branch, &sku_id, 2).await;
    let sold = sale.expect(201);
    let pick_id = sold["pick_id"].as_str().unwrap();
    let data = view_tomorrow(&app, &owner, &[]).await;
    let totals = &data["current"]["totals"];
    assert_eq!(decimal(&totals["net_sales_zar"]), 200_i64.into());
    assert_eq!(totals.get("gross_margin_percent"), Some(&Value::Null));

    // The second posting for the same invoice mustn't count its revenue twice.
    owner
        .post(&format!("/api/v1/picks/{pick_id}/confirm"), json!({}))
        .await
        .expect(200);
    let data = view_tomorrow(&app, &owner, &[]).await;
    let totals = &data["current"]["totals"];
    assert_eq!(totals["net_sales_zar"], "200.00");
    assert_eq!(totals["gross_margin_percent"], "60.00");

    let payload = return_of(&sold, &warehouse, "restock");
    let created = owner.post("/api/v1/returns", payload).await.expect(201);
    let complete = format!("/api/v1/returns/{}/complete", id_of(&created));
    owner.post(&complete, Value::Null).await.expect(200);
    let data = view_tomorrow(&app, &owner, &[]).await;
    let totals = &data["current"]["totals"];
    assert_eq!(totals["net_sales_zar"], "100.00");
    assert_eq!(totals["gross_margin_percent"], "60.00");
    assert_eq!(data["categories"][0]["sales_zar"], "200.00");
}

#[actix_web::test]
async fn test_low_stock_pages_match_home_and_preserve_filtered_count() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let branch = app.location_id(&owner, "Bedfordview").await;
    let warehouse = app.location_id(&owner, "Kramerville").await;
    let refs: Vec<String> = (0..11).map(|n| format!("PAGE-{n:02}")).collect();
    for our_ref in &refs {
        stocked_with(&owner, our_ref, &branch, 1).await;
    }
    stocked_with(&owner, "OTHER", &warehouse, 2).await;

    let here = ("location_id", branch.as_str());
    let page = async |query: &[(&str, &str)]| ask(&owner, LOW_STOCK, query).await.expect(200);
    let negative = ask(&owner, LOW_STOCK, &[("offset", "-1")]).await;
    assert_eq!(negative.status(), 422);
    assert_eq!(page(&[]).await["low_stock_count"], 12);
    let first = page(&[here]).await;
    assert_eq!(first["low_stock_count"], 11);
    assert_eq!(list(&first["low_stock"]).len(), 10);
    assert_eq!(first["low_stock"], view(&owner, &[here]).await["low_stock"]);
    let second = page(&[here, ("offset", "10")]).await;
    assert_eq!(second["low_stock_count"], 11);
    let both = list(&first["low_stock"])
        .iter()
        .chain(list(&second["low_stock"]));
    let both: Vec<&str> = both.map(|row| text(&row["our_ref"])).collect();
    assert_eq!(both, refs);
    assert_eq!(
        page(&[here, ("offset", "20")]).await,
        json!({"low_stock_count": 11, "low_stock": []})
    );
}

#[actix_web::test]
async fn test_category_ranking_merges_other_sales_per_location() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let branch = app.location_id(&owner, "Bedfordview").await;
    for n in 0..7 {
        let sku_id = stocked_with(&owner, &format!("RANK-{n}"), &branch, 7).await;
        let sale = sell_from_basket(&owner, &branch, &sku_id, n + 1).await;
        sale.expect(201);
        let name = format!("Category {n}");
        let category_id = ensure_category(&app, &name);
        let changed = app.sql(
            "UPDATE skus SET category_id = $2::uuid, category = $3 WHERE id = $1::uuid",
            &[&sku_id, &category_id, &name],
        );
        assert_eq!(changed, 1);
    }

    let data = view_tomorrow(&app, &owner, &[]).await;
    let groups = list(&data["categories"]);
    let names: Vec<&Value> = groups.iter().map(|group| &group["name"]).collect();
    assert_eq!(
        names,
        [
            "Category 6",
            "Category 5",
            "Category 4",
            "Category 3",
            "Category 2",
            "Other categories"
        ]
    );
    let other = last(&data["categories"]);
    assert_eq!(other["sales_zar"], "300.00");
    assert_eq!(
        other["locations"],
        json!([{"location_id": null, "sales_zar": "300.00"}])
    );
}

#[actix_web::test]
async fn test_home_uses_booked_cost_and_hides_margin_while_a_till_pick_waits() {
    let app = TestApp::new().await;
    app.fakes().clock.freeze("2026-03-16T22:30:00Z");
    let owner = app.owner().await;
    let customer_id = create_customer(&owner, "Home cost customer").await;
    let invoice = owner
        .post(
            "/api/v1/invoices",
            json!({
                "customer_id": customer_id,
                "issue_date": "2026-03-16",
                "lines": [{"description": "Home cost sale", "qty": 1, "unit_ex_vat": "100"}],
            }),
        )
        .await
        .expect(201);
    let invoice_id = id_of(&invoice);
    let entry = Uuid::new_v4().to_string();
    app.sql(
        "INSERT INTO journal_entries (id, team_id, document_type, document_id, status, entry_date, created_at)
         VALUES ($1::uuid, $2::uuid, 'invoice', $3::uuid, 'posted', '2026-03-16', '2026-03-16 20:00:00')",
        &[&entry, &app.team_id().to_string(), invoice_id],
    );
    app.sql(
        "INSERT INTO journal_lines (id, team_id, entry_id, account_id, debit_zar, credit_zar)
         SELECT gen_random_uuid(), team_id, $1::uuid, id,
                CASE WHEN code = '5000' THEN 30 ELSE 0 END,
                CASE WHEN code = '1300' THEN 30 ELSE 0 END
         FROM accounts WHERE team_id = $2::uuid AND code IN ('5000', '1300')",
        &[&entry, &app.team_id().to_string()],
    );
    let ready = view(&owner, &[]).await;
    assert_eq!(ready["current"]["totals"]["gross_margin_percent"], "70.00");
    assert_eq!(last(&ready["current"]["daily"])["date"], "2026-03-16");

    let pick = insert(
        &app,
        "picks",
        json!({
            "number": "PICK-HOME-COST", "source_type": "till", "status": "draft", "invoice_id": invoice_id
        }),
    );
    let waiting = view(&owner, &[]).await;
    assert_eq!(
        waiting["current"]["totals"]["gross_margin_percent"],
        Value::Null
    );
    assert_eq!(waiting["current"]["totals"]["net_sales_zar"], "100.00");
    assert_eq!(waiting["current"]["totals"]["orders"], 1);

    app.sql(
        "UPDATE picks SET status = 'confirmed' WHERE id = $1::uuid",
        &[&pick],
    );
    let picked = view(&owner, &[]).await;
    assert_eq!(picked["current"]["totals"], ready["current"]["totals"]);

    let role = owner
        .post(
            "/api/v1/roles",
            json!({
                "name": "Home without costs", "permissions": ["books.mutate"]
            }),
        )
        .await
        .expect(201);
    let reader = app
        .staff(
            "home-cost-hidden@example.com",
            role["slug"].as_str().unwrap(),
        )
        .await;
    let masked = view(&reader, &[]).await;
    assert_eq!(masked["can_view_margin"], false);
    assert_eq!(
        masked["current"]["totals"]["gross_margin_percent"],
        Value::Null
    );
    assert_eq!(masked["current"]["totals"]["net_sales_zar"], "100.00");
}
