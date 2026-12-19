use serde_json::{Value, json};

use crate::support::Client;

/// The body of an invoice with one free-text line.
pub fn invoice_body(customer_id: &str, issue_date: &str, ex_vat: &str, description: &str) -> Value {
    json!({
        "customer_id": customer_id,
        "issue_date": issue_date,
        "lines": [{"description": description, "qty": 1, "unit_ex_vat": ex_vat}],
    })
}

/// Python's `test_vat201_periods._create_invoice`: the issued invoice as the API returns it.
pub async fn create_invoice(
    client: &Client,
    customer_id: &str,
    issue_date: &str,
    ex_vat: &str,
    description: &str,
) -> Value {
    let body = invoice_body(customer_id, issue_date, ex_vat, description);
    client.post("/api/v1/invoices", body).await.expect(201)
}
