//! Tax invoice issue: the invariants every issued tax invoice shares, whichever document issues
//! it. Python's `tests/test_tax_invoice_issue.py`. No route reaches all of it, so these call the
//! use case with `app.tx`.

use chrono::{NaiveDate, TimeDelta};
use firstout_backend::{
    application::{customers, tax_invoice_issue},
    domain::{
        customers::Customer,
        error::Result,
        tax_invoices::{Deposits, NewInvoice, NewInvoiceLine, TaxInvoice},
    },
};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, TestApp,
    factories::{books::lock_period, customers::customer},
};

fn d(value: &str) -> Decimal {
    value.parse().unwrap()
}

/// Already priced by the caller; the issue never reprices.
fn lines() -> Vec<NewInvoiceLine> {
    let line = |description: &str, qty, amounts: [&str; 4]| {
        let [unit_ex_vat, ex_vat, vat_amount, inc_vat] = amounts.map(d);
        NewInvoiceLine {
            description: description.into(),
            qty,
            unit_ex_vat,
            discount_percent: None,
            ex_vat,
            inc_vat,
            vat_amount,
            sku_id: None,
            price_warning: None,
            till_no_stock_required: false,
        }
    };
    vec![
        line("Chair", 1, ["100.00", "100.00", "15.00", "115.00"]),
        line("Cushion", 3, ["11.11", "33.33", "5.00", "38.33"]),
    ]
}

async fn buyer(app: &TestApp, owner: &Client, terms_days: Option<i32>) -> Customer {
    let name = format!("Issue {}", Uuid::new_v4());
    let created = customer(&name).create_id(owner).await;
    let mut found = app
        .tx(|tx| customers::get(tx, created.parse().unwrap()))
        .customer;
    found.payment_terms_days = terms_days;
    found
}

fn today(app: &TestApp) -> NaiveDate {
    app.tx(|tx| Ok(tx.today()))
}

/// An invoice of today at 15%.
fn new_invoice<'a>(app: &TestApp, customer: &Customer) -> NewInvoice<'a> {
    let rate = d("0.15");
    NewInvoice::new(
        customer,
        today(app),
        lines(),
        rate,
        "Test tax invoice",
        None,
    )
}

fn issue(app: &TestApp, new: &NewInvoice<'_>) -> TaxInvoice {
    app.tx(|tx| Ok(tax_invoice_issue::issue(tx, new)?.0))
}

/// Memo, account, debit and credit of each line, sorted.
fn journal(app: &TestApp, document_type: &str, document_id: Uuid) -> Vec<[String; 4]> {
    let rows = app.rows(
        "SELECT e.memo, a.code, l.debit_zar::numeric(14, 2)::text AS debit, l.credit_zar::numeric(14, 2)::text AS credit
         FROM journal_entries e JOIN journal_lines l ON l.entry_id = e.id JOIN accounts a ON a.id = l.account_id
         WHERE e.document_type = $1 AND e.document_id = $2::uuid",
        &[document_type, &document_id.to_string()],
    );
    let text = |row: &Value, name: &str| row[name].as_str().unwrap().to_owned();
    let mut lines: Vec<[String; 4]> = rows
        .iter()
        .map(|row| ["memo", "code", "debit", "credit"].map(|name| text(row, name)))
        .collect();
    lines.sort();
    lines
}

