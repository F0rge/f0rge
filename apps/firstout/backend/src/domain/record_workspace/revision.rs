//! Revision inputs match the Python models before their JSON serializers run.

use serde_json::Value;

use super::{Fields, WorkspaceResource};
use crate::domain::canonical_json::{canonical, payload_hash, serialized_payload};

pub fn revision(resource: WorkspaceResource, fields: &Fields) -> String {
    payload_hash(&normalized(resource, fields))
}

pub fn price_header(fields: &Fields) -> String {
    serialized_payload(&normalized(WorkspaceResource::PriceLists, fields))
}

fn normalized(resource: WorkspaceResource, fields: &Fields) -> Value {
    use WorkspaceResource::*;
    let excluded = match resource {
        Skus => "photo_version",
        Deliveries => "line_count",
        PriceLists => "is_cin7_generated",
        _ => "",
    };
    let mut fields = fields.clone();
    fields.remove(excluded);
    // item_count is a workspace display projection, not part of PriceListResponse.
    if resource == PriceLists {
        fields.remove("item_count");
    }
    let mut value = Value::Object(fields);
    for &(path, kind) in paths(resource) {
        normalize_at(&mut value, path, kind);
    }
    canonical(value)
}

#[derive(Clone, Copy)]
enum Kind {
    Decimal,
    DateTime,
}

fn normalize_at(value: &mut Value, path: &[&str], kind: Kind) {
    match path.split_first() {
        Some((&"*", tail)) => {
            if let Some(items) = value.as_array_mut() {
                for item in items {
                    normalize_at(item, tail, kind);
                }
            }
        }
        Some((key, tail)) => {
            if let Some(value) = value.get_mut(key) {
                normalize_at(value, tail, kind);
            }
        }
        None if !value.is_null() => match kind {
            Kind::Decimal => {
                let text = value
                    .as_str()
                    .map_or_else(|| value.to_string(), str::to_owned);
                if let Some(decimal) = decimal_text(&text) {
                    *value = decimal.into();
                }
            }
            Kind::DateTime => {
                if let Some(value_text) = value.as_str() {
                    let time = value_text.replace('T', " ");
                    *value = match time.strip_suffix('Z') {
                        Some(time) => format!("{time}+00:00"),
                        None => time,
                    }
                    .into();
                }
            }
        },
        None => (),
    }
}

/// Spell a decimal as Python's fixed-point revision input. The weighted-cost projection
/// already contains the correct significant digits, including fractions wider than Decimal.
fn decimal_text(text: &str) -> Option<String> {
    let (sign, text) = if let Some(text) = text.strip_prefix('-') {
        ("-", text)
    } else {
        ("", text.strip_prefix('+').unwrap_or(text))
    };
    let (mantissa, exponent) = match text.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => {
            // Fixed-point strings need no exponent. A JSON float may use an exponent
            // within the finite f64 range.
            let exponent: i32 = exponent.parse().ok()?;
            if !(-324..=308).contains(&exponent) {
                return None;
            }
            (mantissa, exponent)
        }
        None => (text, 0),
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = [whole, fraction].concat();
    if digits.is_empty() || !digits.bytes().all(|digit| digit.is_ascii_digit()) {
        return None;
    }
    let unpadded = digits.trim_start_matches('0');
    let significant = unpadded.trim_end_matches('0');
    if significant.is_empty() {
        return Some("0".into());
    }
    let point = i32::try_from(whole.len()).ok()? + exponent
        - i32::try_from(digits.len() - unpadded.len()).ok()?;
    if point <= 0 {
        return Some(format!(
            "{sign}0.{}{significant}",
            "0".repeat(point.unsigned_abs() as usize)
        ));
    }
    let point = point as usize;
    if point >= significant.len() {
        return Some(format!(
            "{sign}{significant}{}",
            "0".repeat(point - significant.len())
        ));
    }
    let (whole, fraction) = significant.split_at(point);
    Some(format!("{sign}{whole}.{fraction}"))
}

