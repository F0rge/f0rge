//! Sales staff, the colleague on each till sale, and the monthly commission report.

use std::collections::BTreeMap;

use rust_decimal::Decimal;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, Response, TestApp,
    factories::{
        customers::create_customer,
        invoices::{free_line, issue_invoice},
        till::{self, BASKET, HELD, SALES, fill_basket, line, stocked},
        values::{day, dec, decimal, text, today},
    },
    row,
};

const STAFF: &str = "/api/v1/sales-staff";

/// The commission report of a month such as `2026-12`.
async fn report(client: &Client, month: &str) -> Response {
    client
        .get(&format!("/api/v1/reports/commission?month={month}"))
        .await
}

fn this_month() -> String {
    today().format("%Y-%m").to_string()
}

async fn staff(client: &Client, body: Value) -> Value {
    client.post(STAFF, body).await.expect(201)
}

fn path_of(colleague: &Value) -> String {
    format!("{STAFF}/{}", text(&colleague["id"]))
}

async fn manual_invoice(client: &Client, customer_id: &str, amount: &str) -> Value {
    let lines = json!([free_line("Fitting", 1, amount)]);
    issue_invoice(client, customer_id, &day(0), lines).await
}

async fn exclude_from_commission(client: &Client, sku_id: &str, excluded: bool) -> Response {
    let path = format!("/api/v1/skus/{sku_id}");
    let change = json!({"exclude_from_commission": excluded});
    client.patch(&path, change).await
}

#[actix_web::test]
async fn test_sales_staff_crud_and_permissions() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let body = json!({
        "name": "  Thandi Mokoena ",
        "short_name": "Thandi",
        "commission_rate": "2.50",
    });
    let thandi = staff(&owner, body).await;
    assert_eq!(thandi["name"], "Thandi Mokoena");
    assert_eq!(thandi["commission_rate"], "2.50");
    assert_eq!(thandi["is_active"], true);
    let sipho = staff(&owner, json!({"name": "Sipho Dlamini"})).await;
    assert_eq!(sipho["commission_rate"], "0.00");
    assert_eq!(sipho.get("short_name"), Some(&Value::Null));

    for bad in [
        json!({"name": " "}),
        json!({"name": "X", "commission_rate": "100.01"}),
        json!({"name": "X", "x": 1}),
    ] {
        let refused = owner.post(STAFF, bad.clone()).await;
        assert_eq!(refused.status(), 422, "{bad}");
    }

    let off = owner
        .patch(&path_of(&sipho), json!({"is_active": false}))
        .await
        .expect(200);
    assert_eq!(off["is_active"], false);
    let nameless = owner.patch(&path_of(&sipho), json!({"name": null})).await;
    assert_eq!(nameless.status(), 400);

    for (status, only) in [("active", &thandi), ("inactive", &sipho)] {
        let path = format!("{STAFF}?status={status}");
        let listed = owner.get(&path).await.expect(200);
        let listed = listed.as_array().unwrap().iter();
        let listed: Vec<&Value> = listed.map(|row| &row["id"]).collect();
        assert_eq!(listed, [&only["id"]], "{status}");
    }
    let everyone = owner.get(STAFF).await.expect(200);
    assert_eq!(everyone.as_array().unwrap().len(), 2);
    let options_path = format!("{STAFF}/options");
    let options = owner.get(&options_path).await.expect(200);
    assert_eq!(
        options,
        json!([{"id": thandi["id"], "name": "Thandi Mokoena", "short_name": "Thandi"}])
    );

    // An unreferenced colleague can be deleted; a missing one is 404.
    assert_eq!(owner.delete(&path_of(&sipho)).await.status(), 204);
    assert_eq!(owner.delete(&path_of(&sipho)).await.status(), 404);

    // The till lists names for the sale but cannot manage staff or read commission.
    let till = app.staff("till-po@example.com", "till").await;
    assert_eq!(till.get(&options_path).await.status(), 200);
    assert_eq!(till.get(STAFF).await.status(), 403);
    let hire = till.post(STAFF, json!({"name": "Nope"})).await;
    assert_eq!(hire.status(), 403);
    let off = till
        .patch(&path_of(&thandi), json!({"is_active": false}))
        .await;
    assert_eq!(off.status(), 403);
    assert_eq!(till.delete(&path_of(&thandi)).await.status(), 403);
    assert_eq!(report(&till, &this_month()).await.status(), 403);
}

