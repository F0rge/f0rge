//! When to reorder, how much a supplier can ship, and what the table explains.

use rust_decimal::Decimal;
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    purchase_orders::PurchaseOrderResponse,
    quantity::{Quantity, quantity_text},
};

#[derive(Debug)]
pub struct ReorderRow {
    pub sku_id: Uuid,
    pub our_ref: String,
    pub name: String,
    pub reorder_min: i32,
    pub order_up_to: Option<i32>,
    pub on_hand: Decimal,
    pub on_order: Decimal,
    pub need_qty: Decimal,
    pub preferred_supplier_id: Option<Uuid>,
    pub min_order_qty: Option<i32>,
    pub pack_multiple: Option<i32>,
}

/// Rounds up to the supplier pack, then raises to the supplier minimum in whole packs.
pub fn suggest_qty(need: Decimal, minimum: Option<i32>, multiple: Option<i32>) -> Decimal {
    let multiple = multiple.filter(|pack| *pack != 0);
    let pack = Decimal::from(multiple.unwrap_or(1));
    let up = |quantity: Decimal| (quantity / pack).ceil() * pack;
    let suggested = if multiple.is_some() { up(need) } else { need };
    minimum
        .filter(|qty| *qty != 0)
        .map_or(suggested, |qty| suggested.max(up(Decimal::from(qty))))
}

impl ReorderRow {
    pub fn suggested_qty(&self) -> Decimal {
        suggest_qty(self.need_qty, self.min_order_qty, self.pack_multiple)
    }

    pub fn factory_key(&self) -> Option<(Uuid, Uuid)> {
        self.preferred_supplier_id
            .map(|supplier| (self.sku_id, supplier))
    }

    fn suggestion_note(&self, suggested: Decimal) -> Option<String> {
        if suggested == self.need_qty {
            return None;
        }
        let mut reasons = Vec::new();
        if let Some(minimum) = self.min_order_qty.filter(|qty| *qty > 1) {
            reasons.push(format!("minimum order {minimum}"));
        }
        if let Some(pack) = self.pack_multiple.filter(|qty| *qty > 1) {
            reasons.push(format!("packs of {pack}"));
        }
        let why = if reasons.is_empty() {
            String::new()
        } else {
            format!(" ({})", reasons.join(", "))
        };
        Some(format!(
            "Needs {}, rounded to {}{why}",
            quantity_text(self.need_qty),
            quantity_text(suggested)
        ))
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ReorderItemResponse {
    pub sku_id: Uuid,
    pub our_ref: String,
    pub name: String,
    pub reorder_min: i32,
    pub order_up_to: Option<i32>,
    pub on_hand: Quantity,
    pub on_order: Quantity,
    pub need_qty: Quantity,
    pub suggested_qty: Quantity,
    pub min_order_qty: Option<i32>,
    pub pack_multiple: Option<i32>,
    pub preferred_supplier_id: Option<Uuid>,
    pub preferred_supplier_name: Option<String>,
    pub requires_factory_unit_amount: bool,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub last_landed_cost_zar: Option<Decimal>,
    pub suggestion_note: Option<String>,
}

impl ReorderItemResponse {
    pub fn new(
        row: ReorderRow,
        supplier_name: Option<String>,
        last_cost: Option<Decimal>,
        requires_amount: bool,
    ) -> Self {
        let suggested = row.suggested_qty();
        let suggestion_note = row.suggestion_note(suggested);
        Self {
            sku_id: row.sku_id,
            our_ref: row.our_ref,
            name: row.name,
            reorder_min: row.reorder_min,
            order_up_to: row.order_up_to,
            on_hand: Quantity(row.on_hand),
            on_order: Quantity(row.on_order),
            need_qty: Quantity(row.need_qty),
            suggested_qty: Quantity(suggested),
            min_order_qty: row.min_order_qty,
            pack_multiple: row.pack_multiple,
            preferred_supplier_id: row.preferred_supplier_id,
            preferred_supplier_name: supplier_name,
            requires_factory_unit_amount: requires_amount,
            last_landed_cost_zar: last_cost,
            suggestion_note,
        }
    }
}

#[derive(Debug, Clone)]
pub struct FactoryAmount {
    pub supplier_id: Uuid,
    pub amount: Decimal,
    pub spelling: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ReorderDraftPoResponse {
    pub purchase_orders: Vec<PurchaseOrderResponse>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_suggest_qty_rounds_for_the_supplier() {
        for (need, minimum, pack, expected) in [
            ("7", None, None, "7"),
            ("2.5", None, None, "2.5"),
            ("7", None, Some(4), "8"),
            ("8", None, Some(4), "8"),
            ("2.5", None, Some(1), "3"),
            ("3", Some(10), None, "10"),
            ("12", Some(10), None, "12"),
            ("3", Some(10), Some(4), "12"),
            ("13", Some(10), Some(4), "16"),
        ] {
            let actual = suggest_qty(need.parse().unwrap(), minimum, pack);
            let expected: Decimal = expected.parse().unwrap();
            assert_eq!(
                actual, expected,
                "need={need} minimum={minimum:?} pack={pack:?}"
            );
        }
    }
}
