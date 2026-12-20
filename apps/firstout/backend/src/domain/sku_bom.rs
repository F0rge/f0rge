//! Kits: the components one unit of a SKU is made of. A component never has components.

use std::collections::{HashMap, HashSet};

use rust_decimal::{Decimal, prelude::ToPrimitive};
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    error::{Error, Result},
    quantity::{Quantity, quantity_text},
    time::Timestamp,
};

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[schema(as = SkuBomLineResponse)]
pub struct BomLine {
    pub id: Uuid,
    pub parent_sku_id: Uuid,
    pub component_sku_id: Uuid,
    pub qty: Quantity,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// A line of a recipe to store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Component {
    pub sku_id: Uuid,
    pub qty: Decimal,
}

/// A persisted graph edge. A legacy import can leave a nonfinite NUMERIC even though
/// recipe reads and writes for stock operations require a finite quantity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RecipeEdge {
    pub id: Uuid,
    pub parent_sku_id: Uuid,
    pub component_sku_id: Uuid,
    pub qty: StoredQuantity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StoredQuantity {
    Finite(Decimal),
    NaN,
    PositiveInfinity,
    NegativeInfinity,
}

impl StoredQuantity {
    pub fn finite(self) -> Option<Decimal> {
        match self {
            Self::Finite(qty) => Some(qty),
            _ => None,
        }
    }

    pub fn text(self) -> String {
        match self {
            Self::Finite(qty) => quantity_text(qty),
            Self::NaN => "NaN".into(),
            Self::PositiveInfinity => "Infinity".into(),
            Self::NegativeInfinity => "-Infinity".into(),
        }
    }

    /// Python's Decimal comparison rejects a retained NaN. A repair can omit that row.
    pub fn can_retain(self, revised: Decimal) -> Result<bool> {
        match self {
            Self::Finite(stored) => Ok(revised <= stored),
            Self::NaN => Err(Error::internal(
                "Cannot compare an unordered legacy kit quantity",
            )),
            Self::PositiveInfinity => Ok(true),
            Self::NegativeInfinity => Ok(false),
        }
    }
}

/// Units of a component for `kit_qty` kits. Stock is counted in whole units.
///
/// Cin7 assemblies can have fractional components, for example 0.5 m of fabric. They are kept
/// as they are, but picking or selling such a kit from stock is refused, not rounded.
pub fn whole_component_qty(bom_qty: Decimal, kit_qty: i32) -> Result<i32> {
    let need = bom_qty * Decimal::from(kit_qty);
    if !need.fract().is_zero() {
        return Err(Error::validation(
            "Kit has a fractional component quantity and cannot be picked or sold from stock",
        ));
    }
    need.to_i32()
        .ok_or_else(|| Error::internal(format!("{need} component units are too many")))
}

/// The lines that reach `sku_id` over any number of kits and shared components.
pub(crate) fn connected(sku_id: Uuid, mut lines: Vec<RecipeEdge>) -> Vec<RecipeEdge> {
    let mut neighbours: HashMap<Uuid, Vec<Uuid>> = HashMap::new();
    for line in &lines {
        let (parent, component) = (line.parent_sku_id, line.component_sku_id);
        neighbours.entry(parent).or_default().push(component);
        neighbours.entry(component).or_default().push(parent);
    }
    let (mut reached, mut next) = (HashSet::from([sku_id]), vec![sku_id]);
    while let Some(id) = next.pop() {
        for neighbour in neighbours.remove(&id).unwrap_or_default() {
            if reached.insert(neighbour) {
                next.push(neighbour);
            }
        }
    }
    lines.retain(|line| reached.contains(&line.parent_sku_id));
    lines
}

/// An import can leave recipes that the API refuses.
pub(crate) fn graph_problem(lines: &[RecipeEdge]) -> Option<&'static str> {
    let parents: HashSet<Uuid> = lines.iter().map(|line| line.parent_sku_id).collect();
    lines.iter().find_map(|line| {
        if line.qty.finite().is_none_or(|qty| qty <= Decimal::ZERO)
            || line.parent_sku_id == line.component_sku_id
        {
            Some("The kit recipe needs correction before changing archive status")
        } else if parents.contains(&line.component_sku_id) {
            Some("Nested or cyclic kits need correction before changing archive status")
        } else {
            None
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_whole_component_qty_refuses_fractional_need() {
        let need = |qty: &str, kits| whole_component_qty(qty.parse().unwrap(), kits);
        assert_eq!(need("2", 3).unwrap(), 6);
        assert_eq!(need("0.5", 2).unwrap(), 1);
        let refused = need("0.5", 1).unwrap_err();
        assert!(refused.is(crate::domain::error::Kind::Validation));
    }

    fn line(parent: u128, component: u128) -> RecipeEdge {
        RecipeEdge {
            id: Uuid::nil(),
            parent_sku_id: Uuid::from_u128(parent),
            component_sku_id: Uuid::from_u128(component),
            qty: StoredQuantity::Finite(Decimal::ONE),
        }
    }

    #[test]
    fn kits_that_share_a_component_are_one_graph() {
        let lines = vec![line(1, 2), line(3, 2), line(3, 4), line(8, 9)];
        assert_eq!(connected(Uuid::from_u128(4), lines.clone()).len(), 3);
        assert_eq!(connected(Uuid::from_u128(5), lines.clone()), []);
        assert_eq!(graph_problem(&lines), None);
        let nested = [line(1, 2), line(2, 4)];
        let problem = graph_problem(&nested).unwrap();
        assert!(problem.starts_with("Nested or cyclic"));
        let own = graph_problem(&[line(1, 1)]).unwrap();
        assert!(own.starts_with("The kit recipe"));
    }
}
