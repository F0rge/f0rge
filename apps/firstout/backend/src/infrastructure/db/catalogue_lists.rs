//! `sku_categories`, `materials` and `sku_materials`, and what follows them in `skus` and
//! `category_account_maps`.
//!
//! Every query is filtered by the business as well as by row-level security.

use std::collections::HashMap;

use diesel::{
    dsl::count_star,
    prelude::*,
    sql_types::{BigInt, Nullable, Text, Uuid as SqlUuid},
};
use uuid::Uuid;

use super::{
    functions::lower,
    rows::row,
    schema::{accounts, category_account_maps, materials, sku_categories, skus},
};
use crate::domain::{
    catalogue_lists::{FinishedSku, Material, MaterialFamily, SalesAccount, SkuCategory},
    text::strip,
    time::Timestamp,
};

row! {
    struct CategoryRow in sku_categories for SkuCategory {
        id: Uuid,
        name: String,
        parent_id: Option<Uuid>,
        shop_category: Option<String>,
        is_archived: bool,
    }
}

row! {
    struct MaterialRow in materials for Material {
        id: Uuid,
        name: String,
        family: MaterialFamily,
        is_archived: bool,
    }
}

row! {
    struct FinishedSkuRow in skus for FinishedSku {
        id: Uuid,
        our_ref: String,
        design: String,
        fabric: String,
        colour_name: Option<String>,
    }
}

/// A SKU's category as text and as a link.
#[derive(Debug, Clone, QueryableByName)]
pub struct CategoryLink {
    #[diesel(sql_type = SqlUuid)]
    pub id: Uuid,
    #[diesel(sql_type = Nullable<Text>)]
    pub category: Option<String>,
    #[diesel(sql_type = Nullable<SqlUuid>)]
    pub category_id: Option<Uuid>,
    #[diesel(sql_type = Nullable<SqlUuid>)]
    pub subcategory_id: Option<Uuid>,
    /// The top-level category the text names, whatever its capitals.
    #[diesel(sql_type = Nullable<SqlUuid>)]
    pub named: Option<Uuid>,
}

#[derive(QueryableByName)]
struct Count {
    #[diesel(sql_type = SqlUuid)]
    id: Uuid,
    #[diesel(sql_type = BigInt)]
    count: i64,
}

// Categories.

pub fn category(
    conn: &mut PgConnection,
    team_id: Uuid,
    id: Uuid,
) -> QueryResult<Option<SkuCategory>> {
    Ok(categories_by_ids(conn, team_id, &[id])?.pop())
}

pub fn categories_by_ids(
    conn: &mut PgConnection,
    team_id: Uuid,
    ids: &[Uuid],
) -> QueryResult<Vec<SkuCategory>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let rows = sku_categories::table
        .filter(sku_categories::team_id.eq(team_id))
        .filter(sku_categories::id.eq_any(ids))
        .select(CategoryRow::as_select())
        .load(conn)?;
    Ok(rows.into_iter().map(SkuCategory::from).collect())
}

/// Every category and sub-category, archived too. An active one comes before an archived one,
/// an older one before a newer one.
pub fn list_categories(conn: &mut PgConnection, team_id: Uuid) -> QueryResult<Vec<SkuCategory>> {
    let rows = sku_categories::table
        .filter(sku_categories::team_id.eq(team_id))
        .order((
            sku_categories::is_archived,
            sku_categories::created_at,
            sku_categories::id,
        ))
        .select(CategoryRow::as_select())
        .load(conn)?;
    Ok(rows.into_iter().map(SkuCategory::from).collect())
}

/// The active categories of one level: top-level, or one parent's children.
pub fn active_level(
    conn: &mut PgConnection,
    team_id: Uuid,
    parent_id: Option<Uuid>,
) -> QueryResult<Vec<SkuCategory>> {
    let rows = sku_categories::table
        .filter(sku_categories::team_id.eq(team_id))
        .filter(sku_categories::is_archived.eq(false))
        .filter(sku_categories::parent_id.is_not_distinct_from(parent_id))
        .select(CategoryRow::as_select())
        .load(conn)?;
    Ok(rows.into_iter().map(SkuCategory::from).collect())
}

