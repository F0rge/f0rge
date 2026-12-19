//! Bank statements, and the documents and payments they are matched to.

use actix_web::http::Method;
use serde_json::{Value, json};

use super::{customers::create_customer, invoices::create_invoice, ledger::id_of};
use crate::support::{Client, Response, TestApp};

pub const BANK_IMPORTS: &str = "/api/v1/bank-imports";

/// Uploads a CSV statement. `form` holds the other form fields, such as `account_id`.
pub async fn post_statement(
    client: &Client,
    filename: &str,
    form: &[(&str, &str)],
    csv: &str,
) -> Response {
    client
        .request(Method::POST, BANK_IMPORTS)
        .multipart(form, &[("file", filename, "text/csv", csv.as_bytes())])
        .send()
        .await
}

/// Python's `_upload`: a statement of account 1100, accepted.
pub async fn upload(client: &Client, csv: &str) -> Value {
    post_statement(client, "bank.csv", &[], csv)
        .await
        .expect(201)
}

/// The same for another bank account.
pub async fn upload_to(client: &Client, account_id: &str, csv: &str) -> Value {
    let form = [("account_id", account_id)];
    post_statement(client, "bank.csv", &form, csv)
        .await
        .expect(201)
}

pub fn import_path(statement: &Value) -> String {
    format!("{BANK_IMPORTS}/{}", id_of(statement))
}

/// The path of the statement's line at this place.
pub fn line_path(statement: &Value, index: usize) -> String {
    let line = id_of(&statement["lines"][index]);
    format!("{}/lines/{line}", import_path(statement))
}

/// An invoice of 2026-09-01 to a new customer with one line, "Desk".
pub async fn customer_invoice(client: &Client, name: &str, unit_ex_vat: &str) -> Value {
    let customer = create_customer(client, name).await;
    create_invoice(client, &customer, "2026-09-01", unit_ex_vat, "Desk").await
}

/// A bill of 2026-09-01 from a new supplier who bills in `currency`, with one line at
/// `unit_amount`. `extra` adds or replaces fields, such as `fx_to_zar`.
pub async fn supplier_bill(
    client: &Client,
    name: &str,
    currency: &str,
    unit_amount: &str,
    extra: Value,
) -> Value {
    let supplier = json!({"name": name, "default_currency": currency});
    let supplier = client.post("/api/v1/suppliers", supplier).await.expect(201);
    let mut bill = json!({
        "supplier_id": supplier["id"],
        "supplier_ref": "BANK-1",
        "issue_date": "2026-09-01",
        "currency": currency,
        "lines": [{"description": "Timber", "qty": 1, "unit_amount": unit_amount}],
    });
    for (field, value) in extra.as_object().unwrap() {
        bill[field] = value.clone();
    }
    client.post("/api/v1/bills", bill).await.expect(201)
}

/// Python's `_usd_bill`: USD 100 booked at 18.00, so R 1 800 owing.
pub async fn usd_bill(client: &Client, name: &str) -> Value {
    supplier_bill(client, name, "USD", "100.00", json!({"fx_to_zar": "18.00"})).await
}

/// The body of a receipt in rand for one invoice.
pub fn receipt(invoice: &Value, amount: &str, paid_on: &str) -> Value {
    json!({
        "direction": "in",
        "invoice_id": invoice["id"],
        "amount": amount,
        "currency": "ZAR",
        "paid_on": paid_on,
    })
}

/// Python's `_payment_lines`: (account code, debit, credit) of every journal line posted
/// for a payment, sorted.
pub fn payment_lines(app: &TestApp, payment_id: &Value) -> Vec<[String; 3]> {
    let payment_id = payment_id.as_str().expect("a payment ID");
    let mut lines: Vec<[String; 3]> = app
        .rows(
            "SELECT a.code, l.debit_zar::numeric(14, 2)::text AS debit, l.credit_zar::numeric(14, 2)::text AS credit
             FROM journal_lines l
             JOIN journal_entries e ON e.id = l.entry_id
             JOIN accounts a ON a.id = l.account_id
             WHERE e.document_type = 'payment' AND e.document_id = $1::uuid",
            &[payment_id],
        )
        .iter()
        .map(|line| ["code", "debit", "credit"].map(|name| line[name].as_str().unwrap().to_owned()))
        .collect();
    lines.sort();
    lines
}
