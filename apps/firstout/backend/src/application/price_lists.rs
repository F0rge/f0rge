//! Price lists and the prices in them.

use rust_decimal::Decimal;
use uuid::Uuid;

use super::suspect_price::average_costs;
use crate::{
    domain::{
        error::{Error, Found, Result},
        price_lists::{ListedPrice, PriceList, PriceListSummary, PricedList, validate_till_policy},
        suspect_price::is_below_average_cost,
    },
    infrastructure::db::{OnIntegrity, Tx, price_lists, skus},
};

fn name_taken() -> Error {
    Error::conflict("A price list with this name already exists")
}

/// `None` lists archived and active ones.
pub fn list(tx: &mut Tx<'_>, archived: Option<bool>) -> Result<Vec<PricedList>> {
    let lists = price_lists::list(tx, archived)?;
    with_prices(tx, lists)
}

pub fn list_options(tx: &mut Tx<'_>) -> Result<Vec<PriceListSummary>> {
    Ok(price_lists::list_summaries(tx)?)
}

/// In no particular order.
pub fn list_by_ids(tx: &mut Tx<'_>, ids: &[Uuid]) -> Result<Vec<PricedList>> {
    let team_id = tx.team_id()?;
    let lists = price_lists::list_by_ids(tx, team_id, ids)?;
    with_prices(tx, lists)
}

pub fn get(tx: &mut Tx<'_>, id: Uuid) -> Result<PricedList> {
    let list = find(tx, id)?;
    with_price(tx, list)
}

pub fn set_archived(tx: &mut Tx<'_>, id: Uuid, is_archived: bool) -> Result<PricedList> {
    let before = price_lists::lock(tx, id)?.found("Price list not found")?;
    let list = PriceList {
        is_archived,
        ..before.clone()
    };
    save(tx, &before, list)?;
    tx.checkpoint()?;
    get(tx, id)
}

pub fn create(tx: &mut Tx<'_>, name: &str, till_require_listed_price: bool) -> Result<PricedList> {
    if price_lists::by_name(tx, name)?.is_some() {
        return Err(name_taken());
    }
    validate_till_policy(name, till_require_listed_price)?;
    let now = tx.now();
    // Python does not catch a name another request took since the check above: a 500.
    let list = price_lists::insert(tx, name, till_require_listed_price, now)?;
    with_price(tx, list)
}

/// `till_require_listed_price` stays as it is when `None`.
pub fn update(
    tx: &mut Tx<'_>,
    id: Uuid,
    name: &str,
    till_require_listed_price: Option<bool>,
) -> Result<PricedList> {
    let before = find(tx, id)?;
    before.require_active()?;
    if price_lists::by_name(tx, name)?.is_some_and(|holder| holder.id != id) {
        return Err(name_taken());
    }
    let required = till_require_listed_price.unwrap_or(before.till_require_listed_price);
    validate_till_policy(name, required)?;
    let list = PriceList {
        name: name.to_owned(),
        till_require_listed_price: required,
        ..before.clone()
    };
    save(tx, &before, list)?;
    tx.checkpoint()?;
    get(tx, id)
}

/// Refused while a customer has the list. Assigning it takes the same lock.
pub fn delete(tx: &mut Tx<'_>, id: Uuid) -> Result<()> {
    price_lists::lock(tx, id)?.found("Price list not found")?;
    if price_lists::has_customers(tx, id)? {
        return Err(Error::conflict(
            "This price list is assigned to customers; archive it instead",
        ));
    }
    Ok(price_lists::delete(tx, id)?)
}

pub fn upsert_item(
    tx: &mut Tx<'_>,
    id: Uuid,
    sku_id: Uuid,
    unit_ex_vat: Decimal,
) -> Result<PricedList> {
    let list = find(tx, id)?;
    list.require_active()?;
    let team_id = tx.team_id()?;
    skus::by_id(tx, team_id, sku_id)?.found("SKU not found")?;
    let now = tx.now();
    match price_lists::item(tx, id, sku_id)? {
        None => price_lists::insert_item(tx, id, sku_id, unit_ex_vat, now)?,
        Some((_, price)) if price == unit_ex_vat => {}
        Some((item_id, _)) => price_lists::set_item_price(tx, item_id, unit_ex_vat, now)?,
    }
    with_price(tx, list)
}

pub fn delete_item(tx: &mut Tx<'_>, id: Uuid, sku_id: Uuid) -> Result<PricedList> {
    let list = find(tx, id)?;
    list.require_active()?;
    let (item_id, _) = price_lists::item(tx, id, sku_id)?.found("Price list item not found")?;
    price_lists::delete_item(tx, item_id)?;
    with_price(tx, list)
}

fn find(tx: &mut Tx<'_>, id: Uuid) -> Result<PriceList> {
    price_lists::by_id(tx, id)?.found("Price list not found")
}

fn save(tx: &mut Tx<'_>, before: &PriceList, list: PriceList) -> Result<PriceList> {
    if list == *before {
        return Ok(list);
    }
    let now = tx.now();
    tx.unit_of_work(|tx| Ok(price_lists::save(tx, before, &list, now)?))
        .on_integrity(name_taken)
}

fn with_prices(tx: &mut Tx<'_>, lists: Vec<PriceList>) -> Result<Vec<PricedList>> {
    if lists.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<Uuid> = lists.iter().map(|list| list.id).collect();
    let mut prices = price_lists::prices_by_list(tx, &ids)?;
    let sku_ids: Vec<Uuid> = prices
        .values()
        .flatten()
        .map(|(sku_id, ..)| *sku_id)
        .collect();
    let costs = average_costs(tx, &sku_ids)?;
    Ok(lists
        .into_iter()
        .map(|list| PricedList {
            items: prices
                .remove(&list.id)
                .unwrap_or_default()
                .into_iter()
                .map(|(sku_id, our_ref, unit_ex_vat)| ListedPrice {
                    below_average_cost: is_below_average_cost(
                        unit_ex_vat,
                        costs.get(&sku_id).copied(),
                    ),
                    sku_id,
                    our_ref,
                    unit_ex_vat,
                })
                .collect(),
            list,
        })
        .collect())
}

fn with_price(tx: &mut Tx<'_>, list: PriceList) -> Result<PricedList> {
    let priced = with_prices(tx, vec![list])?.pop();
    priced.found("Price list not found")
}
