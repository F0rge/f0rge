use crate::support::Client;
use crate::support::TestApp;
use serde_json::Value;
use serde_json::json;
use uuid::Uuid;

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

/// A line without a SKU.
pub fn free_line(description: &str, qty: i64, unit_ex_vat: &str) -> Value {
    json!({"description": description, "qty": qty, "unit_ex_vat": unit_ex_vat})
}

/// Issues an invoice with these lines and returns it.
pub async fn issue_invoice(
    client: &Client,
    customer_id: &str,
    issue_date: &str,
    lines: Value,
) -> Value {
    let body = json!({"customer_id": customer_id, "issue_date": issue_date, "lines": lines});
    client.post("/api/v1/invoices", body).await.expect(201)
}

/// An unpaid Cin7 invoice of one line, 1 January 2025. Written as rows: an import is the only
/// way to one, and Python's tests add the model. Returns its ID.
pub fn imported_invoice(
    app: &TestApp,
    number: &str,
    customer_id: &str,
    line: &str,
    [ex_vat, vat, inc_vat]: [&str; 3],
) -> String {
    let id = Uuid::new_v4().to_string();
    app.sql(
        "INSERT INTO tax_invoices (id, invoice_number, customer_id, issue_date, subtotal_ex_vat, vat_amount,
                                   total_inc_vat, vat_rate, amount_paid, is_archive, created_at, updated_at)
         VALUES ($1::uuid, $2, $3::uuid, '2025-01-01', $4::numeric, $5::numeric, $6::numeric, 0.15, 0, true, now(), now())",
        &[&id, number, customer_id, ex_vat, vat, inc_vat],
    );
    app.sql(
        "INSERT INTO invoice_lines (id, invoice_id, description, qty, unit_ex_vat, ex_vat, vat_amount, inc_vat, sort_order)
         VALUES (gen_random_uuid(), $1::uuid, $2, 1, $3::numeric, $3::numeric, $4::numeric, $5::numeric, 0)",
        &[&id, line, ex_vat, vat, inc_vat],
    );
    id
}
