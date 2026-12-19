//! `price_lists` and `price_list_items`.

use std::collections::HashMap;

use diesel::{
    dsl::exists,
    prelude::*,
    sql_query,
    sql_types::{BigInt, Jsonb, Text, Uuid as SqlUuid},
};
use rust_decimal::Decimal;
use serde_json::Value;
use uuid::Uuid;

use super::{
    rows::row,
    schema::{customers, price_list_items, price_lists, skus},
};
use crate::domain::{
    price_lists::{PriceDigest, PriceList, PriceListSummary},
    time::Timestamp,
};

row! {
    struct PriceListRow in price_lists for PriceList {
        id: Uuid,
        name: String,
        is_archived: bool,
        till_require_listed_price: bool,
        created_at: Timestamp,
        updated_at: Timestamp,
    }
}

row! {
    struct SummaryRow in price_lists for PriceListSummary {
        id: Uuid,
        name: String,
        till_require_listed_price: bool,
    }
}

pub fn by_id(conn: &mut PgConnection, id: Uuid) -> QueryResult<Option<PriceList>> {
    let found = price_lists::table
        .find(id)
        .select(PriceListRow::as_select())
        .first(conn)
        .optional()?;
    Ok(found.map(PriceList::from))
}

/// Assigning a list to a customer and deleting it take this lock, so a list in use stays.
pub fn lock(conn: &mut PgConnection, id: Uuid) -> QueryResult<Option<PriceList>> {
    let found = price_lists::table
        .find(id)
        .select(PriceListRow::as_select())
        .for_update()
        .first(conn)
        .optional()?;
    Ok(found.map(PriceList::from))
}

pub fn by_name(conn: &mut PgConnection, name: &str) -> QueryResult<Option<PriceList>> {
    let found = price_lists::table
        .filter(price_lists::name.eq(name))
        .select(PriceListRow::as_select())
        .first(conn)
        .optional()?;
    Ok(found.map(PriceList::from))
}

pub fn list_by_ids(
    conn: &mut PgConnection,
    team_id: Uuid,
    ids: &[Uuid],
) -> QueryResult<Vec<PriceList>> {
    let rows = price_lists::table
        .filter(price_lists::team_id.eq(team_id))
        .filter(price_lists::id.eq_any(ids))
        .select(PriceListRow::as_select())
        .load(conn)?;
    Ok(rows.into_iter().map(PriceList::from).collect())
}

/// `None` lists archived and active ones.
pub fn list(conn: &mut PgConnection, archived: Option<bool>) -> QueryResult<Vec<PriceList>> {
    let mut query = price_lists::table
        .order(price_lists::name)
        .select(PriceListRow::as_select())
        .into_boxed();
    if let Some(archived) = archived {
        query = query.filter(price_lists::is_archived.eq(archived));
    }
    let rows = query.load(conn)?;
    Ok(rows.into_iter().map(PriceList::from).collect())
}

pub fn list_summaries(conn: &mut PgConnection) -> QueryResult<Vec<PriceListSummary>> {
    let rows = price_lists::table
        .filter(price_lists::is_archived.eq(false))
        .order(price_lists::name)
        .select(SummaryRow::as_select())
        .load(conn)?;
    Ok(rows.into_iter().map(PriceListSummary::from).collect())
}

pub fn has_customers(conn: &mut PgConnection, id: Uuid) -> QueryResult<bool> {
    let assigned = customers::table.filter(customers::price_list_id.eq(id));
    diesel::select(exists(assigned)).get_result(conn)
}

/// Columns of `price_list_items`: SKU ID, reference and price.
pub type PriceRow = (Uuid, String, Decimal);

/// Each list's prices. One list can price the whole catalogue.
pub fn prices_by_list(
    conn: &mut PgConnection,
    price_list_ids: &[Uuid],
) -> QueryResult<HashMap<Uuid, Vec<PriceRow>>> {
    let rows: Vec<(Uuid, PriceRow)> = price_list_items::table
        .inner_join(skus::table.on(skus::id.eq(price_list_items::sku_id)))
        .filter(price_list_items::price_list_id.eq_any(price_list_ids))
        .select((
            price_list_items::price_list_id,
            (
                price_list_items::sku_id,
                skus::our_ref,
                price_list_items::unit_ex_vat,
            ),
        ))
        .load(conn)?;
    let mut prices: HashMap<Uuid, Vec<PriceRow>> = HashMap::new();
    for (price_list_id, price) in rows {
        prices.entry(price_list_id).or_default().push(price);
    }
    Ok(prices)
}

