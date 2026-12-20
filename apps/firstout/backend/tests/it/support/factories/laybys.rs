use serde_json::{Value, json};

/// Python's `_layby_payload` with its defaults: stock held, one unit, a cash deposit. Change
/// a field with `payload["hold_stock"] = json!(false)`.
pub fn layby_payload(customer_id: &str, location_id: &str, sku_id: &str, deposit: &str) -> Value {
    json!({
        "customer_id": customer_id,
        "location_id": location_id,
        "due_date": "2026-12-01",
        "hold_stock": true,
        "deposit_amount": deposit,
        "tender": "cash",
        "lines": [{"sku_id": sku_id, "qty": 1}],
    })
}
