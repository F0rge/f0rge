use std::collections::HashMap;

use diesel::prelude::*;
use serde_json::Value;
use uuid::Uuid;

use super::{
    schema::{product_group_variants as variants, product_groups as groups, skus, teams},
    skus::SkuRow,
};
use crate::domain::{skus::Sku, time::Timestamp};

pub fn catalogue_skus(
    conn: &mut PgConnection,
    team: Uuid,
    ids: &[Uuid],
    previously_selected: bool,
) -> QueryResult<HashMap<Uuid, Sku>> {
    let query = skus::table.filter(skus::team_id.eq(team)).into_boxed();
    let query = if previously_selected {
        query.filter(
            skus::id
                .eq_any(ids)
                .or(skus::storefront_catalogue_selected.eq(true)),
        )
    } else {
        query.filter(skus::id.eq_any(ids))
    };
    let rows = query.select(SkuRow::as_select()).load(conn)?;
    Ok(rows
        .into_iter()
        .map(Sku::from)
        .map(|sku| (sku.id, sku))
        .collect())
}

pub fn mark_curated(conn: &mut PgConnection, team: Uuid, now: Timestamp) -> QueryResult<bool> {
    let changed = diesel::update(
        teams::table
            .find(team)
            .filter(teams::storefront_curated_catalogue.eq(false)),
    )
    .set((
        teams::storefront_curated_catalogue.eq(true),
        teams::updated_at.eq(now),
    ))
    .execute(conn)?;
    if changed != 0 {
        return Ok(true);
    }
    diesel::select(diesel::dsl::exists(teams::table.find(team))).get_result(conn)
}

pub fn save_group(
    conn: &mut PgConnection,
    team: Uuid,
    id: Uuid,
    title: &str,
    options: &Value,
    now: Timestamp,
) -> QueryResult<()> {
    let previous = groups::table
        .filter(groups::team_id.eq(team))
        .find(id)
        .select((groups::title, groups::options, groups::storefront_published))
        .first::<(String, Value, bool)>(conn)
        .optional()?;
    if let Some((old_title, old_options, published)) = previous {
        if old_title != title || &old_options != options || !published {
            diesel::update(groups::table.filter(groups::team_id.eq(team)).find(id))
                .set((
                    (old_title != title).then(|| groups::title.eq(title)),
                    (&old_options != options).then(|| groups::options.eq(options)),
                    (!published).then(|| groups::storefront_published.eq(true)),
                    groups::updated_at.eq(now),
                ))
                .execute(conn)?;
        }
    } else {
        diesel::insert_into(groups::table)
            .values((
                groups::id.eq(id),
                groups::team_id.eq(team),
                groups::title.eq(title),
                groups::options.eq(options),
                groups::storefront_published.eq(true),
                groups::created_at.eq(now),
                groups::updated_at.eq(now),
            ))
            .execute(conn)?;
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
pub struct Variant {
    pub group: Uuid,
    pub options: Value,
    pub signature: String,
}

pub fn existing_variants(
    conn: &mut PgConnection,
    team: Uuid,
    edited: &[Uuid],
    groups: &[Uuid],
) -> QueryResult<Vec<(Uuid, Uuid, Variant)>> {
    let rows = variants::table
        .filter(variants::team_id.eq(team))
        .filter(
            variants::source_sku_id
                .eq_any(edited)
                .or(variants::product_group_id.eq_any(groups)),
        )
        .select((
            variants::id,
            variants::source_sku_id,
            variants::product_group_id,
            variants::options,
            variants::option_signature,
        ))
        .load::<(Uuid, Uuid, Uuid, Value, String)>(conn)?;
    Ok(rows
        .into_iter()
        .map(|(id, sku, group, options, signature)| {
            (
                id,
                sku,
                Variant {
                    group,
                    options,
                    signature,
                },
            )
        })
        .collect())
}

pub fn remove_variants(conn: &mut PgConnection, team: Uuid, ids: &[Uuid]) -> QueryResult<()> {
    diesel::delete(
        variants::table
            .filter(variants::team_id.eq(team))
            .filter(variants::id.eq_any(ids)),
    )
    .execute(conn)?;
    Ok(())
}

pub fn add_variant(
    conn: &mut PgConnection,
    team: Uuid,
    sku: Uuid,
    variant: &Variant,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::insert_into(variants::table)
        .values((
            variants::id.eq(Uuid::new_v4()),
            variants::team_id.eq(team),
            variants::source_sku_id.eq(sku),
            variants::product_group_id.eq(variant.group),
            variants::options.eq(&variant.options),
            variants::option_signature.eq(&variant.signature),
            variants::created_at.eq(now),
            variants::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}
