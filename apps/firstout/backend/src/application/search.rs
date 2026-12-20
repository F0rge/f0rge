use rust_decimal::Decimal;

use super::{Tx, stock_availability, team_settings};
use crate::{
    domain::{
        error::{Error, Result},
        quantity::Quantity,
        search::{SearchResponse, SkuSearchHit},
        skus::{Lifecycle, SkuFilter},
        text::strip,
        time::UtcTimestamp,
        vat::ex_to_inc,
    },
    infrastructure::db::{search as queries, sku_bom, skus},
};

pub fn search(tx: &mut Tx<'_>, query: &str) -> Result<SearchResponse> {
    let q = strip(query);
    if q.is_empty() {
        return Err(Error::validation("Search query is required"));
    }
    let team = tx.team_id()?;
    let filter = SkuFilter {
        q: Some(q.into()),
        lifecycle: Lifecycle::Active,
        ..Default::default()
    };
    let rows = queries::skus(tx, team, &filter)?;
    let mut found = Vec::with_capacity(rows.len());
    if !rows.is_empty() {
        let ids: Vec<_> = rows.iter().map(|sku| sku.id).collect();
        let now = UtcTimestamp(tx.ports().clock.now());
        let available = stock_availability::company_available(tx, &ids, now, None)?;
        let kits = sku_bom::kits(tx, team, Some(&ids))?;
        let vat = team_settings::current_vat_rate(tx)?;
        found.extend(rows.into_iter().map(|sku| {
            let photos = sku.photos();
            SkuSearchHit {
                id: sku.id,
                our_ref: sku.our_ref,
                our_barcode: sku.our_barcode,
                name: sku.name,
                category: sku.category,
                has_photo: sku.gallery_photo_keys.is_some_and(|keys| !keys.is_empty())
                    || sku.photo_storage_key.is_some_and(|key| !key.is_empty()),
                photo_version: photos.version(),
                retail_inc_vat: sku.retail_ex_vat.map(|ex| ex_to_inc(ex, vat)),
                available: Quantity(
                    available
                        .get(&sku.id)
                        .copied()
                        .unwrap_or_default()
                        .max(Decimal::ZERO),
                ),
                is_kit: kits.contains(&sku.id),
                sell_multiple: sku.sell_multiple,
                min_sell_qty: sku.min_sell_qty,
            }
        }));
    }
    let pattern = format!("%{}%", skus::escape_like(q));
    Ok(SearchResponse {
        q: q.into(),
        skus: found,
        purchase_orders: queries::purchase_orders(tx, team, &pattern)?,
        invoices: queries::invoices(tx, team, &pattern)?,
    })
}
