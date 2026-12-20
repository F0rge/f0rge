//! Reconcile the worksheet against posted VAT control movements, in rand.

use std::collections::{BTreeMap, BTreeSet};

use actix_web::http::Method;
use rust_decimal::Decimal;
use serde_json::{Value, json};

use crate::support::{
    TestApp,
    factories::{
        customers::create_customer,
        invoices::create_invoice,
        ledger::{account_ids, id_of, list, post_empty, signed_journal, system_entry},
        roles::create_role,
        values::{dec, decimal},
        vat201::create_vat_period,
    },
    pdf,
};

const START: &str = "2026-09-01";
const END: &str = "2026-10-31";
const REPORT: &str = "/api/v1/reports/vat201";
const PERIOD: &str = "?from=2026-09-01&to=2026-10-31";

fn path_of(period: &Value) -> String {
    format!("/api/v1/vat201/periods/{}", id_of(period))
}

#[actix_web::test]
async fn test_control_reconciles_purchases_sales_settlements_and_other() {
    let app = TestApp::new().await;
    // Python patches only the credit note's `shop_today`; nothing else here prints today.
    app.fakes().clock.freeze("2026-10-31T10:00:00Z");
    let client = app.owner().await;
    let customer = create_customer(&client, "Sample").await;
    create_invoice(&client, &customer, "2026-08-31", "200.20", "Earlier sale").await;
    create_invoice(&client, &customer, START, "2000", "Sale").await;
    let invoice = create_invoice(&client, &customer, START, "100", "Returned").await;
    client
        .post("/api/v1/credit-notes", json!({"invoice_id": invoice["id"]}))
        .await
        .expect(201);
    client
        .post(
            "/api/v1/accounts",
            json!({"code": "6200", "name": "Rent", "type": "expense", "tax_treatment": "vat15"}),
        )
        .await
        .expect(201);
    let ids = account_ids(&client).await;
    let post = async |lines: &[(&str, &str)], day: &str, status: &str| {
        signed_journal(&client, &ids, lines, day, status).await
    };
    let rent: &[(&str, &str)] = &[("6200", "100"), ("2200", "15"), ("1100", "-115")];
    let bought: &[(&str, &str)] = &[("6200", "1000"), ("2200", "150"), ("1100", "-1150")];
    let purchase = post(bought, START, "posted").await;
    post(&[("2200", "80"), ("1100", "-80")], START, "posted").await;
    post(&[("1110", "10"), ("2200", "-10")], START, "posted").await;
    let other = post(&[("3000", "12"), ("2200", "-12")], START, "posted").await;
    let adjustment = post(&[("2200", "5"), ("2100", "-5")], START, "posted").await;
    post(&[("2200", "50"), ("1100", "-50")], "2026-11-01", "posted").await;
    post(rent, START, "draft").await;
    let voided = post(rent, START, "posted").await;
    post_empty(
        &client,
        &format!("/api/v1/journals/{}/void", id_of(&voided)),
    )
    .await
    .expect(200);
    // The supplier bill writer is changing independently. Exercise its posting contract.
    let bill = system_entry(
        &app,
        "bill",
        "Sample bill",
        &[
            ("1300", "200.40", "0"),
            ("2200", "30.06", "0"),
            ("2100", "0", "230.46"),
        ],
        END,
    );

    let draft = client.get(&format!("{REPORT}{PERIOD}")).await.expect(200);
    assert_eq!(decimal(&draft["input_tax"]), dec("180.06"));
    assert_eq!(decimal(&draft["output_tax"]), dec("300"));
    assert_eq!(decimal(&draft["net_vat_payable"]), dec("119.94"));
    let control = &draft["control"];
    let purchases: BTreeSet<&str> = list(&control["purchases"]).iter().map(id_of).collect();
    assert_eq!(purchases, BTreeSet::from([id_of(&purchase), &bill]));
    let others: BTreeMap<&str, Decimal> = list(&control["other"])
        .iter()
        .map(|entry| (id_of(entry), decimal(&entry["amount"])))
        .collect();
    let expected = [(id_of(&other), dec("12")), (id_of(&adjustment), dec("-5"))];
    assert_eq!(others, BTreeMap::from(expected));
    assert_eq!(decimal(&control["opening"]), dec("30.03"));
    assert_eq!(decimal(&control["settlements"]), dec("70"));
    assert_eq!(decimal(&control["other_total"]), dec("7"));
    assert_eq!(decimal(&control["sales_difference"]), dec("0"));
    assert_eq!(decimal(&control["difference"]), dec("-32.97"));
    assert_eq!(decimal(&control["closing"]), dec("86.97"));
    assert_eq!(
        decimal(&control["closing"]),
        decimal(&control["opening"]) + decimal(&draft["output_tax"])
            - decimal(&draft["input_tax"])
            - decimal(&control["settlements"])
            + decimal(&control["other_total"])
    );
}

