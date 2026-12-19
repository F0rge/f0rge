//! The SARS fields of the VAT201 worksheet, from document rates to the exports.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::csv_export::csv_rows;
use crate::support::{
    TestApp,
    factories::{
        customers::create_customer,
        invoices::create_invoice,
        ledger::{account_ids, id_of, list, post_empty, signed_journal},
        values::{dec, decimal},
        vat201::{create_vat_period, set_vat_rate},
    },
    pdf,
};

const RANGE: &str = "/api/v1/reports/vat201?from=2026-03-01&to=2026-04-30";

#[actix_web::test]
async fn test_zero_rated_sale_is_excluded_from_standard_sales() {
    let app = TestApp::new().await;
    let client = app.owner().await;
    let customer = create_customer(&client, "Sample").await;
    create_invoice(&client, &customer, "2026-03-01", "100", "Standard sale").await;
    set_vat_rate(&app, "0");
    let zero = create_invoice(&client, &customer, "2026-03-02", "200", "Zero-rated sale").await;
    assert_eq!(decimal(&zero["vat_rate"]), dec("0"));
    let draft = client.get(RANGE).await.expect(200);
    assert_eq!(draft["standard_rated_supplies_ex_vat"], "100.00");
}

#[actix_web::test]
async fn test_sars_fields_follow_document_rates_and_survive_lock_and_export() {
    let app = TestApp::new().await;
    // Python patches only the credit note's `shop_today`; nothing else here prints today.
    app.fakes().clock.freeze("2026-03-10T10:00:00Z");
    let client = app.owner().await;
    let customer = create_customer(&client, "Sample").await;
    let invoice = async |day: &str, amount: &str| {
        create_invoice(&client, &customer, day, amount, "Sale").await
    };
    let credit = async |document: &Value| {
        let body = json!({"invoice_id": document["id"]});
        client.post("/api/v1/credit-notes", body).await.expect(201);
    };

    let january = create_vat_period(&client, "2026-01-01", "2026-02-28").await;
    let lock = format!("/api/v1/vat201/periods/{}/lock", id_of(&january));
    post_empty(&client, &lock).await.expect(200);
    invoice("2026-03-03", "1000").await;
    credit(&invoice("2026-03-04", "100").await).await;
    let late_standard = invoice("2026-02-15", "200").await;
    set_vat_rate(&app, "0.14");
    invoice("2026-03-05", "100").await;
    set_vat_rate(&app, "0");
    invoice("2026-03-06", "200").await;
    credit(&invoice("2026-03-07", "50").await).await;
    let late_zero = invoice("2026-02-18", "80").await;
    let ids = account_ids(&client).await;
    let bought = [("5000", "200"), ("2200", "30"), ("1100", "-230")];
    signed_journal(&client, &ids, &bought, "2026-03-08", "posted").await;

    let march = create_vat_period(&client, "2026-03-01", "2026-04-30").await;
    let draft = &march["draft"];
    let expected = [
        ("1", "1495.00"),
        ("4", "195.00"),
        ("1A", "0.00"),
        ("4A", "0.00"),
        ("2", "280.00"),
        ("2A", "0.00"),
        ("3", "0.00"),
        ("12", "14.00"),
        ("13", "209.00"),
        ("14", "0.00"),
        ("14A", "0.00"),
        ("15", "30.00"),
        ("15A", "0.00"),
        ("18", "15.00"),
        ("19", "45.00"),
        ("20", "164.00"),
    ];
    let fields = list(&draft["fields"]);
    let text = |field: &Value, name: &str| field[name].as_str().unwrap().to_owned();
    let seen: Vec<(String, String)> = fields
        .iter()
        .map(|field| (text(field, "number"), text(field, "amount")))
        .collect();
    let wanted = expected.map(|(number, amount)| (number.to_owned(), amount.to_owned()));
    assert_eq!(seen, wanted);
    let by_hand: BTreeSet<&str> = fields
        .iter()
        .filter(|field| {
            let note = field["note"].as_str().unwrap_or_default();
            note.starts_with("Not recorded in Firstout")
        })
        .map(|field| field["number"].as_str().unwrap())
        .collect();
    assert_eq!(
        by_hand,
        BTreeSet::from(["1A", "4A", "2A", "3", "14", "14A", "15A"])
    );
    assert_eq!(draft["output_tax"], "194.00");
    assert_eq!(draft["input_tax"], "30.00");
    assert_eq!(draft["net_vat_payable"], "164.00");
    assert_eq!(
        decimal(&draft["standard_rated_supplies_ex_vat"]),
        dec("1300")
    );
    assert_eq!(draft["control"]["sales_difference"], "0.00");
    let late: Vec<Value> = list(&draft["late_items"])
        .iter()
        .map(|item| json!([item["id"], item["supply_field"], item["tax_field"]]))
        .collect();
    assert_eq!(
        late,
        [
            json!([late_standard["id"], "1", "4"]),
            json!([late_zero["id"], "2", null]),
        ]
    );
    assert_eq!(&client.get(RANGE).await.expect(200), draft);

    let path = format!("/api/v1/vat201/periods/{}", id_of(&march));
    let locked = post_empty(&client, &format!("{path}/lock"))
        .await
        .expect(200);
    assert_eq!(&locked["draft"], draft);
    invoice("2026-03-11", "999").await;
    assert_eq!(&client.get(&path).await.expect(200)["draft"], draft);
    let csv = client.get(&format!("{path}/csv")).await;
    assert_eq!(csv.status(), 200);
    let rows: Vec<Vec<String>> = csv_rows(&csv.text())
        .into_iter()
        .filter(|row| row.len() == 4)
        .collect();
    let exported: Vec<(String, String)> = rows
        .iter()
        .filter(|row| {
            fields
                .iter()
                .any(|field| field["number"] == row[0] && field["label"] == row[1])
        })
        .map(|row| (row[0].clone(), row[2].clone()))
        .collect();
    assert_eq!(exported, wanted);
    let late: Vec<(&str, &str)> = rows
        .iter()
        .filter(|row| row[1].starts_with("Late item"))
        .map(|row| (row[0].as_str(), row[2].as_str()))
        .collect();
    assert_eq!(late, [("1", "230.00"), ("4", "30.00"), ("2", "80.00")]);

    let pdf = client.get(&format!("{path}/pdf")).await;
    assert_eq!(pdf.status(), 200);
    let pages = pdf::pages(pdf.bytes()).join(" ");
    let printed = pages.split_whitespace().collect::<Vec<_>>().join(" ");
    for field in fields {
        for name in ["label", "amount"] {
            let wanted = text(field, name);
            assert!(printed.contains(&wanted), "{wanted} not in {printed}");
        }
    }
    for invoice in [&late_standard, &late_zero] {
        assert!(printed.contains(invoice["invoice_number"].as_str().unwrap()));
    }
}
