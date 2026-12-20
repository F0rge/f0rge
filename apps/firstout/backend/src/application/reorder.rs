//! Reorder suggestions and creating one purchase order per supplier.

use std::collections::{HashMap, HashSet};

use rust_decimal::{Decimal, prelude::ToPrimitive};
use uuid::Uuid;

use super::purchase_orders;
use crate::{
    domain::{
        error::{Error, Result},
        permissions::STOCK_COST_VIEW,
        purchase_orders::{LineWrite, NewPurchaseOrder},
        reorder::{FactoryAmount, ReorderDraftPoResponse, ReorderItemResponse, ReorderRow},
    },
    infrastructure::db::{Tx, cost_audit, purchase_orders as orders, reorder, suppliers},
};

pub fn list(tx: &mut Tx<'_>) -> Result<Vec<ReorderItemResponse>> {
    let rows = reorder::list(tx, None)?;
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let suppliers: Vec<_> = rows
        .iter()
        .filter_map(|row| row.preferred_supplier_id)
        .collect();
    let names = suppliers::names_by_ids(tx, &suppliers)?;
    let cost = if tx.may(STOCK_COST_VIEW) {
        let ids: Vec<_> = rows.iter().map(|row| row.sku_id).collect();
        cost_audit::latest_landed_costs(tx, &ids)?
    } else {
        HashMap::new()
    };
    let history = factory_amounts(tx, &rows)?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let name = row
                .preferred_supplier_id
                .and_then(|id| names.get(&id).cloned());
            let required = row
                .factory_key()
                .is_some_and(|key| !history.contains_key(&key));
            let cost = cost.get(&row.sku_id).copied();
            ReorderItemResponse::new(row, name, cost, required)
        })
        .collect())
}

pub fn create_drafts(
    tx: &mut Tx<'_>,
    ids: &[Uuid],
    amounts: &HashMap<Uuid, FactoryAmount>,
) -> Result<ReorderDraftPoResponse> {
    let rows = reorder::list(tx, Some(ids))?;
    let by_id: HashMap<_, _> = rows.iter().map(|row| (row.sku_id, row)).collect();
    let mut items = Vec::with_capacity(ids.len());
    for id in ids {
        let row = by_id
            .get(id)
            .copied()
            .ok_or_else(|| Error::validation("SKU is not on the reorder list"))?;
        let supplier = row
            .preferred_supplier_id
            .ok_or_else(|| Error::validation("Preferred supplier is required"))?;
        let qty = row.suggested_qty();
        let qty = qty.to_i64().filter(|whole| Decimal::from(*whole) == qty).ok_or_else(|| Error::validation(
            "Recommended reorder quantity is fractional. Create a purchase order with an explicit whole quantity."))?;
        items.push((row, supplier, qty));
    }
    let history = factory_amounts(tx, &rows)?;
    let selected: HashSet<_> = ids.iter().copied().collect();
    if amounts.keys().any(|id| !selected.contains(id)) {
        return Err(Error::validation(
            "Factory unit amounts must belong to selected SKUs",
        ));
    }
    let mut missing = Vec::new();
    let mut by_supplier: Vec<(Uuid, Vec<LineWrite>)> = Vec::new();
    for (row, supplier, qty) in items {
        let entered = amounts.get(&row.sku_id);
        if entered.is_some_and(|amount| amount.supplier_id != supplier) {
            return Err(Error::validation(format!(
                "The preferred supplier for {} changed. Refresh the reorder list and enter the factory unit amount for the current supplier.",
                row.our_ref
            )));
        }
        let amount = entered
            .map(|amount| amount.amount)
            .or_else(|| history.get(&(row.sku_id, supplier)).copied());
        let Some(amount) = amount else {
            missing.push(row.our_ref.as_str());
            continue;
        };
        // Python constructs all validated PoLineCreate inputs before the first supplier write.
        // A legacy reorder rule can produce zero where the public PO schema requires one.
        if qty < 1 || amount <= Decimal::ZERO {
            return Err(Error::internal(
                "Reorder generated an invalid purchase order line",
            ));
        }
        let index = by_supplier
            .iter()
            .position(|(id, _)| *id == supplier)
            .unwrap_or_else(|| {
                by_supplier.push((supplier, Vec::new()));
                by_supplier.len() - 1
            });
        by_supplier[index].1.push(LineWrite {
            id: None,
            sku_id: Some(row.sku_id),
            supplier_code: None,
            description: None,
            notes: None,
            qty,
            factory_unit_amount: amount,
            factory_amount_spelling: entered.map(|amount| amount.spelling.clone()),
        });
    }
    if !missing.is_empty() {
        return Err(Error::validation(format!(
            "Enter a factory unit amount for: {}",
            missing.join(", ")
        )));
    }
    let mut drafts = Vec::with_capacity(by_supplier.len());
    for (supplier_id, lines) in by_supplier {
        let draft = purchase_orders::create(
            tx,
            NewPurchaseOrder {
                supplier_id,
                proforma_id: None,
                supplier_ref: None,
                notes: None,
                submit_for_approval: false,
                lines,
            },
        )?;
        drafts.push(draft);
    }
    Ok(ReorderDraftPoResponse {
        purchase_orders: drafts,
    })
}

fn factory_amounts(tx: &mut Tx<'_>, rows: &[ReorderRow]) -> Result<HashMap<(Uuid, Uuid), Decimal>> {
    let pairs: Vec<_> = rows.iter().filter_map(ReorderRow::factory_key).collect();
    Ok(orders::latest_factory_amounts(tx, &pairs)?)
}
