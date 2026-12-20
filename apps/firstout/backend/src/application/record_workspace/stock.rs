use std::collections::{BTreeSet, HashMap, HashSet};

use rust_decimal::Decimal;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    application::stock_availability,
    domain::{
        error::Result, quantity::quantity_text, record_workspace::Fields, time::UtcTimestamp,
    },
    infrastructure::db::{Tx, location_stock, reorder, sku_stock_figures},
};

type Quantities = HashMap<Uuid, Decimal>;
type Locations = location_stock::PerSku<(Uuid, String, Decimal)>;

/// All-candidate figures are loaded only for the columns used by a filter or sort. Reuse
/// those on the response page and fill the remaining columns only for that page.
#[derive(Default)]
pub(super) struct Figures {
    locations: Option<Locations>,
    on_hand: Option<Quantities>,
    held: Option<Quantities>,
    on_order: Option<Quantities>,
    available: Option<Quantities>,
    below: Option<HashSet<Uuid>>,
}

impl Figures {
    pub fn fill_index(
        &mut self,
        tx: &mut Tx<'_>,
        index: &mut [(Uuid, Fields)],
        fields: &BTreeSet<&str>,
        catalogue: bool,
    ) -> Result<()> {
        if index.is_empty() {
            return Ok(());
        }
        let team = tx.team_id()?;
        let ids = || index.iter().map(|(id, _)| *id).collect::<Vec<_>>();
        let has = |field| fields.contains(field);
        if has("stocked_at") || (has("on_hand") && !catalogue) {
            self.locations = Some(location_stock::on_hand_locations(tx, team, None)?);
        } else if has("on_hand") {
            self.on_hand = Some(location_stock::catalogue_on_hand(tx, team, None)?);
        }
        if has("on_order") {
            self.on_order = Some(sku_stock_figures::on_order(tx, team, None)?);
        }
        if has("held") {
            self.held = Some(sku_stock_figures::held(tx, team, None)?);
        }
        if has("available") {
            self.available = Some(available(tx, &ids())?);
        }
        if has("below_reorder_min") {
            self.below = Some(reorder::below_reorder_min_sku_ids(tx, team, None)?);
        }
        for (id, row) in index {
            for (field, map) in [
                ("held", &self.held),
                ("on_order", &self.on_order),
                ("available", &self.available),
            ] {
                if let Some(map) = map {
                    row.insert(field.into(), quantity(map, *id));
                }
            }
            if let Some(locations) = &self.locations {
                let locations = places(locations, *id);
                row.insert("on_hand".into(), quantity_text(total(locations)).into());
                row.insert(
                    "stocked_at".into(),
                    json!(
                        locations
                            .iter()
                            .map(|(_, name, _)| name)
                            .collect::<Vec<_>>()
                    ),
                );
            } else if let Some(on_hand) = &self.on_hand {
                row.insert("on_hand".into(), quantity(on_hand, *id));
            }
            if let Some(below) = &self.below {
                row.insert("below_reorder_min".into(), below.contains(id).into());
            }
        }
        Ok(())
    }

    pub fn add_page(
        self,
        tx: &mut Tx<'_>,
        ids: &[Uuid],
        page: &mut [Fields],
        catalogue: bool,
    ) -> Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let team = tx.team_id()?;
        if catalogue {
            let on_hand = match (self.on_hand, self.locations) {
                (Some(on_hand), _) => on_hand,
                (_, Some(locations)) => locations
                    .into_iter()
                    .map(|(id, locations)| (id, total(&locations)))
                    .collect(),
                _ => location_stock::catalogue_on_hand(tx, team, Some(ids))?,
            };
            for (&id, row) in ids.iter().zip(page) {
                row.retain(|name, _| {
                    [
                        "id",
                        "name",
                        "our_ref",
                        "category",
                        "subcategory",
                        "preferred_supplier_name",
                        "is_kit",
                        "retail_inc_vat",
                        "photo_version",
                    ]
                    .contains(&name.as_str())
                });
                row.insert("on_hand".into(), quantity(&on_hand, id));
            }
            return Ok(());
        }
        let locations = match self.locations {
            Some(found) => found,
            None => location_stock::on_hand_locations(tx, team, Some(ids))?,
        };
        let held = match self.held {
            Some(found) => found,
            None => sku_stock_figures::held(tx, team, Some(ids))?,
        };
        let on_order = match self.on_order {
            Some(found) => found,
            None => sku_stock_figures::on_order(tx, team, Some(ids))?,
        };
        let available = match self.available {
            Some(found) => found,
            None => available(tx, ids)?,
        };
        let below = match self.below {
            Some(found) => found,
            None => reorder::below_reorder_min_sku_ids(tx, team, Some(ids))?,
        };
        for (&id, row) in ids.iter().zip(page) {
            let locations = places(&locations, id);
            row.insert("on_hand".into(), quantity_text(total(locations)).into());
            row.insert("held".into(), quantity(&held, id));
            row.insert("on_order".into(), quantity(&on_order, id));
            row.insert("available".into(), quantity(&available, id));
            row.insert("below_reorder_min".into(), below.contains(&id).into());
            let locations = locations.iter().map(|(id, name, on_hand)| {
                json!({"location_id": id, "location_name": name, "on_hand": quantity_text(*on_hand)})
            }).collect::<Vec<_>>();
            row.insert("stock_locations".into(), json!(locations));
        }
        Ok(())
    }
}

fn available(tx: &mut Tx<'_>, ids: &[Uuid]) -> Result<Quantities> {
    let now = UtcTimestamp(tx.now().and_utc());
    let mut figures = stock_availability::company_available(tx, ids, now, None)?;
    figures
        .values_mut()
        .for_each(|qty| *qty = (*qty).max(Decimal::ZERO));
    Ok(figures)
}

fn quantity(values: &Quantities, id: Uuid) -> Value {
    quantity_text(values.get(&id).copied().unwrap_or_default()).into()
}

fn places(locations: &Locations, id: Uuid) -> &[(Uuid, String, Decimal)] {
    locations.get(&id).map_or(&[], Vec::as_slice)
}

fn total(locations: &[(Uuid, String, Decimal)]) -> Decimal {
    locations.iter().map(|(_, _, amount)| amount).sum()
}