/// Decimal and datetime fields of the legacy endpoint models. Text resembling a number or a
/// date remains verbatim, including imported descriptions, references, names and addresses.
fn paths(resource: WorkspaceResource) -> &'static [(&'static [&'static str], Kind)] {
    use Kind::*;
    use WorkspaceResource::*;
    match resource {
        Skus => &[
            (&["width_cm"], Decimal),
            (&["depth_cm"], Decimal),
            (&["height_cm"], Decimal),
            (&["diameter_cm"], Decimal),
            (&["archived_at"], DateTime),
            (&["made_to_order_expires_at"], DateTime),
            (&["last_landed_cost_zar"], Decimal),
            (&["stockist_ex_vat"], Decimal),
            (&["stockist_inc_vat"], Decimal),
            (&["wholesale_ex_vat"], Decimal),
            (&["wholesale_inc_vat"], Decimal),
            (&["decorator_ex_vat"], Decimal),
            (&["decorator_inc_vat"], Decimal),
            (&["retail_ex_vat"], Decimal),
            (&["retail_inc_vat"], Decimal),
            (&["average_unit_cost_zar"], Decimal),
            (&["created_at"], DateTime),
            (&["updated_at"], DateTime),
        ],
        Customers => &[
            (&["credit_limit"], Decimal),
            (&["open_invoices_zar"], Decimal),
            (&["overdue_invoices_zar"], Decimal),
            (&["active_laybys_zar"], Decimal),
            (&["created_at"], DateTime),
            (&["updated_at"], DateTime),
        ],
        Suppliers => &[(&["created_at"], DateTime), (&["updated_at"], DateTime)],
        PriceLists => &[
            (&["items", "*", "unit_ex_vat"], Decimal),
            (&["created_at"], DateTime),
            (&["updated_at"], DateTime),
        ],
        Locations => &[
            (&["archived_at"], DateTime),
            (&["created_at"], DateTime),
            (&["updated_at"], DateTime),
        ],
        Users => &[],
        Roles => &[],
        Accounts => &[
            (&["balance_zar"], Decimal),
            (&["created_at"], DateTime),
            (&["updated_at"], DateTime),
        ],
        RepeatingInvoices => &[
            (&["lines", "*", "unit_ex_vat"], Decimal),
            (&["created_at"], DateTime),
            (&["updated_at"], DateTime),
        ],
        Proformas => &[(&["created_at"], DateTime), (&["updated_at"], DateTime)],
        Quotes => &[
            (&["subtotal_ex_vat"], Decimal),
            (&["vat_amount"], Decimal),
            (&["total_inc_vat"], Decimal),
            (&["created_at"], DateTime),
            (&["updated_at"], DateTime),
        ],
        Payments => &[
            (&["amount"], Decimal),
            (&["fx_to_zar"], Decimal),
            (&["amount_zar"], Decimal),
            (&["fx_gain_loss_zar"], Decimal),
            (&["allocations", "*", "amount"], Decimal),
            (&["allocations", "*", "amount_zar"], Decimal),
            (&["allocations", "*", "fx_gain_loss_zar"], Decimal),
            (&["allocations", "*", "reversed_at"], DateTime),
            (&["amount_on_account"], Decimal),
            (&["reconciled_at"], DateTime),
            (&["voided_at"], DateTime),
            (&["created_at"], DateTime),
            (&["updated_at"], DateTime),
        ],
        Bills => &[
            (&["fx_to_zar"], Decimal),
            (&["amount_foreign"], Decimal),
            (&["amount_zar"], Decimal),
            (&["amount_paid_zar"], Decimal),
            (&["amount_paid_foreign"], Decimal),
            (&["balance_zar"], Decimal),
            (&["balance_foreign"], Decimal),
            (&["archived_at"], DateTime),
            (&["voided_at"], DateTime),
            (&["created_at"], DateTime),
            (&["updated_at"], DateTime),
        ],
        Invoices => &[
            (&["subtotal_ex_vat"], Decimal),
            (&["vat_amount"], Decimal),
            (&["total_inc_vat"], Decimal),
            (&["amount_paid"], Decimal),
            (&["amount_credited"], Decimal),
            (&["balance"], Decimal),
            (&["archived_at"], DateTime),
            (&["created_at"], DateTime),
            (&["updated_at"], DateTime),
        ],
        Transfers => &[
            (&["dispatched_at"], DateTime),
            (&["received_at"], DateTime),
            (&["lines", "*", "qty_dispatched"], Decimal),
            (&["lines", "*", "qty_received"], Decimal),
            (&["lines", "*", "unit_cost_zar"], Decimal),
            (&["created_at"], DateTime),
            (&["updated_at"], DateTime),
            (&["total_qty"], Decimal),
        ],
        Picks => &[
            (&["lines", "*", "allocations", "*", "on_hand"], Decimal),
            (&["created_at"], DateTime),
            (&["updated_at"], DateTime),
        ],
        Deliveries => &[
            (&["loaded_at"], DateTime),
            (&["created_at"], DateTime),
            (&["updated_at"], DateTime),
        ],
        InboundOrders | PurchaseOrders => &[
            (&["fx_to_zar"], Decimal),
            (&["ordered_at"], DateTime),
            (&["on_water_at"], DateTime),
            (&["landed_at"], DateTime),
            (&["received_at"], DateTime),
            (&["created_at"], DateTime),
            (&["updated_at"], DateTime),
        ],
        SalesOrders => &[
            (&["subtotal_ex_vat"], Decimal),
            (&["vat_amount"], Decimal),
            (&["total_inc_vat"], Decimal),
            (&["amount_paid"], Decimal),
            (&["balance"], Decimal),
            (&["created_at"], DateTime),
            (&["updated_at"], DateTime),
        ],
        Laybys => &[
            (&["subtotal_ex_vat"], Decimal),
            (&["vat_amount"], Decimal),
            (&["total_inc_vat"], Decimal),
            (&["amount_paid"], Decimal),
            (&["balance"], Decimal),
            (&["created_at"], DateTime),
            (&["updated_at"], DateTime),
        ],
        Returns => &[(&["created_at"], DateTime), (&["updated_at"], DateTime)],
        CreditNotes => &[
            (&["subtotal_ex_vat"], Decimal),
            (&["vat_amount"], Decimal),
            (&["total_inc_vat"], Decimal),
            (&["vat_rate"], Decimal),
            (&["created_at"], DateTime),
            (&["updated_at"], DateTime),
        ],
        Journals => &[
            (&["debit_total_zar"], Decimal),
            (&["credit_total_zar"], Decimal),
            (&["created_at"], DateTime),
        ],
        AuditEvents => &[(&["at"], DateTime)],
        StockByBin => &[(&["on_hand"], Decimal)],
        SalesHistory => &[
            (&["qty"], Decimal),
            (&["ex_vat"], Decimal),
            (&["vat_amount"], Decimal),
            (&["inc_vat"], Decimal),
        ],
        PurchaseHistory => &[
            (&["qty"], Decimal),
            (&["unit_amount"], Decimal),
            (&["amount_foreign"], Decimal),
            (&["bill_amount_zar"], Decimal),
        ],
        SupplierPrices => &[(&["latest_price"], Decimal), (&["fixed_price"], Decimal)],
    }
}
#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn workspace_revision_keeps_the_legacy_weighted_cost_digits() {
        let input = Fields::from_iter([
            (
                "average_unit_cost_zar".into(),
                json!("0.01666666666666666666666666667"),
            ),
            ("retail_inc_vat".into(), json!("0032.5000")),
            ("width_cm".into(), json!(0.0001)),
            ("last_landed_cost_zar".into(), json!("-0.0000")),
            ("notes".into(), json!("0032.5000")),
        ]);
        let expected = json!({
            "average_unit_cost_zar":"0.01666666666666666666666666667",
            "retail_inc_vat":"32.5", "width_cm":"0.0001",
            "last_landed_cost_zar":"0", "notes":"0032.5000",
        });
        assert_eq!(normalized(WorkspaceResource::Skus, &input), expected);
        assert_eq!(
            revision(WorkspaceResource::Skus, &input),
            payload_hash(&expected)
        );
    }
}
