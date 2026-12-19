//! One sales document belongs to at most one locked return (ADR 0009).

use std::collections::{BTreeMap, BTreeSet};

use rust_decimal::Decimal;
use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{
        customers::create_customer,
        invoices::create_invoice,
        ledger::{id_of, list, post_empty},
        values::{dec, decimal},
        vat201::{create_vat_period, foreign_vat_period},
    },
};

pub const PERIODS: &str = "/api/v1/vat201/periods/";
pub const PENDING: &str = "/api/v1/vat201/periods/late-items";
pub type Dates = (&'static str, &'static str);
const JAN: Dates = ("2026-01-01", "2026-02-28");
pub const MAR: Dates = ("2026-03-01", "2026-04-30");
pub const MAY: Dates = ("2026-05-01", "2026-06-30");

/// The draft of a return as it is now.
pub async fn draft(client: &Client, period: &Value) -> Value {
    client
        .get(&format!("{PERIODS}{}", id_of(period)))
        .await
        .expect(200)["draft"]
        .take()
}

/// `lock` or `reopen`; returns the draft in the answer.
pub async fn change(client: &Client, period: &Value, action: &str) -> Value {
    let body = match action {
        "reopen" => json!({"reason": "Correct the worksheet"}),
        _ => json!({}),
    };
    let path = format!("{PERIODS}{}/{action}", id_of(period));
    client.post(&path, body).await.expect(200)["draft"].take()
}

pub async fn pending(client: &Client) -> Value {
    client.get(PENDING).await.expect(200)
}

#[actix_web::test]
async fn test_late_sales_count_once_even_after_original_relocks() {
    let app = TestApp::new().await;
    // Python patches only the credit note's `shop_today`; nothing else here prints today.
    app.fakes().clock.freeze("2026-02-28T10:00:00Z");
    let client = app.owner().await;
    let customer = create_customer(&client, "Sample").await;
    let original = create_invoice(&client, &customer, JAN.0, "200", "Returned").await;
    let a = create_vat_period(&client, JAN.0, JAN.1).await;
    let b = create_vat_period(&client, MAR.0, MAR.1).await;
    let c = create_vat_period(&client, MAY.0, MAY.1).await;
    let frozen = change(&client, &a, "lock").await;
    let late = create_invoice(&client, &customer, JAN.1, "1000", "Late").await;
    let credit = client
        .post(
            "/api/v1/credit-notes",
            json!({"invoice_id": original["id"]}),
        )
        .await
        .expect(201);
    assert_eq!(draft(&client, &a).await, frozen);
    create_invoice(&client, &customer, MAR.0, "100", "Current").await;
    let march = draft(&client, &b).await;
    assert_eq!(decimal(&march["output_tax"]), dec("135"));
    assert_eq!(
        decimal(&march["standard_rated_supplies_ex_vat"]),
        dec("900")
    );
    assert_eq!(march["invoice_count"], 2);
    assert_eq!(march["credit_note_count"], 1);
    let control = &march["control"];
    assert_eq!(decimal(&control["timing"]), dec("-120"));
    assert_eq!(decimal(&control["sales_difference"]), dec("0"));
    assert_eq!(decimal(&control["closing"]), dec("165"));
    assert_eq!(decimal(&control["difference"]), dec("30"));
    let items = &march["late_items"];
    let vat: BTreeMap<&str, Decimal> = list(items)
        .iter()
        .map(|item| (id_of(item), decimal(&item["vat"])))
        .collect();
    let expected = [(id_of(&late), dec("150")), (id_of(&credit), dec("-30"))];
    assert_eq!(vat, BTreeMap::from(expected));
    for item in list(items) {
        assert_eq!(item["source_id"], a["id"]);
        assert_eq!(item["target_id"], b["id"]);
    }
    assert_eq!(&pending(&client).await, items);
    assert_eq!(draft(&client, &c).await["invoice_count"], 0);
    let report = client
        .get(&format!(
            "/api/v1/reports/vat201?from={}&to={}",
            MAR.0, MAR.1
        ))
        .await
        .expect(200);
    assert_eq!(report, march);
    assert_eq!(change(&client, &b, "lock").await, march);
    assert_eq!(pending(&client).await, json!([]));
    change(&client, &a, "reopen").await;
    let january = change(&client, &a, "lock").await;
    assert_eq!(january["document_ids"], json!([original["id"]]));
    assert_eq!(decimal(&january["output_tax"]), dec("30"));
    assert_eq!(decimal(&january["control"]["timing"]), dec("120"));
    assert_eq!(decimal(&january["control"]["sales_difference"]), dec("0"));
    assert_eq!(draft(&client, &b).await, march);
    assert_eq!(draft(&client, &c).await["late_items"], json!([]));
    for (period, expected) in [(&a, &january), (&b, &march)] {
        let sources = client
            .get(&format!("/api/v1/reports/vat-sources/{}", id_of(period)))
            .await
            .expect(200);
        let seen: BTreeSet<&str> = list(&sources["documents"]).iter().map(id_of).collect();
        let filed: BTreeSet<&str> = list(&expected["document_ids"])
            .iter()
            .map(|id| id.as_str().unwrap())
            .collect();
        assert_eq!(seen, filed);
    }
    let csv = client
        .get(&format!("{PERIODS}{}/csv", id_of(&b)))
        .await
        .text();
    assert!(csv.contains("20,VAT payable / refundable,135.00,"), "{csv}");
    // Reopening the claiming period releases the claim, even after the origin relocked.
    assert_eq!(&change(&client, &b, "reopen").await["late_items"], items);
}

