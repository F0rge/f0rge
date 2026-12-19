//! `skus`, as other documents read them. Lane i-skus adds creating, editing and the lists.

use diesel::{
    dsl::sql,
    expression::SqlLiteral,
    pg::Pg,
    prelude::*,
    sql_types::{Array, Nullable, Text},
};
use rust_decimal::Decimal;
use uuid::Uuid;

use super::{
    functions::lower,
    rows::row,
    schema::{skus, teams},
};
use crate::domain::{
    skus::{Lifecycle, Sku, SkuFilter},
    time::{Timestamp, UtcTimestamp},
};

row! {
    struct SkuRow in skus for Sku {
        id: Uuid,
        our_ref: String,
        our_barcode: String,
        name: String,
        design: String,
        fabric: String,
        supplier_ref: Option<String>,
        preferred_supplier_id: Option<Uuid>,
        lead_time_days: Option<i32>,
        made_to_order_capacity: Option<i32>,
        made_to_order_lead_time_min_days: Option<i32>,
        made_to_order_lead_time_max_days: Option<i32>,
        made_to_order_expires_at: Option<UtcTimestamp>,
        made_to_order_offer_id: Option<Uuid>,
        reorder_min: Option<i32>,
        category: Option<String>,
        category_id: Option<Uuid>,
        subcategory_id: Option<Uuid>,
        colour_name: Option<String>,
        main_material_id: Option<Uuid>,
        sell_multiple: i32,
        min_sell_qty: i32,
        order_up_to: Option<i32>,
        do_not_reorder: bool,
        photo_storage_key: Option<String>,
        // A check constraint forbids NULL elements, which Diesel assumes every array may have.
        #[diesel(select_expression = sql::<Nullable<Array<Text>>>("skus.gallery_photo_keys"))]
        #[diesel(select_expression_type = SqlLiteral<Nullable<Array<Text>>>)]
        gallery_photo_keys: Option<Vec<String>>,
        setting_photo_storage_key: Option<String>,
        detail_photo_storage_key: Option<String>,
        second_detail_photo_storage_key: Option<String>,
        swatch_hex: Option<String>,
        width_cm: Option<Decimal>,
        depth_cm: Option<Decimal>,
        height_cm: Option<Decimal>,
        diameter_cm: Option<Decimal>,
        notes: Option<String>,
        piece_count: Option<i32>,
        storefront_catalogue_selected: bool,
        stockist_ex_vat: Option<Decimal>,
        wholesale_ex_vat: Option<Decimal>,
        decorator_ex_vat: Option<Decimal>,
        retail_ex_vat: Option<Decimal>,
        carton_count: i32,
        is_sellable: bool,
        till_no_stock_required: bool,
        exclude_from_commission: bool,
        storefront_published: bool,
        storefront_hidden: bool,
        is_archived: bool,
        archived_at: Option<Timestamp>,
        archived_by_id: Option<Uuid>,
        created_at: Timestamp,
        updated_at: Timestamp,
    }
}

/// Makes `%`, `_` and `\` in typed text match themselves in LIKE.
pub fn escape_like(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

/// The SKUs a filter keeps. Add an order, a limit or a count.
pub fn filtered(team_id: Uuid, filter: &SkuFilter) -> skus::BoxedQuery<'static, Pg> {
    let mut query = skus::table.filter(skus::team_id.eq(team_id)).into_boxed();
    query = match filter.lifecycle {
        Lifecycle::All => query,
        Lifecycle::Active => query.filter(skus::is_archived.eq(false)),
        Lifecycle::Archived => query.filter(skus::is_archived.eq(true)),
    };
    if let Some(supplier_id) = filter.preferred_supplier_id {
        query = query.filter(skus::preferred_supplier_id.eq(supplier_id));
    }
    if let Some(category) = &filter.category {
        let category = category.to_lowercase();
        query = query.filter(lower(skus::category.assume_not_null()).eq(category));
    }
    if let Some(q) = filter.q.as_deref().filter(|q| !q.is_empty()) {
        let pattern = format!("%{}%", escape_like(q));
        query = query.filter(
            skus::name
                .ilike(pattern.clone())
                .or(skus::our_ref.ilike(pattern.clone()))
                .or(skus::our_barcode.ilike(pattern)),
        );
    }
    query
}

pub fn list_all(
    conn: &mut PgConnection,
    team_id: Uuid,
    filter: &SkuFilter,
) -> QueryResult<Vec<Sku>> {
    let rows = filtered(team_id, filter)
        .order((skus::our_ref, skus::id))
        .select(SkuRow::as_select())
        .load(conn)?;
    Ok(rows.into_iter().map(Sku::from).collect())
}

pub fn by_id(conn: &mut PgConnection, team_id: Uuid, id: Uuid) -> QueryResult<Option<Sku>> {
    let found = skus::table
        .find(id)
        .filter(skus::team_id.eq(team_id))
        .select(SkuRow::as_select())
        .first(conn)
        .optional()?;
    Ok(found.map(Sku::from))
}

pub fn list_by_ids(conn: &mut PgConnection, team_id: Uuid, ids: &[Uuid]) -> QueryResult<Vec<Sku>> {
    let rows = skus::table
        .filter(skus::id.eq_any(ids).and(skus::team_id.eq(team_id)))
        .select(SkuRow::as_select())
        .load(conn)?;
    Ok(rows.into_iter().map(Sku::from).collect())
}

/// Locks the business's row: the gate before SKU rows, see `application::skus::lock`.
pub fn lock_catalogue(conn: &mut PgConnection, team_id: Uuid) -> QueryResult<()> {
    let team = teams::table.find(team_id).select(teams::id).for_update();
    team.first::<Uuid>(conn).optional().map(|_| ())
}

/// Locks these SKUs in the order of their IDs and returns them as they are now.
pub fn lock_by_ids(conn: &mut PgConnection, team_id: Uuid, ids: &[Uuid]) -> QueryResult<Vec<Sku>> {
    let rows = skus::table
        .filter(skus::team_id.eq(team_id).and(skus::id.eq_any(ids)))
        .order(skus::id)
        .select(SkuRow::as_select())
        .for_update()
        .load(conn)?;
    Ok(rows.into_iter().map(Sku::from).collect())
}