#[actix_web::test]
async fn test_issue_numbers_posts_and_records() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = buyer(&app, &owner, Some(7)).await;
    let first = issue(
        &app,
        &NewInvoice {
            prices_include_vat: true,
            event_note: Some("credit override: trusted"),
            ..new_invoice(&app, &customer)
        },
    );
    let second = issue(
        &app,
        &NewInvoice {
            due_date: Some(today(&app) + TimeDelta::days(60)),
            prices_include_vat: false,
            ..new_invoice(&app, &customer)
        },
    );

    // Numbered, one after the other.
    let (prefix, number) = first.invoice_number.rsplit_once('-').unwrap();
    let next = number.parse::<usize>().unwrap() + 1;
    let width = number.len();
    assert_eq!(second.invoice_number, format!("{prefix}-{next:0width$}"));
    // Totals are the sum of the priced lines; nothing is paid yet.
    assert_eq!(first.subtotal_ex_vat, d("133.33"));
    assert_eq!(first.vat_amount, d("20.00"));
    assert_eq!(first.total_inc_vat, d("153.33"));
    assert_eq!(first.amount_paid, Decimal::ZERO);
    // The invoice keeps the rate its lines were priced at (ADR 0003).
    assert_eq!(first.vat_rate, d("0.15"));
    // Due date: the customer's terms unless the caller set one.
    assert_eq!(first.due_date, Some(today(&app) + TimeDelta::days(7)));
    assert_eq!(second.due_date, Some(today(&app) + TimeDelta::days(60)));

    // A balanced Dr AR / Cr sales / Cr VAT journal on the issue date.
    let memo = format!("Test tax invoice {}", first.invoice_number);
    let posted = journal(&app, "invoice", first.id);
    let line =
        |code: &str, debit: &str, credit: &str| [&memo, code, debit, credit].map(String::from);
    assert_eq!(
        posted,
        [
            line("1200", "153.33", "0.00"),
            line("2200", "0.00", "20.00"),
            line("4000", "0.00", "133.33"),
        ]
    );
    let sum = |index: usize| posted.iter().map(|line| d(&line[index])).sum::<Decimal>();
    assert_eq!(sum(2), sum(3));

    // One books event per issued invoice, carrying the caller's note.
    let events = app.rows(
        "SELECT document_id = $1::uuid AS first, action, note FROM books_events
         WHERE document_type = 'invoice' AND document_id IN ($1::uuid, $2::uuid) ORDER BY 1",
        &[&first.id.to_string(), &second.id.to_string()],
    );
    assert_eq!(
        events,
        [
            json!({"first": false, "action": "created", "note": null}),
            json!({"first": true, "action": "created", "note": "credit override: trusted"}),
        ]
    );
}

#[actix_web::test]
async fn test_issue_applies_deposits() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = buyer(&app, &owner, Some(0)).await;
    for deposit in ["153.33", "50.00", "0"] {
        let source_id = Uuid::new_v4();
        let amount = d(deposit);
        let deposits = Deposits {
            source_id,
            memo: "Apply test deposits",
            amount,
        };
        let invoice = issue(
            &app,
            &NewInvoice {
                deposits: Some(deposits),
                ..new_invoice(&app, &customer)
            },
        );
        assert_eq!(invoice.amount_paid, amount);
        let line = |code: &str, debit: &str, credit: &str| {
            [deposits.memo, code, debit, credit].map(String::from)
        };
        let expected = if amount > Decimal::ZERO {
            vec![line("1200", "0.00", deposit), line("2300", deposit, "0.00")]
        } else {
            Vec::new()
        };
        assert_eq!(journal(&app, "payment", source_id), expected, "{deposit}");
    }
}

#[actix_web::test]
async fn test_issue_refuses_a_locked_period() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = buyer(&app, &owner, Some(0)).await;
    let day = today(&app).to_string();
    lock_period(&owner, &day, &day).await;
    let count = || app.value("SELECT to_jsonb(count(*)) AS value FROM tax_invoices", &[]);
    let before = count();

    // The refusal comes after the invoice was written: the caller's `unit_of_work` takes both
    // back, and the transaction can go on.
    let new = new_invoice(&app, &customer);
    let refused: Result<()> = app.tx(|tx| {
        let refused = tx.unit_of_work(|tx| tax_invoice_issue::issue(tx, &new).map(|_| ()));
        Ok(refused)
    });
    let error = refused.unwrap_err();
    assert!(error.is(firstout_backend::domain::error::Kind::Conflict));
    assert_eq!(error.to_string(), "Books period is locked for this date");
    assert_eq!(count(), before);
}

#[actix_web::test]
async fn test_issue_defaults_to_30_days_without_customer_terms_or_team_settings() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = buyer(&app, &owner, None).await;
    app.sql("DELETE FROM team_settings", &[]);
    let invoice = issue(&app, &new_invoice(&app, &customer));
    assert_eq!(invoice.due_date, Some(today(&app) + TimeDelta::days(30)));
    let left = app.value("SELECT to_jsonb(count(*)) AS value FROM team_settings", &[]);
    assert_eq!(left, 0, "issuing must not create the settings");
}
