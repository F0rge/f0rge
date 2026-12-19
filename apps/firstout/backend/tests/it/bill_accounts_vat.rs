//! Bill lines carry an account and optional input VAT; posting follows them.

use std::collections::{BTreeMap, BTreeSet};

use rust_decimal::Decimal;
use serde_json::{Value, json};

use crate::support::{
    Client, Response, TestApp,
    factories::{
        parties::create_zar_supplier,
        values::{dec, decimal, text},
    },
};

async fn account(client: &Client, code: &str, name: &str, kind: &str) {
    let body = json!({"code": code, "name": name, "type": kind});
    client.post("/api/v1/accounts", body).await.expect(201);
}

/// The request for a rand bill; tests change fields of it.
fn bill_body(supplier_id: &str, reference: &str, lines: Value) -> Value {
    json!({
        "supplier_id": supplier_id,
        "supplier_ref": reference,
        "issue_date": "2026-09-01",
        "currency": "ZAR",
        "lines": lines,
    })
}

async fn bill(client: &Client, supplier_id: &str, reference: &str, lines: Value) -> Response {
    client
        .post("/api/v1/bills", bill_body(supplier_id, reference, lines))
        .await
}

async fn balances(client: &Client) -> BTreeMap<String, Decimal> {
    let accounts = client.get("/api/v1/accounts").await.expect(200);
    let rows = accounts.as_array().unwrap().iter();
    rows.map(|row| (text(&row["code"]).to_owned(), decimal(&row["balance_zar"])))
        .collect()
}

/// The posted journal of a bill as sorted (account, debit, credit).
async fn posting(client: &Client, bill_id: &Value) -> Vec<(String, String, String)> {
    let journals = client.get("/api/v1/journals?limit=100").await.expect(200);
    let entry = journals["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| {
            &item["document_id"] == bill_id
                && item["status"] == "posted"
                && (item["source"].is_null() || item["source"] == "")
        })
        .unwrap();
    let path = format!("/api/v1/journals/{}", text(&entry["id"]));
    let entry = client.get(&path).await.expect(200);
    let lines = entry["lines"].as_array().unwrap().iter();
    let field = |line: &Value, name: &str| text(&line[name]).to_owned();
    let mut lines: Vec<_> = lines
        .map(|line| {
            (
                field(line, "account_code"),
                field(line, "debit_zar"),
                field(line, "credit_zar"),
            )
        })
        .collect();
    lines.sort();
    lines
}

fn posted(lines: &[(&str, &str, &str)]) -> Vec<(String, String, String)> {
    let lines = lines.iter();
    lines
        .map(|(code, debit, credit)| {
            (
                (*code).to_owned(),
                (*debit).to_owned(),
                (*credit).to_owned(),
            )
        })
        .collect()
}

fn line(unit: &str) -> Value {
    json!({"description": "Item", "qty": 1, "unit_amount": unit})
}

fn line_on(code: &str, unit: &str) -> Value {
    json!({"description": "Item", "qty": 1, "unit_amount": unit, "account_code": code})
}

fn with_vat(mut line: Value) -> Value {
    line["vat"] = json!("standard");
    line
}

#[actix_web::test]
async fn test_an_inventory_bill_posts_exactly_as_before() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_zar_supplier(&owner, "Stock Supplier").await;
    let bill = bill(&owner, &supplier, "INV-1", json!([line("1000.00")]))
        .await
        .expect(201);
    assert_eq!(bill["amount_zar"], "1000.00");
    let [only] = bill["lines"].as_array().unwrap().as_slice() else {
        panic!("{bill}")
    };
    assert_eq!(only["account_code"], "1300");
    assert_eq!(only["amount_vat"], "0.00");
    assert_eq!(only.get("vat_rate"), Some(&Value::Null));
    assert_eq!(
        posting(&owner, &bill["id"]).await,
        posted(&[("1300", "1000.00", "0.00"), ("2100", "0.00", "1000.00")])
    );
}

#[actix_web::test]
async fn test_a_rent_bill_with_vat_posts_net_vat_and_gross() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    account(&owner, "6200", "Rent", "expense").await;
    let supplier = create_zar_supplier(&owner, "Landlord").await;
    let lines = json!([with_vat(line_on("6200", "1000.00"))]);
    let bill = bill(&owner, &supplier, "RENT-9", lines).await.expect(201);
    assert_eq!(bill["amount_foreign"], "1150.00");
    assert_eq!(bill["balance_zar"], "1150.00");
    assert_eq!(bill["lines"][0]["amount_foreign"], "1000.00");
    assert_eq!(bill["lines"][0]["amount_vat"], "150.00");
    assert_eq!(decimal(&bill["lines"][0]["vat_rate"]), dec("0.15"));
    assert_eq!(
        posting(&owner, &bill["id"]).await,
        posted(&[
            ("2100", "0.00", "1150.00"),
            ("2200", "150.00", "0.00"),
            ("6200", "1000.00", "0.00"),
        ])
    );
    let balances = balances(&owner).await;
    assert_eq!(balances["6200"], dec("1000.00"));
    assert_eq!(balances["2200"], dec("150.00"));
    assert_eq!(balances["2100"], dec("-1150.00"));
    assert_eq!(balances["1300"], Decimal::ZERO);

    // What is owed is the gross: paying it settles the bill.
    let payment = json!({
        "direction": "out",
        "bill_id": bill["id"],
        "amount": "1150.00",
        "currency": "ZAR",
        "paid_on": "2026-09-05",
    });
    owner.post("/api/v1/payments", payment).await.expect(201);
    let path = format!("/api/v1/bills/{}", text(&bill["id"]));
    assert_eq!(owner.get(&path).await.json()["status"], "paid");
}

