//! Reads what `domain::suspect_price` compares with.

use std::collections::HashMap;

use rust_decimal::Decimal;
use uuid::Uuid;

use super::pricing::keys_of;
use crate::{
    domain::{
        error::Result, location_stock::sku_level_unit_cost, permissions::STOCK_COST_VIEW,
        suspect_price::suspect_line_warning,
    },
    infrastructure::db::{Tx, location_stock},
};

/// The weighted average cost of what is on hand. A SKU with no known cost is absent.
pub fn average_costs(tx: &mut Tx<'_>, sku_ids: &[Uuid]) -> Result<HashMap<Uuid, Decimal>> {
    let pairs = location_stock::on_hand_cost_pairs(tx, sku_ids)?;
    Ok(pairs
        .into_iter()
        .filter_map(|(sku_id, stock)| Some((sku_id, sku_level_unit_cost(stock)?)))
        .collect())
}

/// A stored line to warn about.
#[derive(Debug, Clone, Copy)]
pub struct StoredUnit {
    pub sku_id: Option<Uuid>,
    pub unit_ex_vat: Decimal,
    /// `None` when the line has no discount column or was stored before it.
    pub discount_percent: Option<Decimal>,
}

/// `suspect_price_warning` for the lines of a document, in order: Python's
/// `annotate_line_warnings`. Writes nothing.
///
/// `inclusive_vat_rate` is the document's rate when its prices include VAT.
pub fn line_warnings(
    tx: &mut Tx<'_>,
    lines: &[StoredUnit],
    viewer_user_id: Option<Uuid>,
    inclusive_vat_rate: Option<Decimal>,
) -> Result<Vec<Option<String>>> {
    let sku_ids: Vec<Uuid> = lines.iter().filter_map(|line| line.sku_id).collect();
    let costs = average_costs(tx, &sku_ids)?;
    let reveal_cost = keys_of(tx, viewer_user_id)?.contains(STOCK_COST_VIEW);
    Ok(lines
        .iter()
        .map(|line| {
            suspect_line_warning(
                line.unit_ex_vat,
                line.discount_percent,
                line.sku_id.and_then(|id| costs.get(&id).copied()),
                reveal_cost,
                inclusive_vat_rate,
            )
        })
        .collect())
}