#[actix_web::test]
async fn test_imported_purchase_and_locked_exports() {
    let app = TestApp::new().await;
    let client = app.owner().await;
    let csv: &[u8] = b"Date,Narration,Account,Debit,Credit\n\
        2026-09-01,Expense,5000,100.00,\n\
        2026-09-01,VAT,2200,15.00,\n\
        2026-09-01,Paid,1100,,115.00\n";
    let imported = client
        .request(Method::POST, "/api/v1/journal-imports/commit")
        .multipart(&[], &[("file", "purchase.csv", "text/csv", csv)])
        .send()
        .await
        .expect(201);
    let period = create_vat_period(&client, START, END).await;
    let url = path_of(&period);
    let locked = post_empty(&client, &format!("{url}/lock"))
        .await
        .expect(200)["draft"]
        .take();
    assert_eq!(decimal(&locked["net_vat_payable"]), dec("-15"));
    assert_eq!(
        id_of(&locked["control"]["purchases"][0]),
        id_of(&imported[0])
    );
    assert_eq!(locked["control"]["other"], json!([]));
    let ids = account_ids(&client).await;
    let more = [("5000", "200"), ("2200", "30"), ("1100", "-230")];
    signed_journal(&client, &ids, &more, START, "posted").await;
    assert_eq!(client.get(&url).await.expect(200)["draft"], locked);
    for (path, suffix, amount) in [(url.as_str(), "", "15.00"), (REPORT, PERIOD, "45.00")] {
        let csv = client.get(&format!("{path}/csv{suffix}")).await;
        assert_eq!(csv.status(), 200);
        let line = format!("19,Total input tax,{amount},");
        assert!(csv.text().contains(&line), "{}", csv.text());
        let pdf = client.get(&format!("{path}/pdf{suffix}")).await;
        assert_eq!(pdf.status(), 200);
        let first = &pdf::pages(pdf.bytes())[0];
        let lines =
            format!("19\nTotal input tax\n{amount}\n20\nVAT payable / refundable\n-{amount}");
        assert!(first.contains(&lines), "{first}");
    }
}

#[actix_web::test]
async fn test_control_keeps_totals_but_scopes_live_and_frozen_journals() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let ids = account_ids(&owner).await;
    let bought = [("1300", "200"), ("2200", "30"), ("2100", "-230")];
    let purchase = signed_journal(&owner, &ids, &bought, START, "posted").await;
    let adjusted = [("1300", "5"), ("2200", "-5")];
    let other = signed_journal(&owner, &ids, &adjusted, START, "posted").await;
    let url = path_of(&create_vat_period(&owner, START, END).await);
    let role = create_role(&owner, "VAT clerk", &["books.mutate"]).await;
    let clerk = app
        .staff("vat@example.com", role["slug"].as_str().unwrap())
        .await;
    for response in [
        clerk.get(&format!("{REPORT}{PERIOD}")).await,
        clerk.get(&url).await,
        post_empty(&clerk, &format!("{url}/lock")).await,
        clerk.get(&url).await,
    ] {
        let body = response.expect(200);
        let text = response.text();
        assert!(!text.contains(id_of(&purchase)) && !text.contains(id_of(&other)));
        let draft = body.get("draft").unwrap_or(&body);
        assert_eq!(decimal(&draft["input_tax"]), dec("30"));
        assert_eq!(draft["control"]["restricted"], json!(true));
        assert_eq!(draft["control"]["other"], json!([]));
        assert_eq!(draft["control"]["purchases"], json!([]));
    }
    let seen = owner.get(&url).await.expect(200);
    let control = &seen["draft"]["control"];
    assert_eq!(id_of(&control["purchases"][0]), id_of(&purchase));
    assert_eq!(id_of(&control["other"][0]), id_of(&other));
}

#[actix_web::test]
async fn test_legacy_lock_does_not_recalculate_input() {
    let app = TestApp::new().await;
    let client = app.owner().await;
    let period = create_vat_period(&client, START, END).await;
    let url = path_of(&period);
    post_empty(&client, &format!("{url}/lock"))
        .await
        .expect(200);
    let changed = app.sql(
        "UPDATE vat201_periods SET snapshot_json = snapshot_json - 'control' - 'fields' - 'field_note'
         WHERE id = $1::uuid",
        &[id_of(&period)],
    );
    assert_eq!(changed, 1);
    let ids = account_ids(&client).await;
    let bought = [("5000", "100"), ("2200", "15"), ("1100", "-115")];
    signed_journal(&client, &ids, &bought, START, "posted").await;

    let draft = client.get(&url).await.expect(200)["draft"].take();
    assert_eq!(decimal(&draft["input_tax"]), dec("0"));
    assert_eq!(draft.get("control"), Some(&Value::Null));
    let note = draft["field_note"].as_str().unwrap();
    assert!(note.starts_with("As filed."));
    let fields = list(&draft["fields"]);
    let numbers: Vec<&Value> = fields.iter().map(|field| &field["number"]).collect();
    let unnumbered = &Value::Null;
    assert_eq!(numbers, [unnumbered, unnumbered, unnumbered, &json!("20")]);
    assert!(fields.iter().all(|field| field["amount"] == "0.00"));
    let csv = client.get(&format!("{url}/csv")).await;
    assert!(csv.text().contains(note));
}

#[actix_web::test]
async fn test_payment_refund_mixed_vat_and_unmatched_output() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    for (document_type, code) in [("payment", "1100"), ("invoice", "1200")] {
        let lines = [(code, "25", "0"), ("2200", "0", "25")];
        system_entry(&app, document_type, "Sample", &lines, START);
    }
    let ids = account_ids(&owner).await;
    let lines = [
        ("5000", "100"),
        ("2200", "15"),
        ("2200", "-5"),
        ("1100", "-110"),
    ];
    let mixed = signed_journal(&owner, &ids, &lines, START, "posted").await;
    let draft = owner.get(&format!("{REPORT}{PERIOD}")).await.expect(200);
    assert_eq!(decimal(&draft["output_tax"]), dec("0"));
    assert_eq!(decimal(&draft["input_tax"]), dec("0"));
    let control = &draft["control"];
    assert_eq!(decimal(&control["settlements"]), dec("-25"));
    assert_eq!(decimal(&control["sales_difference"]), dec("25"));
    assert_eq!(decimal(&control["closing"]), dec("40"));
    let others: Vec<&str> = list(&control["other"]).iter().map(id_of).collect();
    assert_eq!(others, [id_of(&mixed)]);
    assert_eq!(decimal(&control["other_total"]), dec("-10"));
}