#[actix_web::test]
async fn test_till_requires_an_active_colleague_and_snapshots_commission_exclusion() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location = app.location_id(&owner, "Bedfordview").await;
    let sofa = stocked(&owner, "COMM-SOFA", &location).await;
    let delivery = stocked(&owner, "COMM-DELIVERY", &location).await;
    let flagged = exclude_from_commission(&owner, &delivery, true)
        .await
        .expect(200);
    assert_eq!(flagged["exclude_from_commission"], true);

    let thandi = staff(&owner, json!({"name": "Thandi", "commission_rate": "5"})).await;
    let gone = staff(&owner, json!({"name": "Former", "is_active": false})).await;
    let sale = json!({
        "location_id": location,
        "lines": [line(&sofa, 10, "10"), line(&delivery, 5, "0")],
        "tender": "card",
    });
    let sale_by = |colleague: Value| {
        let mut sale = sale.clone();
        sale["sales_staff_id"] = colleague;
        sale
    };
    let missing = owner.post(SALES, sale.clone()).await;
    assert_eq!(missing.status(), 400, "{}", missing.text());
    let inactive = owner.post(SALES, sale_by(gone["id"].clone())).await;
    assert_eq!(inactive.status(), 400);
    let unknown = owner.post(SALES, sale_by(json!(Uuid::new_v4()))).await;
    assert_eq!(unknown.status(), 400);

    let done = owner
        .post(SALES, sale_by(thandi["id"].clone()))
        .await
        .expect(201);

    // A later SKU change leaves the issued invoice's lines as they were sold.
    exclude_from_commission(&owner, &delivery, false).await;
    let path = format!("/api/v1/invoices/{}", text(&done["invoice_id"]));
    let invoice = owner.get(&path).await.expect(200);
    assert_eq!(invoice["sales_staff_id"], thandi["id"]);
    assert_eq!(invoice["sales_staff_name"], "Thandi");
    let flags: BTreeMap<&str, &Value> = invoice["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| (text(&line["sku_id"]), &line["exclude_from_commission"]))
        .collect();
    assert_eq!(
        flags,
        BTreeMap::from([
            (sofa.as_str(), &json!(false)),
            (delivery.as_str(), &json!(true)),
        ])
    );

    // A referenced colleague cannot be deleted, only deactivated.
    assert_eq!(owner.delete(&path_of(&thandi)).await.status(), 409);

    let report = report(&owner, &this_month()).await.expect(200);
    let mine = row(&report["rows"], "sales_staff_id", text(&thandi["id"]));
    // 1000 less 10%.
    assert_eq!(decimal(&mine["commissionable_ex_vat"]), dec("900.00"));
    assert_eq!(decimal(&mine["excluded_ex_vat"]), dec("500.00"));
}

#[actix_web::test]
async fn test_commission_report_maths_credit_notes_and_unattributed() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location = app.location_id(&owner, "Bedfordview").await;
    let sofa = stocked(&owner, "COMM-R-SOFA", &location).await;
    let delivery = stocked(&owner, "COMM-R-DELIVERY", &location).await;
    exclude_from_commission(&owner, &delivery, true).await;
    let customer_id = create_customer(&owner, "Commission buyer").await;

    // Manual invoices before anyone is on the list: one stays unattributed.
    let unattributed = manual_invoice(&owner, &customer_id, "400.00").await;
    let credited = manual_invoice(&owner, &customer_id, "300.00").await;

    let body = json!({"name": "Thandi", "short_name": "TM", "commission_rate": "5"});
    let thandi = staff(&owner, body).await;
    let sipho = staff(&owner, json!({"name": "Sipho", "commission_rate": "3"})).await;
    let sale = json!({
        "location_id": location,
        "lines": [line(&sofa, 10, "10"), line(&delivery, 5, "0")],
        "tender": "card",
        "sales_staff_id": thandi["id"],
    });
    owner.post(SALES, sale).await.expect(201);

    // Books assigns the colleague afterwards; then the invoice is credited in full.
    let path = format!("/api/v1/invoices/{}", text(&credited["id"]));
    let assigned = owner
        .patch(&path, json!({"sales_staff_id": thandi["id"]}))
        .await
        .expect(200);
    assert_eq!(assigned["sales_staff_name"], "Thandi");
    let unknown = owner
        .patch(&path, json!({"sales_staff_id": Uuid::new_v4()}))
        .await;
    assert_eq!(unknown.status(), 404);
    let credit = json!({"invoice_id": credited["id"]});
    owner.post("/api/v1/credit-notes", credit).await.expect(201);

    let body = report(&owner, &this_month()).await.expect(200);
    let mine = row(&body["rows"], "sales_staff_id", text(&thandi["id"]));
    assert_eq!(mine["invoice_count"], 2);
    // 900 + 300.
    assert_eq!(decimal(&mine["commissionable_ex_vat"]), dec("1200.00"));
    assert_eq!(decimal(&mine["excluded_ex_vat"]), dec("500.00"));
    assert_eq!(decimal(&mine["credit_deductions"]), dec("300.00"));
    assert_eq!(decimal(&mine["net_commissionable"]), dec("900.00"));
    assert_eq!(decimal(&mine["commission"]), dec("45.00"));
    let mut documents = mine["documents"].as_array().unwrap().iter();
    assert!(documents.any(|document| {
        document["kind"] == "credit_note"
            && document["invoice_number"] == credited["invoice_number"]
    }));
    // Active colleagues without sales still appear, at zero.
    let idle = row(&body["rows"], "sales_staff_id", text(&sipho["id"]));
    assert_eq!(idle["invoice_count"], 0);
    assert_eq!(decimal(&idle["commission"]), Decimal::ZERO);

    let nobody = &body["unattributed"];
    assert_eq!(nobody.get("sales_staff_id"), Some(&Value::Null));
    assert_eq!(nobody["invoice_count"], 1);
    assert_eq!(nobody["documents"][0]["invoice_id"], unattributed["id"]);
    assert_eq!(decimal(&nobody["commissionable_ex_vat"]), dec("400.00"));
    assert_eq!(decimal(&body["commission"]), dec("45.00"));
    assert_eq!(decimal(&body["commissionable_ex_vat"]), dec("1600.00"));

    // Another month is empty; a malformed month is refused.
    let empty = report(&owner, "2001-01").await.expect(200);
    assert_eq!(empty["invoice_count"], 0);
    assert_eq!(empty["unattributed"]["documents"], json!([]));
    for bad in ["2026-13", "26-01", "latest"] {
        let refused = report(&owner, bad).await;
        assert!([400, 422].contains(&refused.status()), "{bad}");
    }
}