pub fn insert_category(
    conn: &mut PgConnection,
    name: &str,
    parent_id: Option<Uuid>,
    shop_category: Option<&str>,
    now: Timestamp,
) -> QueryResult<Uuid> {
    let id = Uuid::new_v4();
    diesel::insert_into(sku_categories::table)
        .values((
            sku_categories::id.eq(id),
            sku_categories::name.eq(name),
            sku_categories::parent_id.eq(parent_id),
            sku_categories::shop_category.eq(shop_category),
            sku_categories::is_archived.eq(false),
            sku_categories::created_at.eq(now),
            sku_categories::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(id)
}

/// Writes the fields that differ from `before`, or nothing.
pub fn save_category(
    conn: &mut PgConnection,
    before: &SkuCategory,
    category: &SkuCategory,
    now: Timestamp,
) -> QueryResult<()> {
    if before == category {
        return Ok(());
    }
    diesel::update(sku_categories::table.find(category.id))
        .set((
            (before.name != category.name).then(|| sku_categories::name.eq(&category.name)),
            (before.shop_category != category.shop_category)
                .then(|| sku_categories::shop_category.eq(&category.shop_category)),
            (before.is_archived != category.is_archived).then(|| {
                (
                    sku_categories::is_archived.eq(category.is_archived),
                    sku_categories::archived_at.eq(category.is_archived.then_some(now)),
                )
            }),
            sku_categories::updated_at.eq(now),
        ))
        .execute(conn)
        .map(|_| ())
}

pub fn archive_children(
    conn: &mut PgConnection,
    team_id: Uuid,
    parent_id: Uuid,
    now: Timestamp,
) -> QueryResult<()> {
    let children = sku_categories::table
        .filter(sku_categories::team_id.eq(team_id))
        .filter(sku_categories::parent_id.eq(parent_id))
        .filter(sku_categories::is_archived.eq(false));
    diesel::update(children)
        .set((
            sku_categories::is_archived.eq(true),
            sku_categories::archived_at.eq(now),
            sku_categories::updated_at.eq(now),
        ))
        .execute(conn)
        .map(|_| ())
}

/// Active SKUs per category and per sub-category. The IDs never collide.
pub fn category_sku_counts(
    conn: &mut PgConnection,
    team_id: Uuid,
) -> QueryResult<HashMap<Uuid, i64>> {
    let active = skus::team_id.eq(team_id).and(skus::is_archived.eq(false));
    let mut counts: Vec<(Uuid, i64)> = skus::table
        .group_by(skus::category_id)
        .filter(active.and(skus::category_id.is_not_null()))
        .select((skus::category_id.assume_not_null(), count_star()))
        .load(conn)?;
    counts.extend(
        skus::table
            .group_by(skus::subcategory_id)
            .filter(active.and(skus::subcategory_id.is_not_null()))
            .select((skus::subcategory_id.assume_not_null(), count_star()))
            .load::<(Uuid, i64)>(conn)?,
    );
    Ok(counts.into_iter().collect())
}

/// Active SKUs in this category or sub-category.
pub fn category_sku_count(
    conn: &mut PgConnection,
    team_id: Uuid,
    category: &SkuCategory,
) -> QueryResult<i64> {
    let mut query = skus::table
        .filter(skus::team_id.eq(team_id).and(skus::is_archived.eq(false)))
        .count()
        .into_boxed();
    query = if category.parent_id.is_none() {
        query.filter(skus::category_id.eq(category.id))
    } else {
        query.filter(skus::subcategory_id.eq(category.id))
    };
    query.get_result(conn)
}

/// Where sales post, by lower-case category name, as posting looks it up.
pub fn sales_accounts(
    conn: &mut PgConnection,
    team_id: Uuid,
) -> QueryResult<HashMap<String, SalesAccount>> {
    let rows: Vec<(String, String, String)> = category_account_maps::table
        .inner_join(
            accounts::table.on(accounts::code
                .eq(category_account_maps::sales_code)
                .and(accounts::team_id.eq(category_account_maps::team_id))),
        )
        .filter(category_account_maps::team_id.eq(team_id))
        .select((
            category_account_maps::category,
            accounts::code,
            accounts::name,
        ))
        .load(conn)?;
    Ok(rows
        .into_iter()
        .map(|(category, code, name)| (category.to_lowercase(), SalesAccount { code, name }))
        .collect())
}

/// The ledger map of a category name, matched as posting does: its ID and its spelling.
pub fn account_map(
    conn: &mut PgConnection,
    team_id: Uuid,
    name: &str,
) -> QueryResult<Option<(Uuid, String)>> {
    category_account_maps::table
        .filter(category_account_maps::team_id.eq(team_id))
        .filter(lower(category_account_maps::category).eq(strip(name).to_lowercase()))
        .select((category_account_maps::id, category_account_maps::category))
        .first(conn)
        .optional()
}

pub fn rename_account_map(
    conn: &mut PgConnection,
    id: Uuid,
    name: &str,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(category_account_maps::table.find(id))
        .set((
            category_account_maps::category.eq(name),
            category_account_maps::updated_at.eq(now),
        ))
        .execute(conn)
        .map(|_| ())
}

/// `skus.category` follows the name. `updated_at` stays: the shop feed does not carry the
/// name, so a rename must not make every SKU look changed to the storefront.
pub fn rename_on_skus(
    conn: &mut PgConnection,
    team_id: Uuid,
    category_id: Uuid,
    name: &str,
) -> QueryResult<()> {
    let in_category = skus::table
        .filter(skus::team_id.eq(team_id))
        .filter(skus::category_id.eq(category_id));
    diesel::update(in_category)
        .set(skus::category.eq(name))
        .execute(conn)
        .map(|_| ())
}

/// Moves `updated_at` of the SKUs whose shop section changed, so the shop feed sends them.
pub fn touch_skus(
    conn: &mut PgConnection,
    team_id: Uuid,
    category_id: Uuid,
    now: Timestamp,
) -> QueryResult<()> {
    let in_category = skus::table
        .filter(skus::team_id.eq(team_id))
        .filter(skus::category_id.eq(category_id));
    diesel::update(in_category)
        .set(skus::updated_at.eq(now))
        .execute(conn)
        .map(|_| ())
}

/// The SKUs whose category text and link disagree, or whose text names no category. Ordered
/// by ID. Matches like the unique index does; an active category wins over an archived one.
pub fn disagreeing_links(conn: &mut PgConnection, team_id: Uuid) -> QueryResult<Vec<CategoryLink>> {
    diesel::sql_query(
        "SELECT s.id, s.category, s.category_id, s.subcategory_id, named.id AS named
         FROM skus s
         LEFT JOIN LATERAL (
             SELECT c.id FROM sku_categories c
             WHERE c.team_id = s.team_id AND c.parent_id IS NULL
               AND lower(c.name) = lower(btrim(s.category))
             ORDER BY c.is_archived, c.created_at, c.id
             LIMIT 1
         ) named ON true
         WHERE s.team_id = $1
           AND CASE WHEN btrim(coalesce(s.category, '')) = ''
                    THEN s.category_id IS NOT NULL
                    ELSE named.id IS NULL OR s.category_id IS DISTINCT FROM named.id
               END
         ORDER BY s.id",
    )
    .bind::<SqlUuid, _>(team_id)
    .load(conn)
}

/// Both links in one statement: the database checks the pair.
pub fn relink(
    conn: &mut PgConnection,
    link: &CategoryLink,
    category: Option<&SkuCategory>,
    subcategory_id: Option<Uuid>,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(skus::table.find(link.id))
        .set((
            skus::category_id.eq(category.map(|category| category.id)),
            skus::subcategory_id.eq(subcategory_id),
            category
                .filter(|category| link.category.as_ref() != Some(&category.name))
                .map(|category| skus::category.eq(&category.name)),
            skus::updated_at.eq(now),
        ))
        .execute(conn)
        .map(|_| ())
}

// Materials.

pub fn material(conn: &mut PgConnection, team_id: Uuid, id: Uuid) -> QueryResult<Option<Material>> {
    Ok(materials_by_ids(conn, team_id, &[id])?.pop())
}

pub fn materials_by_ids(
    conn: &mut PgConnection,
    team_id: Uuid,
    ids: &[Uuid],
) -> QueryResult<Vec<Material>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let rows = materials::table
        .filter(materials::team_id.eq(team_id))
        .filter(materials::id.eq_any(ids))
        .select(MaterialRow::as_select())
        .load(conn)?;
    Ok(rows.into_iter().map(Material::from).collect())
}

/// Every material, archived too. No order.
pub fn list_materials(conn: &mut PgConnection, team_id: Uuid) -> QueryResult<Vec<Material>> {
    let rows = materials::table
        .filter(materials::team_id.eq(team_id))
        .select(MaterialRow::as_select())
        .load(conn)?;
    Ok(rows.into_iter().map(Material::from).collect())
}

pub fn insert_material(
    conn: &mut PgConnection,
    name: &str,
    family: MaterialFamily,
    now: Timestamp,
) -> QueryResult<Uuid> {
    let id = Uuid::new_v4();
    diesel::insert_into(materials::table)
        .values((
            materials::id.eq(id),
            materials::name.eq(name),
            materials::family.eq(family),
            materials::is_archived.eq(false),
            materials::created_at.eq(now),
            materials::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(id)
}

/// Writes the fields that differ from `before`, or nothing.
pub fn save_material(
    conn: &mut PgConnection,
    before: &Material,
    material: &Material,
    now: Timestamp,
) -> QueryResult<()> {
    if before == material {
        return Ok(());
    }
    diesel::update(materials::table.find(material.id))
        .set((
            (before.name != material.name).then(|| materials::name.eq(&material.name)),
            (before.family != material.family).then(|| materials::family.eq(material.family)),
            (before.is_archived != material.is_archived).then(|| {
                (
                    materials::is_archived.eq(material.is_archived),
                    materials::archived_at.eq(material.is_archived.then_some(now)),
                )
            }),
            materials::updated_at.eq(now),
        ))
        .execute(conn)
        .map(|_| ())
}

/// Active SKUs per material, counted once when it is both the main and another material.
pub fn material_sku_counts(
    conn: &mut PgConnection,
    team_id: Uuid,
) -> QueryResult<HashMap<Uuid, i64>> {
    let counts: Vec<Count> = diesel::sql_query(
        "SELECT uses.material_id AS id, count(*) AS count
         FROM (
             SELECT main_material_id AS material_id, id AS sku_id FROM skus
             WHERE team_id = $1 AND main_material_id IS NOT NULL AND NOT is_archived
             UNION
             SELECT other.material_id, other.sku_id FROM sku_materials other
             JOIN skus ON skus.id = other.sku_id AND skus.team_id = other.team_id
             WHERE other.team_id = $1 AND NOT skus.is_archived
         ) uses
         GROUP BY uses.material_id",
    )
    .bind::<SqlUuid, _>(team_id)
    .load(conn)?;
    Ok(counts.into_iter().map(|row| (row.id, row.count)).collect())
}

/// Every SKU whose main material this is, archived too, by our reference.
pub fn skus_made_of(
    conn: &mut PgConnection,
    team_id: Uuid,
    material_id: Uuid,
) -> QueryResult<Vec<FinishedSku>> {
    let rows = skus::table
        .filter(skus::team_id.eq(team_id))
        .filter(skus::main_material_id.eq(material_id))
        .order((skus::our_ref, skus::id))
        .select(FinishedSkuRow::as_select())
        .load(conn)?;
    Ok(rows.into_iter().map(FinishedSku::from).collect())
}

/// The other SKUs with one of these lower-case designs and one of these lower-case finishes:
/// a few more than the pairs they came from. By our reference.
pub fn skus_with_finish<'a>(
    conn: &mut PgConnection,
    team_id: Uuid,
    pairs: impl Iterator<Item = &'a (String, String)>,
    except: &[Uuid],
) -> QueryResult<Vec<FinishedSku>> {
    let (designs, finishes): (Vec<&str>, Vec<&str>) = pairs
        .map(|(design, finish)| (design.as_str(), finish.as_str()))
        .unzip();
    let rows = skus::table
        .filter(skus::team_id.eq(team_id))
        .filter(skus::id.ne_all(except))
        .filter(lower(skus::design).eq_any(designs))
        .filter(lower(skus::fabric).eq_any(finishes))
        .order((skus::our_ref, skus::id))
        .select(FinishedSkuRow::as_select())
        .load(conn)?;
    Ok(rows.into_iter().map(FinishedSku::from).collect())
}

/// `updated_at` stays: the shop feed sends neither the finish label nor material names.
pub fn set_finish_label(
    conn: &mut PgConnection,
    team_id: Uuid,
    sku_id: Uuid,
    label: &str,
) -> QueryResult<()> {
    let sku = skus::table.find(sku_id).filter(skus::team_id.eq(team_id));
    diesel::update(sku)
        .set(skus::fabric.eq(label))
        .execute(conn)
        .map(|_| ())
}