#[actix_web::test]
async fn test_a_mixed_bill_rounds_per_line_and_balances() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    account(&owner, "6300", "Electricity", "expense").await;
    let supplier = create_zar_supplier(&owner, "Mixed Supplier").await;
    let lines = json!([
        with_vat(line("100.03")),
        with_vat(line_on("6300", "0.33")),
        with_vat(line_on("6300", "0.33")),
        line_on("6300", "50.00"),
    ]);
    let bill = bill(&owner, &supplier, "MIX-1", lines).await.expect(201);
    // VAT per line: 15.00 (15.0045), 0.05, 0.05 -> 15.10; gross 150.69 + 15.10.
    assert_eq!(bill["amount_zar"], "165.79");
    assert_eq!(
        posting(&owner, &bill["id"]).await,
        posted(&[
            ("1300", "100.03", "0.00"),
            ("2100", "0.00", "165.79"),
            ("2200", "15.10", "0.00"),
            ("6300", "50.66", "0.00"),
        ])
    );
}

#[actix_web::test]
async fn test_a_foreign_bill_converts_at_its_rate_and_balances() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    account(&owner, "6400", "Freight", "expense").await;
    let supplier = create_zar_supplier(&owner, "Shipping Line").await;
    let lines = json!([line("100.01"), with_vat(line_on("6400", "33.33"))]);
    let mut body = bill_body(&supplier, "USD-1", lines);
    body["currency"] = json!("USD");
    body["fx_to_zar"] = json!("18.3333");
    let bill = owner.post("/api/v1/bills", body).await.expect(201);
    // Gross 100.01 + 33.33 + 5.00 VAT = 138.34 USD = R 2 536.23 (rounded once).
    assert_eq!(bill["amount_foreign"], "138.34");
    assert_eq!(bill["amount_zar"], "2536.23");
    let posting = posting(&owner, &bill["id"]).await;
    let debits: Decimal = posting
        .iter()
        .map(|(_, debit, _)| debit.parse::<Decimal>().unwrap())
        .sum();
    assert_eq!(debits, dec("2536.23"));
    // 100.01 x 18.3333 = 1833.51, 33.33 x 18.3333 = 611.05, 5.00 x 18.3333 = 91.67 (sum 2536.23).
    for expected in posted(&[
        ("2100", "0.00", "2536.23"),
        ("1300", "1833.51", "0.00"),
        ("2200", "91.67", "0.00"),
    ]) {
        assert!(posting.contains(&expected), "{expected:?} in {posting:?}");
    }
}

#[actix_web::test]
async fn test_void_reverses_the_vat_too() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    account(&owner, "6500", "Cleaning", "expense").await;
    let supplier = create_zar_supplier(&owner, "Cleaner").await;
    let lines = json!([with_vat(line_on("6500", "200.00"))]);
    let bill = bill(&owner, &supplier, "CLN-1", lines).await.expect(201);
    assert_eq!(balances(&owner).await["2200"], dec("30.00"));
    let path = format!("/api/v1/bills/{}/void", text(&bill["id"]));
    assert_eq!(owner.post(&path, Value::Null).await.status(), 200);
    let balances = balances(&owner).await;
    for code in ["2200", "6500", "2100"] {
        assert_eq!(balances[code], Decimal::ZERO, "{code}");
    }
}

#[actix_web::test]
async fn test_bill_lines_only_use_inventory_or_own_expense_and_asset_accounts() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    account(&owner, "6600", "Office", "expense").await;
    account(&owner, "1500", "Equipment", "asset").await;
    account(&owner, "4500", "Other income", "income").await;
    let supplier = create_zar_supplier(&owner, "Picky Supplier").await;
    let refused = [
        "1100", "1200", "2100", "2200", "4000", "5000", "4500", "9999",
    ];
    for (index, code) in refused.into_iter().enumerate() {
        let reference = format!("BAD-{index}");
        let resp = bill(
            &owner,
            &supplier,
            &reference,
            json!([line_on(code, "10.00")]),
        )
        .await;
        assert_eq!(resp.status(), 400, "{code} {}", resp.text());
    }
    let offered = owner.get("/api/v1/bills/accounts").await.expect(200);
    let offered: BTreeSet<&str> = offered
        .as_array()
        .unwrap()
        .iter()
        .map(|item| text(&item["code"]))
        .collect();
    assert!(offered.is_superset(&BTreeSet::from(["1300", "6600", "1500"])));
    assert!(offered.is_disjoint(&BTreeSet::from([
        "1100", "1200", "2100", "2200", "4000", "5000", "4500"
    ])));
    bill(&owner, &supplier, "GOOD", json!([line_on("1500", "10.00")]))
        .await
        .expect(201);
}
