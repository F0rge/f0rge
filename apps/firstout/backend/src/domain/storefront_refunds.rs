use std::collections::BTreeMap;

use serde_json::Value;

use super::error::{Error, Result};

pub type Allocation = BTreeMap<String, i64>;

pub mod workflow;

/// Captured value and quantity for each line. Delivery participates in amount allocation only.
pub fn storefront_line_values(payload: &Value) -> Result<(Allocation, Allocation)> {
    let (Some(lines), Some(totals)) = (payload["lines"].as_array(), payload["totals"].as_object())
    else {
        return Err(Error::validation("Storefront paid snapshot is incomplete"));
    };
    let mut values = Allocation::new();
    let mut quantities = Allocation::new();
    for line in lines {
        let id = line["external_line_id"]
            .as_str()
            .filter(|id| !id.is_empty() && *id != "delivery");
        let gross = line["total_minor_zar"].as_i64().filter(|gross| *gross >= 0);
        let quantity = line["quantity"].as_i64().filter(|quantity| *quantity > 0);
        let (Some(id), Some(gross), Some(quantity)) = (id, gross, quantity) else {
            return Err(Error::validation(
                "Storefront paid snapshot line is invalid",
            ));
        };
        if values.insert(id.to_owned(), gross).is_some() {
            return Err(Error::validation(
                "Storefront paid snapshot line is invalid",
            ));
        }
        quantities.insert(id.to_owned(), quantity);
    }
    let delivery = totals
        .get("delivery_total_minor_zar")
        .and_then(Value::as_i64)
        .filter(|gross| *gross >= 0);
    let captured = totals
        .get("total_minor_zar")
        .and_then(Value::as_i64)
        .filter(|gross| *gross > 0);
    let (Some(delivery), Some(captured)) = (delivery, captured) else {
        return Err(Error::validation(
            "Storefront paid snapshot totals are invalid",
        ));
    };
    if delivery > 0 {
        values.insert("delivery".into(), delivery);
    }
    if values
        .values()
        .map(|value| i128::from(*value))
        .sum::<i128>()
        != i128::from(captured)
    {
        return Err(Error::validation(
            "Refund amount does not match the immutable paid snapshot",
        ));
    }
    Ok((values, quantities))
}

/// Spread cents proportionally over unrefunded captured value, with deterministic tie breaks.
pub fn allocate_refund_cents(
    payload: &Value,
    amount_minor: &Value,
    previous: &Allocation,
) -> Result<Allocation> {
    let amount = amount_minor
        .as_i64()
        .filter(|amount| *amount > 0)
        .ok_or_else(|| {
            Error::validation("Refund amount must be a positive whole number of cents")
        })?;
    let (values, _) = storefront_line_values(payload)?;
    if previous.values().any(|value| *value < 0) {
        return Err(Error::validation(
            "Previous Storefront refund allocation is invalid",
        ));
    }
    let remaining: Vec<_> = values
        .into_iter()
        .map(|(key, gross)| {
            let remaining = gross - previous.get(&key).copied().unwrap_or_default();
            (key, remaining)
        })
        .collect();
    if remaining.iter().any(|(_, amount)| *amount < 0) {
        return Err(Error::validation(
            "Previous Storefront refunds exceed the immutable paid snapshot",
        ));
    }
    let available = remaining.iter().map(|(_, weight)| weight).sum::<i64>();
    if amount > available {
        return Err(Error::validation(
            "Refund amount exceeds the remaining paid snapshot balance",
        ));
    }
    let divisor = i128::from(available);
    let mut shares = Vec::new();
    let mut assigned = 0;
    for (key, weight) in remaining.into_iter().filter(|(_, weight)| *weight > 0) {
        // Both factors may be large integers even though their quotient fits in the capture.
        let weighted = i128::from(amount) * i128::from(weight);
        let cents = (weighted / divisor) as i64;
        assigned += cents;
        shares.push((key, cents, weighted % divisor));
    }
    shares.sort_by(|(left, _, lhs), (right, _, rhs)| {
        rhs.cmp(lhs)
            .then_with(|| (left == "delivery", left).cmp(&(right == "delivery", right)))
    });
    let pennies = amount - assigned;
    Ok(shares
        .into_iter()
        .zip(0..)
        .map(|((key, cents, _), index)| (key, cents + i64::from(index < pennies)))
        .collect())
}