/// The prices one list has for these SKUs.
pub fn prices_for_skus(
    conn: &mut PgConnection,
    price_list_id: Uuid,
    sku_ids: &[Uuid],
) -> QueryResult<HashMap<Uuid, Decimal>> {
    let rows: Vec<(Uuid, Decimal)> = price_list_items::table
        .filter(price_list_items::price_list_id.eq(price_list_id))
        .filter(price_list_items::sku_id.eq_any(sku_ids))
        .select((price_list_items::sku_id, price_list_items::unit_ex_vat))
        .load(conn)?;
    Ok(rows.into_iter().collect())
}

pub fn insert(
    conn: &mut PgConnection,
    name: &str,
    till_require_listed_price: bool,
    now: Timestamp,
) -> QueryResult<PriceList> {
    diesel::insert_into(price_lists::table)
        .values((
            price_lists::id.eq(Uuid::new_v4()),
            price_lists::name.eq(name),
            price_lists::is_archived.eq(false),
            price_lists::till_require_listed_price.eq(till_require_listed_price),
            price_lists::created_at.eq(now),
            price_lists::updated_at.eq(now),
        ))
        .returning(PriceListRow::as_returning())
        .get_result(conn)
        .map(PriceList::from)
}

/// Writes the fields that differ from `before`, and no other. Call it only when one differs.
pub fn save(
    conn: &mut PgConnection,
    before: &PriceList,
    list: &PriceList,
    now: Timestamp,
) -> QueryResult<PriceList> {
    diesel::update(price_lists::table.find(list.id))
        .set((
            (before.name != list.name).then(|| price_lists::name.eq(&list.name)),
            (before.is_archived != list.is_archived)
                .then(|| price_lists::is_archived.eq(list.is_archived)),
            (before.till_require_listed_price != list.till_require_listed_price)
                .then(|| price_lists::till_require_listed_price.eq(list.till_require_listed_price)),
            price_lists::updated_at.eq(now),
        ))
        .returning(PriceListRow::as_returning())
        .get_result(conn)
        .map(PriceList::from)
}

/// Its prices go with it.
pub fn delete(conn: &mut PgConnection, id: Uuid) -> QueryResult<()> {
    diesel::delete(price_lists::table.find(id)).execute(conn)?;
    Ok(())
}

/// The ID of a SKU's entry in a list and its price.
pub fn item(
    conn: &mut PgConnection,
    price_list_id: Uuid,
    sku_id: Uuid,
) -> QueryResult<Option<(Uuid, Decimal)>> {
    price_list_items::table
        .filter(price_list_items::price_list_id.eq(price_list_id))
        .filter(price_list_items::sku_id.eq(sku_id))
        .select((price_list_items::id, price_list_items::unit_ex_vat))
        .first(conn)
        .optional()
}

pub fn insert_item(
    conn: &mut PgConnection,
    price_list_id: Uuid,
    sku_id: Uuid,
    unit_ex_vat: Decimal,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::insert_into(price_list_items::table)
        .values((
            price_list_items::id.eq(Uuid::new_v4()),
            price_list_items::price_list_id.eq(price_list_id),
            price_list_items::sku_id.eq(sku_id),
            price_list_items::unit_ex_vat.eq(unit_ex_vat),
            price_list_items::created_at.eq(now),
            price_list_items::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}

pub fn set_item_price(
    conn: &mut PgConnection,
    item_id: Uuid,
    unit_ex_vat: Decimal,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(price_list_items::table.find(item_id))
        .set((
            price_list_items::unit_ex_vat.eq(unit_ex_vat),
            price_list_items::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}

pub fn delete_item(conn: &mut PgConnection, item_id: Uuid) -> QueryResult<()> {
    diesel::delete(price_list_items::table.find(item_id)).execute(conn)?;
    Ok(())
}

#[derive(QueryableByName)]
struct DigestRow {
    #[diesel(sql_type = SqlUuid)]
    id: Uuid,
    #[diesel(sql_type = BigInt)]
    item_count: i64,
    #[diesel(sql_type = Text)]
    revision: String,
}

/// The number of prices and a SHA-256 per list, without loading the prices.
///
/// `headers` is a JSON array of `{"id", "prefix", "suffix"}`: the list's sorted JSON split
/// where its prices belong. The hash is the one Python gave the whole response, so each price
/// is written as `json.dumps(ensure_ascii=True)` does.
pub fn workspace_price_digests(
    conn: &mut PgConnection,
    team_id: Uuid,
    headers: &Value,
) -> QueryResult<Vec<PriceDigest>> {
    let rows: Vec<DigestRow> = sql_query(include_str!("workspace_price_digests.sql"))
        .bind::<Jsonb, _>(headers)
        .bind::<SqlUuid, _>(team_id)
        .load(conn)?;
    let digest = |row: DigestRow| PriceDigest {
        id: row.id,
        item_count: row.item_count,
        revision: row.revision,
    };
    Ok(rows.into_iter().map(digest).collect())
}