#[actix_web::test]
async fn test_basket_and_held_sale_keep_the_colleague() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location = app.location_id(&owner, "Bedfordview").await;
    let sofa = stocked(&owner, "COMM-HOLD", &location).await;
    let thandi = staff(&owner, json!({"name": "Thandi"})).await;
    let lines = [line(&sofa, 2, "0")];
    let basket = till::basket(&owner, &location).await;
    let chosen = [("sales_staff_id", text(&thandi["id"]))];
    let basket = fill_basket(&owner, &basket, &lines, &chosen).await;
    assert_eq!(basket["sales_staff_id"], thandi["id"]);

    let hold = json!({
        "id": Uuid::new_v4(),
        "location_id": location,
        "lines": lines,
        "basket_id": basket["id"],
        "sales_staff_id": thandi["id"],
    });
    let held = owner.post(HELD, hold).await.expect(201);
    assert_eq!(held["sales_staff_id"], thandi["id"]);
    let emptied = till::basket(&owner, &location).await;
    assert_eq!(emptied.get("sales_staff_id"), Some(&Value::Null));

    let resumed = owner
        .post(
            &format!("{HELD}/{}/resume", text(&held["id"])),
            json!({
                "operation_id": Uuid::new_v4(),
                "location_id": location,
                "version": held["version"],
                "basket_id": basket["id"],
            }),
        )
        .await
        .expect(200);
    assert_eq!(resumed["basket"]["sales_staff_id"], thandi["id"]);
    let path = format!("{BASKET}?location_id={location}");
    let again = owner.get(&path).await.json();
    assert_eq!(again["sales_staff_id"], thandi["id"]);
}

#[actix_web::test]
async fn test_changing_the_invoice_colleague_is_in_the_books_history() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer_id = create_customer(&owner, "History buyer").await;
    let invoice = manual_invoice(&owner, &customer_id, "100.00").await;
    let thandi = staff(&owner, json!({"name": "Thandi"})).await;
    let sipho = staff(&owner, json!({"name": "Sipho"})).await;
    let id = text(&invoice["id"]);
    let url = format!("/api/v1/invoices/{id}");
    let nobody = Value::Null;
    for staff_id in [&thandi["id"], &thandi["id"], &sipho["id"], &nobody] {
        owner
            .patch(&url, json!({"sales_staff_id": staff_id}))
            .await
            .expect(200);
    }
    // Changing only the internal note is not a colleague change.
    let note = owner.patch(&url, json!({"note_internal": "x"})).await;
    assert_eq!(note.status(), 200);

    let path = format!("/api/v1/books-events?document_type=invoice&document_id={id}");
    let events = owner.get(&path).await.expect(200);
    let updated = events.as_array().unwrap().iter();
    let updated: Vec<&Value> = updated
        .filter(|event| event["action"] == "updated")
        .collect();
    let notes: Vec<&Value> = updated.iter().map(|event| &event["note"]).collect();
    assert_eq!(
        notes,
        [
            "Sales colleague: none → Thandi",
            "Sales colleague: Thandi → Sipho",
            "Sales colleague: Sipho → none",
        ]
    );
    assert!(updated.iter().all(|event| {
        event["actor_email"]
            .as_str()
            .is_some_and(|email| !email.is_empty())
    }));
}