/// Price the selected units at their remaining line value, giving each leftover cent to one unit.
pub fn allocate_selected_line_refund(
    payload: &Value,
    selected: &[(String, i64)],
    previous: &Allocation,
    previously_selected: &Allocation,
) -> Result<(i64, Allocation)> {
    let (values, quantities) = storefront_line_values(payload)?;
    let mut allocation = Allocation::new();
    let mut amount = 0;
    for (id, qty) in selected {
        let Some(original_qty) = quantities.get(id) else {
            return Err(Error::validation(
                "Selected Storefront line does not belong to this order",
            ));
        };
        if *qty <= 0 {
            return Err(Error::validation(
                "Selected Storefront line quantity must be positive",
            ));
        }
        let remaining_qty = original_qty - previously_selected.get(id).copied().unwrap_or_default();
        let remaining_value = values[id] - previous.get(id).copied().unwrap_or_default();
        if *qty > remaining_qty || remaining_value < 0 {
            return Err(Error::validation(
                "Selected Storefront line exceeds its remaining balance",
            ));
        }
        let line_amount =
            remaining_value / remaining_qty * qty + (*qty).min(remaining_value % remaining_qty);
        if line_amount <= 0 {
            return Err(Error::validation(
                "Selected Storefront line has no refundable value remaining",
            ));
        }
        allocation.insert(id.clone(), line_amount);
        amount += line_amount;
    }
    if amount <= 0 {
        return Err(Error::validation(
            "Selected Storefront lines must have a positive refundable value",
        ));
    }
    Ok((amount, allocation))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::domain::error::Kind;

    fn snapshot() -> Value {
        json!({
            "lines": [
                {"external_line_id": "line-b", "total_minor_zar": 200, "quantity": 1},
                {"external_line_id": "line-a", "total_minor_zar": 100, "quantity": 1}
            ],
            "totals": {"delivery_total_minor_zar": 300, "total_minor_zar": 600}
        })
    }

    #[test]
    fn test_refund_allocation_uses_largest_remainder_and_preserves_total_cents() {
        assert_eq!(
            allocate_refund_cents(&snapshot(), &json!(2), &Allocation::new()).unwrap(),
            Allocation::from([
                ("line-a".into(), 0),
                ("line-b".into(), 1),
                ("delivery".into(), 1)
            ])
        );
    }

    #[test]
    fn test_equal_remainders_break_ties_by_external_line_id_before_delivery() {
        let mut data = json!({
            "lines": [
                {"external_line_id": "zeta", "total_minor_zar": 1, "quantity": 1},
                {"external_line_id": "alpha", "total_minor_zar": 1, "quantity": 1}
            ],
            "totals": {"delivery_total_minor_zar": 0, "total_minor_zar": 2}
        });
        assert_eq!(
            allocate_refund_cents(&data, &json!(1), &Allocation::new()).unwrap(),
            Allocation::from([("zeta".into(), 0), ("alpha".into(), 1)])
        );
        data["totals"] = json!({"delivery_total_minor_zar": 1, "total_minor_zar": 3});
        data["lines"][1]["external_line_id"] = json!("omega");
        assert_eq!(
            allocate_refund_cents(&data, &json!(2), &Allocation::new()).unwrap(),
            Allocation::from([
                ("zeta".into(), 1),
                ("omega".into(), 1),
                ("delivery".into(), 0)
            ])
        );
    }

    #[test]
    fn test_refund_allocation_rejects_invalid_or_over_capture_amounts() {
        for amount in [json!(0), json!(-1), json!(601), json!(true)] {
            let error =
                allocate_refund_cents(&snapshot(), &amount, &Allocation::new()).unwrap_err();
            assert!(error.is(Kind::Validation), "{amount}: {error}");
        }
    }

    #[test]
    fn test_refund_allocation_rejects_snapshot_whose_gross_does_not_match_capture() {
        let mut data = snapshot();
        data["totals"]["total_minor_zar"] = json!(700);
        let error = allocate_refund_cents(&data, &json!(50), &Allocation::new()).unwrap_err();
        assert!(error.is(Kind::Validation), "{error}");
    }
}
