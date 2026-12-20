//! `sku_bom_lines`: the recipes of kits.

use std::collections::{HashMap, HashSet};

use diesel::{dsl::sql, prelude::*, result::Error, sql_types::Text};
use rust_decimal::Decimal;
use uuid::Uuid;

use super::{
    rows::row,
    schema::{sku_bom_lines, skus},
};
use crate::domain::{
    quantity::Quantity,
    sku_bom::{BomLine, Component, RecipeEdge, StoredQuantity},
    sku_overview::SkuKitUse,
    time::Timestamp,
};

row! {
    struct LineRow in sku_bom_lines for BomLine {
        id: Uuid,
        parent_sku_id: Uuid,
        component_sku_id: Uuid,
        qty: Quantity,
        created_at: Timestamp,
        updated_at: Timestamp,
    }
}

/// The recipe of a kit, in the order it was written. Empty for a SKU that is none.
pub fn list_by_parent(conn: &mut PgConnection, parent_sku_id: Uuid) -> QueryResult<Vec<BomLine>> {
    let mut recipes = recipes(conn, &[parent_sku_id])?;
    Ok(recipes.remove(&parent_sku_id).unwrap_or_default())
}

/// `list_by_parent` of several SKUs in one query. Those that are no kit are not in the map.
pub fn recipes(
    conn: &mut PgConnection,
    sku_ids: &[Uuid],
) -> QueryResult<HashMap<Uuid, Vec<BomLine>>> {
    if sku_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = sku_bom_lines::table
        .filter(sku_bom_lines::parent_sku_id.eq_any(sku_ids))
        .order((sku_bom_lines::created_at, sku_bom_lines::id))
        .select(LineRow::as_select())
        .load(conn)?;
    let mut found: HashMap<Uuid, Vec<BomLine>> = HashMap::new();
    for line in rows.into_iter().map(BomLine::from) {
        found.entry(line.parent_sku_id).or_default().push(line);
    }
    Ok(found)
}

/// Which of these SKUs are kits; all kits of the business for `None`.
pub fn kits(
    conn: &mut PgConnection,
    team_id: Uuid,
    sku_ids: Option<&[Uuid]>,
) -> QueryResult<HashSet<Uuid>> {
    if sku_ids.is_some_and(<[Uuid]>::is_empty) {
        return Ok(HashSet::new());
    }
    let mut query = sku_bom_lines::table
        .filter(sku_bom_lines::team_id.eq(team_id))
        .select(sku_bom_lines::parent_sku_id)
        .distinct()
        .into_boxed();
    if let Some(sku_ids) = sku_ids {
        query = query.filter(sku_bom_lines::parent_sku_id.eq_any(sku_ids));
    }
    Ok(query.load(conn)?.into_iter().collect())
}

/// Reads the graph independently of the finite quantities required by stock operations.
pub(crate) fn graph(conn: &mut PgConnection, team_id: Uuid) -> QueryResult<Vec<RecipeEdge>> {
    use sku_bom_lines::{component_sku_id, id, parent_sku_id};
    let rows: Vec<(Uuid, Uuid, Uuid, String)> = sku_bom_lines::table
        .filter(sku_bom_lines::team_id.eq(team_id))
        .select((
            id,
            parent_sku_id,
            component_sku_id,
            sql::<Text>("sku_bom_lines.qty::text"),
        ))
        .load(conn)?;
    rows.into_iter()
        .map(|(key, parent, component, text)| {
            let qty = match text.as_str() {
                "NaN" => StoredQuantity::NaN,
                "Infinity" => StoredQuantity::PositiveInfinity,
                "-Infinity" => StoredQuantity::NegativeInfinity,
                _ => StoredQuantity::Finite(
                    Decimal::from_str_exact(&text)
                        .map_err(|error| Error::DeserializationError(Box::new(error)))?,
                ),
            };
            Ok(RecipeEdge {
                id: key,
                parent_sku_id: parent,
                component_sku_id: component,
                qty,
            })
        })
        .collect()
}

/// The kits a SKU is a component of, by their reference.
pub fn used_in(
    conn: &mut PgConnection,
    team_id: Uuid,
    component_sku_id: Uuid,
) -> QueryResult<Vec<SkuKitUse>> {
    let rows: Vec<(Uuid, String, String, Quantity, bool)> = sku_bom_lines::table
        .inner_join(skus::table.on(skus::id.eq(sku_bom_lines::parent_sku_id)))
        .filter(sku_bom_lines::team_id.eq(team_id))
        .filter(sku_bom_lines::component_sku_id.eq(component_sku_id))
        .order(skus::our_ref)
        .select((
            sku_bom_lines::parent_sku_id,
            skus::our_ref,
            skus::name,
            sku_bom_lines::qty,
            skus::is_archived,
        ))
        .load(conn)?;
    let uses =
        rows.into_iter().map(
            |(parent_sku_id, our_ref, name, qty, parent_is_archived)| SkuKitUse {
                parent_sku_id,
                our_ref,
                name,
                qty,
                parent_is_archived,
            },
        );
    Ok(uses.collect())
}

pub fn delete_for_parent(conn: &mut PgConnection, parent_sku_id: Uuid) -> QueryResult<()> {
    let of_kit = sku_bom_lines::table.filter(sku_bom_lines::parent_sku_id.eq(parent_sku_id));
    diesel::delete(of_kit).execute(conn).map(|_| ())
}

/// Insert the lines of a kit one by one, each with a later `now`: that is their order.
pub fn insert(
    conn: &mut PgConnection,
    parent_sku_id: Uuid,
    component: Component,
    now: Timestamp,
) -> QueryResult<BomLine> {
    diesel::insert_into(sku_bom_lines::table)
        .values((
            sku_bom_lines::id.eq(Uuid::new_v4()),
            sku_bom_lines::parent_sku_id.eq(parent_sku_id),
            sku_bom_lines::component_sku_id.eq(component.sku_id),
            sku_bom_lines::qty.eq(component.qty),
            sku_bom_lines::created_at.eq(now),
            sku_bom_lines::updated_at.eq(now),
        ))
        .returning(LineRow::as_returning())
        .get_result(conn)
        .map(BomLine::from)
}
