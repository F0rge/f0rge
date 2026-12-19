//! Exports people open in a spreadsheet. `test_safe_cell_...` is a `unit` row: it calls the
//! CSV writer itself.

use serde_json::json;

use crate::support::{TestApp, factories::ledger::account_ids};

/// Python's `csv.reader`: quoted fields may hold commas, quotes and line breaks, and an
/// empty line is an empty row.
pub fn csv_rows(text: &str) -> Vec<Vec<String>> {
    let (mut rows, mut row, mut field, mut quoted) = (Vec::new(), Vec::new(), String::new(), false);
    let mut started = false;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '"' if quoted && chars.peek() == Some(&'"') => field.extend(chars.next()),
            '"' => (quoted, started) = (!quoted, true),
            ',' if !quoted => {
                row.push(std::mem::take(&mut field));
                started = true;
            }
            '\r' if !quoted && chars.peek() == Some(&'\n') => {}
            '\n' if !quoted => {
                if started {
                    row.push(std::mem::take(&mut field));
                }
                rows.push(std::mem::take(&mut row));
                started = false;
            }
            _ => {
                field.push(ch);
                started = true;
            }
        }
    }
    if started {
        row.push(field);
        rows.push(row);
    }
    rows
}

#[test]
fn csv_rows_reads_like_python() {
    let rows = csv_rows("a\r\n\r\n\"x, \"\"y\"\"\n\",,-1.50\r\n\"\"\r\nlast,");
    let expected: [&[&str]; 5] = [
        &["a"],
        &[],
        &["x, \"y\"\n", "", "-1.50"],
        &[""],
        &["last", ""],
    ];
    assert_eq!(rows, expected);
}

#[actix_web::test]
async fn test_book_exports_neutralise_typed_text_and_keep_amounts() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    for body in [
        json!({"code": "6900", "name": "@Rent", "type": "expense"}),
        json!({"code": "1190", "name": "+Till float", "type": "asset", "is_bank": true}),
    ] {
        owner.post("/api/v1/accounts", body).await.expect(201);
    }
    let ids = account_ids(&owner).await;
    owner
        .post(
            "/api/v1/journals",
            json!({
                "entry_date": "2026-09-01",
                "memo": "=HYPERLINK(\"http://x\",\"y\")",
                "status": "posted",
                "lines": [
                    {"account_id": ids["6900"], "debit_zar": "125.50", "credit_zar": "0"},
                    {"account_id": ids["1190"], "debit_zar": "0", "credit_zar": "125.50"},
                ],
            }),
        )
        .await
        .expect(201);
    let table = async |path: &str| -> Vec<Vec<String>> {
        let resp = owner.get(&format!("/api/v1/reports/{path}")).await;
        assert_eq!(resp.status(), 200, "{}", resp.text());
        csv_rows(&resp.text())
            .into_iter()
            .filter(|row| row.len() > 1)
            .collect()
    };
    let period = "from=2026-09-01&to=2026-09-30";

    let journals = table(&format!("journals/csv?{period}")).await;
    let rent = journals
        .iter()
        .find(|row| row.get(6).is_some_and(|code| code == "6900"))
        .unwrap();
    assert_eq!(rent[4], "'=HYPERLINK(\"http://x\",\"y\")");
    assert_eq!(rent[7], "'@Rent");
    assert_eq!(rent[8], "125.50");

    let cash = table(&format!("cash-summary/csv?{period}")).await;
    let till = cash.iter().find(|row| row[0] == "1190").unwrap();
    assert_eq!(till[1], "'+Till float");
    assert_eq!(till[3..], ["125.50", "-125.50"]); // the negative net stays a number

    let trial = table("trial-balance/csv?as_of=2026-09-30").await;
    let till = trial.iter().find(|row| row[0] == "1190").unwrap();
    assert_eq!(till[1], "'+Till float");
}
