//! A SKU's supplier prices: read with costs hidden where they must be, replaced all at once.

use std::collections::{HashMap, HashSet};

use uuid::Uuid;

use super::skus;
use crate::{
    domain::{
        error::{Error, Result},
        permissions::STOCK_COST_VIEW,
        python_text::casefold,
        sku_supplier_prices::{SkuSupplierPriceResponse, SupplierPrice, SupplierPriceWrite},
        skus::Sku,
    },
    infrastructure::db::{Tx, sku_supplier_prices, suppliers},
};

pub fn list(tx: &mut Tx<'_>, sku_id: Uuid) -> Result<Vec<SkuSupplierPriceResponse>> {
    let sku = skus::find(tx, sku_id)?;
    for_sku(tx, &sku)
}

/// The preferred supplier first, then by name. Prices need `stock.cost.view`.
pub fn for_sku(tx: &mut Tx<'_>, sku: &Sku) -> Result<Vec<SkuSupplierPriceResponse>> {
    let shows_cost = tx.may(STOCK_COST_VIEW);
    let team_id = tx.team_id()?;
    let rows = sku_supplier_prices::list_for_sku(tx, team_id, sku.id)?;
    let mut rows: Vec<SkuSupplierPriceResponse> = rows
        .into_iter()
        .map(
            |(price, supplier_name, supplier_is_archived)| SkuSupplierPriceResponse {
                id: price.id,
                supplier_id: price.supplier_id,
                supplier_name,
                supplier_is_archived,
                is_preferred: sku.preferred_supplier_id == Some(price.supplier_id),
                supplier_sku: price.supplier_sku,
                latest_price: price.latest_price.filter(|_| shows_cost),
                fixed_price: price.fixed_price.filter(|_| shows_cost),
                min_order_qty: price.min_order_qty,
                pack_multiple: price.pack_multiple,
                updated_at: price.updated_at,
            },
        )
        .collect();
    rows.sort_by_cached_key(|row| (!row.is_preferred, casefold(&row.supplier_name)));
    Ok(rows)
}

/// Makes the rows of a SKU exactly `sent`. Who may not see costs keeps the prices as stored:
/// sending one, or leaving out a row that has one, is refused.
pub fn replace(
    tx: &mut Tx<'_>,
    sku_id: Uuid,
    sent: &[SupplierPriceWrite],
) -> Result<Vec<SkuSupplierPriceResponse>> {
    let sku = skus::lock_one(tx, sku_id)?;
    if sku.is_archived {
        return Err(Error::conflict("Restore the SKU before editing it"));
    }
    let shows_cost = tx.may(STOCK_COST_VIEW);
    let team_id = tx.team_id()?;
    let ids: Vec<Uuid> = sent.iter().map(|row| row.supplier_id).collect();
    let distinct: HashSet<&Uuid> = ids.iter().collect();
    let suppliers = suppliers::list_by_ids(tx, team_id, &ids)?;
    let stored: HashMap<Uuid, SupplierPrice> =
        sku_supplier_prices::list_for_sku(tx, team_id, sku_id)?
            .into_iter()
            .map(|(price, _, _)| (price.supplier_id, price))
            .collect();

    let mut errors = Vec::new();
    if distinct.len() != ids.len() {
        let message = "A supplier is listed more than once";
        errors.push(("rows".to_owned(), message.to_owned()));
    }
    for (index, id) in ids.iter().enumerate() {
        let refusal = match suppliers.iter().find(|supplier| supplier.id == *id) {
            None => "Supplier not found".to_owned(),
            Some(supplier) if supplier.is_archived && !stored.contains_key(id) => {
                format!("Supplier '{}' is archived", supplier.name)
            }
            Some(_) => continue,
        };
        errors.push((format!("rows.{index}.supplier_id"), refusal));
    }
    if !errors.is_empty() {
        let errors = errors
            .iter()
            .map(|(field, text)| (&field[..], text.clone()));
        return Err(Error::fields(errors));
    }
    let removed: Vec<&SupplierPrice> = stored
        .values()
        .filter(|price| !distinct.contains(&price.supplier_id))
        .collect();
    let sends_price =
        |row: &SupplierPriceWrite| row.latest_price.is_some() || row.fixed_price.is_some();
    let has_price =
        |price: &&SupplierPrice| price.latest_price.is_some() || price.fixed_price.is_some();
    if !shows_cost && (sent.iter().any(sends_price) || removed.iter().any(has_price)) {
        return Err(Error::forbidden(
            "Changing supplier prices needs stock.cost.view",
        ));
    }

    let removed: Vec<Uuid> = removed.iter().map(|price| price.id).collect();
    sku_supplier_prices::delete(tx, &removed)?;
    for row in sent {
        let now = tx.now();
        let before = stored.get(&row.supplier_id);
        let price = SupplierPrice {
            id: before.map_or_else(Uuid::new_v4, |before| before.id),
            sku_id,
            supplier_id: row.supplier_id,
            supplier_sku: row.supplier_sku.clone(),
            latest_price: match before {
                Some(before) if !shows_cost => before.latest_price,
                _ => row.latest_price,
            },
            fixed_price: match before {
                Some(before) if !shows_cost => before.fixed_price,
                _ => row.fixed_price,
            },
            min_order_qty: row.min_order_qty,
            pack_multiple: row.pack_multiple,
            updated_at: before.map_or(now, |before| before.updated_at),
        };
        match before {
            Some(before) => sku_supplier_prices::save(tx, before, &price, now)?,
            None => sku_supplier_prices::insert(tx, &price)?,
        }
    }
    let mut rows = for_sku(tx, &sku)?;
    if shows_cost {
        // Python still holds the rows that were there before and the last one sent, and answers
        // with their prices as they were typed: 12.5. The others it reads again: 12.5000.
        let last = sent.last().map(|row| row.supplier_id);
        for row in &mut rows {
            let is_held = stored.contains_key(&row.supplier_id) || last == Some(row.supplier_id);
            let typed = sent.iter().find(|sent| sent.supplier_id == row.supplier_id);
            if let Some(typed) = typed.filter(|_| is_held) {
                row.latest_price = typed.latest_price;
                row.fixed_price = typed.fixed_price;
            }
        }
    }
    Ok(rows)
}

/// Save the supplier's observed code and quoted price from document intake. The caller has
/// already authorised catalogue mutation. Blank codes and missing amounts keep stored values.
pub(super) fn record_intake_price(
    tx: &mut Tx<'_>,
    sku_id: Uuid,
    supplier_id: Uuid,
    code: Option<String>,
    amount: Option<rust_decimal::Decimal>,
) -> Result<Uuid> {
    let now = tx.now();
    let before = sku_supplier_prices::for_supplier(tx, sku_id, supplier_id)?;
    if let Some(before) = before {
        let price = SupplierPrice {
            supplier_sku: code.or_else(|| before.supplier_sku.clone()),
            latest_price: amount.or(before.latest_price),
            ..before.clone()
        };
        sku_supplier_prices::save(tx, &before, &price, now)?;
        return Ok(before.id);
    }
    let id = Uuid::new_v4();
    sku_supplier_prices::insert(
        tx,
        &SupplierPrice {
            id,
            sku_id,
            supplier_id,
            supplier_sku: code,
            latest_price: amount,
            fixed_price: None,
            min_order_qty: None,
            pack_multiple: None,
            updated_at: now,
        },
    )?;
    Ok(id)
}
