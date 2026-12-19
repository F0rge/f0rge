//! The stock lists. Every SKU on order or on hand, with its locations and bins.

use std::collections::{HashMap, HashSet};

use rust_decimal::Decimal;
use uuid::Uuid;

use crate::{
    domain::{
        error::Result,
        inventory::{
            BinOnHandResponse, InventoryLevel, InventoryLevelLocation, InventorySkuResponse,
            LocationStockResponse,
        },
        location_stock::{StockAtLocation, sku_level_unit_cost},
        permissions::STOCK_COST_VIEW,
        quantity::Quantity,
    },
    infrastructure::db::{
        Tx,
        location_bins::{self, StockedBin},
        location_stock, skus,
    },
};

pub fn list(tx: &mut Tx<'_>) -> Result<Vec<InventorySkuResponse>> {
    let shows_cost = tx.may(STOCK_COST_VIEW);
    let on_order: HashMap<Uuid, Decimal> = location_stock::list_on_order(tx)?
        .into_iter()
        .map(|row| (row.sku_id, row.on_order))
        .collect();
    let mut stock: HashMap<Uuid, Vec<StockAtLocation>> = HashMap::new();
    for row in location_stock::list_with_on_hand(tx)? {
        stock.entry(row.stock.sku_id).or_default().push(row);
    }
    let sku_ids: HashSet<Uuid> = on_order.keys().chain(stock.keys()).copied().collect();
    let sku_ids = Vec::from_iter(sku_ids);
    if sku_ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut bins: HashMap<(Uuid, Uuid), Vec<StockedBin>> = HashMap::new();
    for bin in location_bins::list_stocked(tx, &sku_ids)? {
        let place = (bin.sku_id, bin.location_id);
        bins.entry(place).or_default().push(bin);
    }

    let team_id = tx.team_id()?;
    let mut skus = skus::list_by_ids(tx, team_id, &sku_ids)?;
    skus.sort_by(|a, b| (&a.our_ref, a.id).cmp(&(&b.our_ref, b.id)));
    let rows = skus.into_iter().map(|sku| {
        let mut places = stock.remove(&sku.id).unwrap_or_default();
        places.sort_by(|a, b| a.location_name.cmp(&b.location_name));
        let on_hand: Decimal = places.iter().map(|place| place.stock.on_hand).sum();
        let costs = places
            .iter()
            .map(|place| (place.stock.on_hand, place.stock.unit_cost_zar));
        InventorySkuResponse {
            is_archived: sku.is_archived,
            sku_id: sku.id,
            on_order: Quantity(on_order.get(&sku.id).copied().unwrap_or_default()),
            on_hand: Quantity(on_hand),
            sellable: !sku.is_archived && sku.is_sellable && on_hand > Decimal::ZERO,
            unit_cost_zar: sku_level_unit_cost(costs).filter(|_| shows_cost),
            our_ref: sku.our_ref,
            name: sku.name,
            locations: places
                .into_iter()
                .map(|place| {
                    let held = bins.remove(&(sku.id, place.stock.location_id));
                    location(place, held.unwrap_or_default(), shows_cost)
                })
                .collect(),
        }
    });
    Ok(rows.collect())
}

/// One location of a SKU with its bins by code. Costs only when `shows_cost`.
pub(super) fn location(
    place: StockAtLocation,
    mut bins: Vec<StockedBin>,
    shows_cost: bool,
) -> LocationStockResponse {
    bins.sort_by(|a, b| a.code.cmp(&b.code));
    LocationStockResponse {
        location_id: place.stock.location_id,
        location_name: place.location_name,
        on_hand: Quantity(place.stock.on_hand),
        unit_cost_zar: place.stock.unit_cost_zar.filter(|_| shows_cost),
        bins: bins
            .into_iter()
            .map(|bin| BinOnHandResponse {
                bin_id: bin.bin_id,
                code: bin.code,
                on_hand: Quantity(bin.on_hand),
            })
            .collect(),
    }
}

/// Where SKUs are on hand, without bins or units on order; every SKU for `None`.
pub fn list_levels(tx: &mut Tx<'_>, sku_id: Option<Uuid>) -> Result<Vec<InventoryLevel>> {
    let shows_cost = tx.may(STOCK_COST_VIEW);
    let team_id = tx.team_id()?;
    let rows = location_stock::list_levels(tx, team_id, sku_id)?;
    let levels = rows.chunk_by(|a, b| a.sku_id == b.sku_id).map(|places| {
        let costs = places.iter().map(|row| (row.on_hand, row.unit_cost_zar));
        InventoryLevel {
            sku_id: places[0].sku_id,
            on_hand: Quantity(places.iter().map(|row| row.on_hand).sum()),
            unit_cost_zar: sku_level_unit_cost(costs).filter(|_| shows_cost),
            locations: places
                .iter()
                .map(|row| InventoryLevelLocation {
                    location_id: row.location_id,
                    location_name: row.location_name.clone(),
                    on_hand: Quantity(row.on_hand),
                    unit_cost_zar: row.unit_cost_zar.filter(|_| shows_cost),
                })
                .collect(),
        }
    });
    Ok(levels.collect())
}

/// The average unit cost of each SKU asked for: `None` when unknown, not in stock, or when
/// the caller may not see costs.
pub fn unit_costs(tx: &mut Tx<'_>, sku_ids: &[Uuid]) -> Result<HashMap<Uuid, Option<Decimal>>> {
    let mut pairs = if tx.may(STOCK_COST_VIEW) {
        location_stock::on_hand_cost_pairs(tx, sku_ids)?
    } else {
        HashMap::new()
    };
    Ok(sku_ids
        .iter()
        .map(|id| (*id, pairs.remove(id).and_then(sku_level_unit_cost)))
        .collect())
}