#[actix_web::test]
async fn test_reopening_before_carry_keeps_sale_in_original_return() {
    let app = TestApp::new().await;
    let client = app.owner().await;
    let a = create_vat_period(&client, JAN.0, JAN.1).await;
    let b = create_vat_period(&client, MAR.0, MAR.1).await;
    change(&client, &a, "lock").await;
    let customer = create_customer(&client, "Sample").await;
    let late = create_invoice(&client, &customer, JAN.0, "1000", "Late").await;
    let only_late = json!([late["id"]]);
    assert_eq!(draft(&client, &b).await["invoice_count"], 1);
    assert_eq!(
        change(&client, &a, "reopen").await["document_ids"],
        only_late
    );
    assert_eq!(change(&client, &a, "lock").await["document_ids"], only_late);
    assert_eq!(change(&client, &b, "lock").await["document_ids"], json!([]));
    assert_eq!(pending(&client).await, json!([]));
}

#[actix_web::test]
async fn test_repeating_run_waits_for_first_later_open_return() {
    let app = TestApp::new().await;
    let client = app.owner().await;
    let customer = create_customer(&client, "Sample").await;
    let schedule = client
        .post(
            "/api/v1/repeating-invoices",
            json!({
                "customer_id": customer,
                "name": "Monthly telephone",
                "day_of_month": 15,
                "next_date": "2026-01-15",
                "lines": [{"description": "Telephone", "qty": 1, "unit_ex_vat": "100.00"}],
            }),
        )
        .await
        .expect(201);
    let a = create_vat_period(&client, JAN.0, JAN.1).await;
    let b = create_vat_period(&client, MAR.0, MAR.1).await;
    change(&client, &a, "lock").await;
    change(&client, &b, "lock").await;
    let run = format!("/api/v1/repeating-invoices/{}/run", id_of(&schedule));
    let run = post_empty(&client, &run).await;
    assert!(matches!(run.status(), 200 | 201), "{}", run.text());
    let invoice = run.json()["invoice"].take();
    assert_eq!(invoice["issue_date"], "2026-01-15");
    let waiting = pending(&client).await;
    assert_eq!(list(&waiting).len(), 1);
    assert_eq!(waiting[0].get("target_id"), Some(&Value::Null));
    let c = create_vat_period(&client, MAY.0, MAY.1).await;
    assert_eq!(decimal(&c["draft"]["output_tax"]), dec("15"));
    assert_eq!(id_of(&c["draft"]["late_items"][0]), id_of(&invoice));
    assert_eq!(
        change(&client, &c, "lock").await["document_ids"],
        json!([invoice["id"]])
    );
}

#[actix_web::test]
async fn test_legacy_lock_uses_creation_time_but_new_lock_uses_membership() {
    let app = TestApp::new().await;
    let client = app.owner().await;
    let customer = create_customer(&client, "Sample").await;
    create_invoice(&client, &customer, JAN.0, "50", "On time").await;
    let a = create_vat_period(&client, JAN.0, JAN.1).await;
    change(&client, &a, "lock").await;
    let late = create_invoice(&client, &customer, JAN.0, "100", "Late").await;
    let b = create_vat_period(&client, MAR.0, MAR.1).await;
    let created = |seconds_after_lock: &str| {
        let changed = app.sql(
            "UPDATE tax_invoices i SET created_at = p.locked_at + $3::interval
             FROM vat201_periods p WHERE i.id = $1::uuid AND p.id = $2::uuid",
            &[id_of(&late), id_of(&a), seconds_after_lock],
        );
        assert_eq!(changed, 1);
    };
    let only_late = json!([late["id"]]);
    // Transaction started before lock, visible only afterwards.
    created("-1 second");
    assert_eq!(draft(&client, &b).await["document_ids"], only_late);
    app.sql(
        "UPDATE vat201_periods SET snapshot_json = snapshot_json - 'document_ids' - 'late_items'
         WHERE id = $1::uuid",
        &[id_of(&a)],
    );
    assert_eq!(draft(&client, &b).await["document_ids"], json!([]));
    created("1 second");
    assert_eq!(draft(&client, &b).await["document_ids"], only_late);
}

#[actix_web::test]
async fn test_another_teams_lock_cannot_claim_or_redirect_a_late_invoice() {
    let app = TestApp::new().await;
    let client = app.owner().await;
    let a = create_vat_period(&client, JAN.0, JAN.1).await;
    change(&client, &a, "lock").await;
    let customer = create_customer(&client, "Sample").await;
    let late = create_invoice(&client, &customer, JAN.0, "100", "Late").await;
    let other = app.add_team("other-vat");
    // A foreign lock must not consume this team's ID, and an earlier open return in that
    // team must not receive it.
    let claim = json!({"document_ids": [late["id"]]});
    let hidden = foreign_vat_period(&app, other, JAN.0, JAN.1, Some(claim));
    foreign_vat_period(&app, other, MAR.0, MAR.1, None);
    let refused = client.get(&format!("{PERIODS}{hidden}")).await;
    assert_eq!(refused.status(), 404);
    assert_eq!(refused.detail(), "VAT201 period not found");
    let b = create_vat_period(&client, MAY.0, MAY.1).await;
    assert_eq!(b["draft"]["document_ids"], json!([late["id"]]));
    let waiting = pending(&client).await;
    assert_eq!(list(&waiting).len(), 1);
    assert_eq!(waiting[0]["target_id"], b["id"]);
}
