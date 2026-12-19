//! The recipes of kits.

use std::collections::HashSet;

use uuid::Uuid;

use super::skus;
use crate::{
    domain::{
        error::{Error, Found, Result},
        sku_bom::{BomLine, Component, connected, graph_of, graph_problem},
    },
    infrastructure::db::{OnIntegrity, Tx, sku_bom},
};

pub fn list(tx: &mut Tx<'_>, parent_sku_id: Uuid) -> Result<Vec<BomLine>> {
    skus::find(tx, parent_sku_id)?;
    Ok(sku_bom::list_by_parent(tx, parent_sku_id)?)
}

/// Makes the recipe of a kit exactly `components`. With none the SKU is no kit any more.
pub fn replace(
    tx: &mut Tx<'_>,
    parent_sku_id: Uuid,
    components: &[Component],
) -> Result<Vec<BomLine>> {
    let team_id = tx.team_id()?;
    let component_ids: Vec<Uuid> = components
        .iter()
        .map(|component| component.sku_id)
        .collect();
    let locked = skus::lock(tx, &[&[parent_sku_id], &component_ids[..]].concat())?;
    let find = |id: Uuid| locked.iter().find(|sku| sku.id == id);
    let parent = find(parent_sku_id).found("SKU not found")?;
    if parent.is_archived {
        return Err(Error::conflict("Restore the kit before editing its recipe"));
    }
    if parent.till_no_stock_required && !components.is_empty() {
        return Err(Error::conflict(
            "Turn off non-stock till sales before adding a kit recipe",
        ));
    }
    let lines = connected(parent_sku_id, sku_bom::list_all(tx, team_id)?);
    let (current, others): (Vec<BomLine>, Vec<BomLine>) = lines
        .iter()
        .cloned()
        .partition(|line| line.parent_sku_id == parent_sku_id);
    // Imported bad recipes must be repairable one kit at a time. Fewer lines, none of them
    // new or larger, can only remove dependencies.
    let is_contained = |component: &Component| {
        let stored = current
            .iter()
            .find(|line| line.component_sku_id == component.sku_id);
        stored.is_some_and(|line| component.qty <= line.qty.0)
    };
    let removal_only = graph_problem(&graph_of(&lines)).is_some()
        && components.len() < current.len()
        && components.iter().all(is_contained);

    let kits = sku_bom::kits(tx, team_id, Some(&component_ids))?;
    let mut seen = HashSet::new();
    for id in component_ids {
        if id == parent_sku_id {
            return Err(Error::validation(
                "BOM cannot include the parent SKU as a component",
            ));
        }
        if !seen.insert(id) {
            return Err(Error::validation("Duplicate component SKU in BOM"));
        }
        if find(id).found("SKU not found")?.is_archived {
            return Err(Error::conflict(
                "Restore the component before adding it to a kit",
            ));
        }
        if !removal_only && kits.contains(&id) {
            return Err(Error::validation("Nested kits are not supported"));
        }
    }
    let mut prospective = graph_of(&others);
    prospective.extend(
        components
            .iter()
            .map(|component| (parent_sku_id, component.sku_id, component.qty)),
    );
    if let Some(problem) = graph_problem(&prospective).filter(|_| !removal_only) {
        return Err(Error::conflict(problem));
    }
    tx.unit_of_work(|tx| {
        sku_bom::delete_for_parent(tx, parent_sku_id)?;
        let insert = |component: &Component| {
            let now = tx.now();
            Ok(sku_bom::insert(tx, parent_sku_id, *component, now)?)
        };
        components.iter().map(insert).collect()
    })
    .on_integrity(|| Error::conflict("A BOM line for this component already exists"))
}
