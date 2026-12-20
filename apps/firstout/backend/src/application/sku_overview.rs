//! One SKU with its stock, orders, prices, kits and cost history.

use std::collections::HashMap;

use rust_decimal::Decimal;
use uuid::Uuid;

use super::{inventory, sku_supplier_prices, skus, stock_availability::company_available};
use crate::{
    domain::{
        error::Result,
        location_stock::{priced_stock_total, sku_average_cost_text},
        permissions::STOCK_COST_VIEW,
        quantity::Quantity,
        sku_overview::{SkuNextArrival, SkuOverviewResponse, SkuOverviewStock},
        skus::Sku,
        time::UtcTimestamp,
    },
    infrastructure::db::{
        Tx, cost_audit,
        location_bins::{self, StockedBin},
        location_stock, sku_bom, sku_stock_figures,
    },
};

const ACTIVITY_LIMIT: i64 = 15;

pub fn get(tx: &mut Tx<'_>, sku_id: Uuid) -> Result<SkuOverviewResponse> {
    let sku = skus::find(tx, sku_id)?;
    let shows_cost = tx.may(STOCK_COST_VIEW);
    let team_id = tx.team_id()?;
    let response = skus::get(tx, sku_id)?;
    Ok(SkuOverviewResponse {
        stock: stock(tx, &sku)?,
        supplier_prices: sku_supplier_prices::for_sku(tx, &sku)?,
        is_kit: response.is_kit,
        used_in_kits: sku_bom::used_in(tx, team_id, sku_id)?,
        activity: cost_audit::latest_for_sku(tx, team_id, sku_id, ACTIVITY_LIMIT)?
            .into_iter()
            .map(|mut entry| {
                entry.old_cost_zar = entry.old_cost_zar.filter(|_| shows_cost);
                entry.new_cost_zar = entry.new_cost_zar.filter(|_| shows_cost);
                entry
            })
            .collect(),
        sku: response,
    })
}

fn stock(tx: &mut Tx<'_>, sku: &Sku) -> Result<SkuOverviewStock> {
    let shows_cost = tx.may(STOCK_COST_VIEW);
    let team_id = tx.team_id()?;
    let ids = [sku.id];
    let mut places = location_stock::list_by_sku(tx, sku.id)?;
    places.sort_by(|a, b| a.location_name.cmp(&b.location_name));
    let mut bins: HashMap<Uuid, Vec<StockedBin>> = HashMap::new();
    for bin in location_bins::list_stocked(tx, &ids)? {
        bins.entry(bin.location_id).or_default().push(bin);
    }
    let held_documents = sku_stock_figures::held_documents(tx, team_id, Some(&ids))?
        .remove(&sku.id)
        .unwrap_or_default();
    let now = UtcTimestamp(tx.now().and_utc());
    let available = company_available(tx, &ids, now, None)?;
    let available = available.get(&sku.id).copied().unwrap_or_default();
    let on_order = sku_stock_figures::on_order(tx, team_id, Some(&ids))?;
    let arriving = sku_stock_figures::arriving_orders(tx, team_id, sku.id)?;
    let unit_cost_zar = if shows_cost {
        let (quantity, value) = priced_stock_total(
            places
                .iter()
                .map(|place| (place.stock.on_hand, place.stock.unit_cost_zar)),
        );
        sku_average_cost_text(value, quantity)
    } else {
        None
    };
    Ok(SkuOverviewStock {
        on_hand: Quantity(places.iter().map(|place| place.stock.on_hand).sum()),
        held: Quantity(held_documents.iter().map(|document| document.qty.0).sum()),
        held_documents,
        available: Quantity(available.max(Decimal::ZERO)),
        on_order: Quantity(on_order.get(&sku.id).copied().unwrap_or_default()),
        next_arrival: arriving
            .into_iter()
            .next()
            .map(|order| SkuNextArrival::new(order, sku.lead_time_days)),
        unit_cost_zar,
        locations: places
            .into_iter()
            .map(|place| {
                let bins = bins.remove(&place.stock.location_id);
                inventory::location(place, bins.unwrap_or_default(), shows_cost)
            })
            .collect(),
    })
}
