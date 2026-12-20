//! `skus` and `sku_materials`.

use std::collections::{BTreeSet, HashMap};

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
    schema::{sku_materials, skus, teams},
};
use crate::domain::{
    python_text::casefold,
    skus::{Lifecycle, PhotoKeys, Sku, SkuFilter, SkuLabel},
    text::strip,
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

/// The photos of a SKU, for a query that does not need the rest:
/// `.select((skus::id, PhotoRow::as_select()))`, then `PhotoKeys::from(row)`.
#[derive(Queryable, Selectable)]
#[diesel(table_name = skus)]
#[diesel(check_for_backend(Pg))]
pub struct PhotoRow {
    photo_storage_key: Option<String>,
    #[diesel(select_expression = sql::<Nullable<Array<Text>>>("skus.gallery_photo_keys"))]
    #[diesel(select_expression_type = SqlLiteral<Nullable<Array<Text>>>)]
    gallery_photo_keys: Option<Vec<String>>,
    setting_photo_storage_key: Option<String>,
    detail_photo_storage_key: Option<String>,
    second_detail_photo_storage_key: Option<String>,
}

impl From<PhotoRow> for PhotoKeys {
    fn from(row: PhotoRow) -> Self {
        Self {
            photo_storage_key: row.photo_storage_key,
            gallery_photo_keys: row.gallery_photo_keys,
            setting_photo_storage_key: row.setting_photo_storage_key,
            detail_photo_storage_key: row.detail_photo_storage_key,
            second_detail_photo_storage_key: row.second_detail_photo_storage_key,
        }
    }
}

row! {
    struct LabelRow in skus for SkuLabel {
        id: Uuid,
        our_ref: String,
        name: String,
    }
}

/// What a picker shows of a SKU.
#[derive(Queryable, Selectable)]
#[diesel(table_name = skus)]
#[diesel(check_for_backend(Pg))]
pub struct OptionRow {
    pub id: Uuid,
    pub our_ref: String,
    pub our_barcode: String,
    pub name: String,
    pub fabric: String,
    pub category: Option<String>,
    pub supplier_ref: Option<String>,
    pub preferred_supplier_id: Option<Uuid>,
    pub is_archived: bool,
    pub is_sellable: bool,
    pub till_no_stock_required: bool,
    pub exclude_from_commission: bool,
    pub sell_multiple: i32,
    pub min_sell_qty: i32,
    pub stockist_ex_vat: Option<Decimal>,
    pub wholesale_ex_vat: Option<Decimal>,
    pub decorator_ex_vat: Option<Decimal>,
    pub retail_ex_vat: Option<Decimal>,
    #[diesel(embed)]
    pub photos: PhotoRow,
}

/// Every column of a SKU but its ID, business and times, as a tuple of `$make!(column, ..)`.
macro_rules! each_column {
    ($make:ident, $($sku:expr),+) => {(
        ($make!(our_ref, $($sku),+), $make!(our_barcode, $($sku),+), $make!(name, $($sku),+),
         $make!(design, $($sku),+), $make!(fabric, $($sku),+), $make!(supplier_ref, $($sku),+),
         $make!(preferred_supplier_id, $($sku),+), $make!(lead_time_days, $($sku),+),
         $make!(made_to_order_capacity, $($sku),+), $make!(made_to_order_offer_id, $($sku),+),
         $make!(made_to_order_lead_time_min_days, $($sku),+),
         $make!(made_to_order_lead_time_max_days, $($sku),+),
         $make!(made_to_order_expires_at, $($sku),+), $make!(reorder_min, $($sku),+),
         $make!(category, $($sku),+), $make!(category_id, $($sku),+)),
        ($make!(subcategory_id, $($sku),+), $make!(colour_name, $($sku),+),
         $make!(main_material_id, $($sku),+), $make!(sell_multiple, $($sku),+),
         $make!(min_sell_qty, $($sku),+), $make!(order_up_to, $($sku),+),
         $make!(do_not_reorder, $($sku),+), $make!(photo_storage_key, $($sku),+),
         $make!(gallery_photo_keys, $($sku),+), $make!(setting_photo_storage_key, $($sku),+),
         $make!(detail_photo_storage_key, $($sku),+),
         $make!(second_detail_photo_storage_key, $($sku),+), $make!(swatch_hex, $($sku),+),
         $make!(width_cm, $($sku),+), $make!(depth_cm, $($sku),+), $make!(height_cm, $($sku),+)),
        ($make!(diameter_cm, $($sku),+), $make!(notes, $($sku),+), $make!(piece_count, $($sku),+),
         $make!(storefront_catalogue_selected, $($sku),+), $make!(stockist_ex_vat, $($sku),+),
         $make!(wholesale_ex_vat, $($sku),+), $make!(decorator_ex_vat, $($sku),+),
         $make!(retail_ex_vat, $($sku),+), $make!(carton_count, $($sku),+),
         $make!(is_sellable, $($sku),+), $make!(till_no_stock_required, $($sku),+),
         $make!(exclude_from_commission, $($sku),+), $make!(storefront_published, $($sku),+),
         $make!(storefront_hidden, $($sku),+), $make!(is_archived, $($sku),+),
         $make!(archived_at, $($sku),+)),
        $make!(archived_by_id, $($sku),+),
    )};
}

macro_rules! value {
    ($column:ident, $sku:expr) => {
        skus::$column.eq(&$sku.$column)
    };
}

macro_rules! changed {
    ($column:ident, $before:expr, $sku:expr) => {
        ($before.$column != $sku.$column).then(|| skus::$column.eq(&$sku.$column))
    };
}

pub fn insert(conn: &mut PgConnection, sku: &Sku) -> QueryResult<()> {
    diesel::insert_into(skus::table)
        .values((
            skus::id.eq(sku.id),
            each_column!(value, sku),
            skus::created_at.eq(sku.created_at),
            skus::updated_at.eq(sku.updated_at),
        ))
        .execute(conn)
        .map(|_| ())
}

/// Writes the fields that differ from `before`, or nothing, and returns the SKU as stored:
/// amounts have the scale of their column. Sets `updated_at` only when something changed.
pub fn save(conn: &mut PgConnection, before: &Sku, sku: &Sku, now: Timestamp) -> QueryResult<Sku> {
    if before == sku {
        return Ok(before.clone());
    }
    diesel::update(skus::table.find(sku.id))
        .set((each_column!(changed, before, sku), skus::updated_at.eq(now)))
        .returning(SkuRow::as_returning())
        .get_result(conn)
        .map(Sku::from)
}

pub fn delete(conn: &mut PgConnection, id: Uuid) -> QueryResult<()> {
    diesel::delete(skus::table.find(id))
        .execute(conn)
        .map(|_| ())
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

/// `list_all` one page at a time, with the number of SKUs the filter keeps.
pub fn list_page(
    conn: &mut PgConnection,
    team_id: Uuid,
    filter: &SkuFilter,
    limit: i64,
    offset: i64,
) -> QueryResult<(Vec<Sku>, i64)> {
    let total = filtered(team_id, filter).count().get_result(conn)?;
    let rows = filtered(team_id, filter)
        .order((skus::our_ref, skus::id))
        .limit(limit)
        .offset(offset)
        .select(SkuRow::as_select())
        .load(conn)?;
    Ok((rows.into_iter().map(Sku::from).collect(), total))
}

/// The IDs of a page in the order of `list_page`; every SKU for no limit.
pub fn list_ids(
    conn: &mut PgConnection,
    team_id: Uuid,
    filter: &SkuFilter,
    limit: Option<i64>,
    offset: i64,
) -> QueryResult<(Vec<Uuid>, i64)> {
    let total = filtered(team_id, filter).count().get_result(conn)?;
    let mut query = filtered(team_id, filter)
        .order((skus::our_ref, skus::id))
        .select(skus::id);
    if let Some(limit) = limit {
        query = query.limit(limit).offset(offset);
    }
    Ok((query.load(conn)?, total))
}

/// Active SKUs whose label "REF — name" holds `q`.
pub fn list_labels(
    conn: &mut PgConnection,
    team_id: Uuid,
    q: Option<&str>,
    limit: Option<i64>,
) -> QueryResult<Vec<SkuLabel>> {
    let mut query = filtered(team_id, &SkuFilter::default())
        .order((skus::our_ref, skus::id))
        .select(LabelRow::as_select());
    if let Some(q) = q {
        let label = skus::our_ref.concat(" — ").concat(skus::name);
        query = query.filter(label.ilike(format!("%{}%", escape_like(q))));
    }
    if let Some(limit) = limit {
        query = query.limit(limit);
    }
    Ok(query.load(conn)?.into_iter().map(SkuLabel::from).collect())
}

/// For pickers, in the order of `list_all`. The till loads it whole, so it reads only the
/// columns it shows.
pub fn list_options(
    conn: &mut PgConnection,
    team_id: Uuid,
    lifecycle: Lifecycle,
    our_barcode: Option<&str>,
) -> QueryResult<Vec<OptionRow>> {
    let filter = SkuFilter {
        lifecycle,
        ..SkuFilter::default()
    };
    let mut query = filtered(team_id, &filter)
        .order((skus::our_ref, skus::id))
        .select(OptionRow::as_select());
    if let Some(our_barcode) = our_barcode {
        query = query.filter(skus::our_barcode.eq(our_barcode.to_owned()));
    }
    query.load(conn)
}

/// The category names in use, whatever their case in order.
pub fn list_categories(
    conn: &mut PgConnection,
    team_id: Uuid,
    lifecycle: Lifecycle,
) -> QueryResult<Vec<String>> {
    let filter = SkuFilter {
        lifecycle,
        ..SkuFilter::default()
    };
    let names: Vec<Option<String>> = filtered(team_id, &filter)
        .filter(skus::category.is_not_null())
        .select(skus::category)
        .distinct()
        .load(conn)?;
    let names = names.iter().flatten().map(|name| strip(name));
    let names: BTreeSet<&str> = names.filter(|name| !name.is_empty()).collect();
    let mut names: Vec<String> = names.into_iter().map(str::to_owned).collect();
    names.sort_by_cached_key(|name| casefold(name));
    Ok(names)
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

pub fn by_our_ref(
    conn: &mut PgConnection,
    team_id: Uuid,
    our_ref: &str,
) -> QueryResult<Option<Sku>> {
    let found = skus::table
        .filter(skus::team_id.eq(team_id).and(skus::our_ref.eq(our_ref)))
        .select(SkuRow::as_select())
        .first(conn)
        .optional()?;
    Ok(found.map(Sku::from))
}

pub fn by_our_barcode(
    conn: &mut PgConnection,
    team_id: Uuid,
    our_barcode: &str,
) -> QueryResult<Option<Sku>> {
    let found = skus::table
        .filter(skus::team_id.eq(team_id))
        .filter(skus::our_barcode.eq(our_barcode))
        .select(SkuRow::as_select())
        .first(conn)
        .optional()?;
    Ok(found.map(Sku::from))
}

/// The SKU with this design and finish, whatever their capitals: there is at most one.
pub fn by_design_and_finish(
    conn: &mut PgConnection,
    team_id: Uuid,
    design: &str,
    fabric: &str,
) -> QueryResult<Option<Uuid>> {
    skus::table
        .filter(skus::team_id.eq(team_id))
        .filter(lower(skus::design).eq(design.to_lowercase()))
        .filter(lower(skus::fabric).eq(fabric.to_lowercase()))
        .select(skus::id)
        .first(conn)
        .optional()
}

pub fn photos(conn: &mut PgConnection, team_id: Uuid, id: Uuid) -> QueryResult<Option<PhotoKeys>> {
    let found = skus::table
        .find(id)
        .filter(skus::team_id.eq(team_id))
        .select(PhotoRow::as_select())
        .first(conn)
        .optional()?;
    Ok(found.map(PhotoKeys::from))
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

/// The other materials of these SKUs, in display order.
pub fn other_materials(
    conn: &mut PgConnection,
    team_id: Uuid,
    sku_ids: &[Uuid],
) -> QueryResult<HashMap<Uuid, Vec<Uuid>>> {
    let rows: Vec<(Uuid, Uuid)> = sku_materials::table
        .filter(sku_materials::team_id.eq(team_id))
        .filter(sku_materials::sku_id.eq_any(sku_ids))
        .order((sku_materials::sku_id, sku_materials::position))
        .select((sku_materials::sku_id, sku_materials::material_id))
        .load(conn)?;
    let mut found: HashMap<Uuid, Vec<Uuid>> = HashMap::new();
    for (sku_id, material_id) in rows {
        found.entry(sku_id).or_default().push(material_id);
    }
    Ok(found)
}

pub fn replace_other_materials(
    conn: &mut PgConnection,
    team_id: Uuid,
    sku_id: Uuid,
    material_ids: &[Uuid],
    now: Timestamp,
) -> QueryResult<()> {
    let of_sku = sku_materials::table
        .filter(sku_materials::team_id.eq(team_id))
        .filter(sku_materials::sku_id.eq(sku_id));
    diesel::delete(of_sku).execute(conn)?;
    let rows: Vec<_> = (0_i16..)
        .zip(material_ids)
        .map(|(position, material_id)| {
            (
                sku_materials::id.eq(Uuid::new_v4()),
                sku_materials::sku_id.eq(sku_id),
                sku_materials::material_id.eq(material_id),
                sku_materials::position.eq(position),
                sku_materials::created_at.eq(now),
                sku_materials::updated_at.eq(now),
            )
        })
        .collect();
    diesel::insert_into(sku_materials::table)
        .values(rows)
        .execute(conn)
        .map(|_| ())
}
