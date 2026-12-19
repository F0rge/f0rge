//! Supplier bills.

use uuid::Uuid;

use crate::support::TestApp;

/// A Cin7 bill of USD 115.00 without a known rate, issued on the first of a month in 2025.
/// Written as rows: an import is the only way to one. Returns its ID.
pub fn imported_bill(
    app: &TestApp,
    number: &str,
    supplier_id: &str,
    reference: &str,
    month: u32,
) -> String {
    let id = Uuid::new_v4().to_string();
    let issue_date = format!("2025-{month:02}-01");
    app.sql(
        r#"INSERT INTO bills (id, bill_number, supplier_id, supplier_ref, issue_date, currency, fx_to_zar, fx_rate_known,
                              amount_foreign, amount_zar, amount_paid_zar, amount_paid_foreign, is_archive,
                              cin7_source_payload, created_at, updated_at)
           VALUES ($1::uuid, $2, $3::uuid, $4, $5::date, 'USD', 0, false, 115, 0, 0, 0, true,
                   '{"format": "cin7-prepared-v1", "rows": [{"Quantity": "4.576", "Total": "115.00"}]}', now(), now())"#,
        &[&id, number, supplier_id, reference, &issue_date],
    );
    app.sql(
        "INSERT INTO bill_lines (id, bill_id, description, qty, unit_amount, amount_foreign, sort_order)
         VALUES (gen_random_uuid(), $1::uuid, 'Source purchase line', 4.576, 25.13, 115, 0)",
        &[&id],
    );
    id
}
