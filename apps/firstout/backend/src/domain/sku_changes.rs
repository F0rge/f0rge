//! Creating and editing a SKU: which values fit together and what follows from them.
//!
//! In every change the outer `None` leaves a field alone and `Some(None)` clears it.

use std::collections::{BTreeSet, HashMap};

use chrono::NaiveDate;
use rust_decimal::Decimal;
use uuid::Uuid;

use super::{
    catalogue_lists::{Material, SkuCategory},
    error::{Error, Result},
    money::cents,
    sku_classification::{FABRIC_PLACEHOLDER, finish_label, unknown_category_message},
    skus::Sku,
    text::strip,
    time::{Timestamp, UtcTimestamp},
    vat::{inc_to_ex, retail_inc_to_ex, validate_non_negative_price},
};

const BARCODE_MAX_LENGTH: usize = 64;

/// The barcode of a SKU saved without one: `csv:<our_ref>`, then `csv:<our_ref>-2` and so on
/// while it is taken. At most 64 characters. The catalogue CSV import uses the same.
pub fn csv_style_barcode(our_ref: &str, attempt: u32) -> String {
    let suffix = if attempt <= 1 {
        String::new()
    } else {
        format!("-{attempt}")
    };
    let base = format!("csv:{}", strip(our_ref));
    let kept = base.chars().take(BARCODE_MAX_LENGTH - suffix.len());
    kept.chain(suffix.chars()).collect()
}

/// Category, materials, finish, design, selling and reorder rules: judged together, because
/// each can be refused for what another one says.
#[derive(Debug, Clone, Default)]
pub struct CatalogueChange {
    /// Deprecated: the name of an existing top-level category. Send `category_id`.
    pub category: Option<Option<String>>,
    pub category_id: Option<Option<Uuid>>,
    pub subcategory_id: Option<Option<Uuid>>,
    pub colour_name: Option<Option<String>>,
    pub main_material_id: Option<Option<Uuid>>,
    /// In display order.
    pub other_material_ids: Option<Vec<Uuid>>,
    /// Deprecated: the finish follows from colour and main material. Used while the SKU has
    /// neither.
    pub fabric: Option<Option<String>>,
    pub design: Option<Option<String>>,
    pub sell_multiple: Option<Option<i32>>,
    /// `Some(None)` is the smallest that fits the multiple, like leaving it out.
    pub min_sell_qty: Option<Option<i32>>,
    pub reorder_min: Option<Option<i32>>,
    pub order_up_to: Option<Option<i32>>,
    pub do_not_reorder: Option<Option<bool>>,
}

/// The list entries a `CatalogueChange` and the SKU name.
#[derive(Debug, Default)]
pub struct CatalogueLists {
    /// The category `category_name` gave.
    pub named: Option<SkuCategory>,
    pub categories: HashMap<Uuid, SkuCategory>,
    pub materials: HashMap<Uuid, Material>,
}

impl CatalogueChange {
    /// The category to look up by name.
    pub fn category_name(&self) -> Option<&str> {
        let name = strip(self.category.as_ref()?.as_deref()?);
        (!name.is_empty()).then_some(name)
    }

    /// Checks everything, then writes the fields of `sku`. `current_others` are its other
    /// materials as stored. Returns the other materials to store when they change.
    ///
    /// A new SKU (`is_new`) starts blank, so its finish label is always made.
    pub fn apply(
        &self,
        sku: &mut Sku,
        current_others: &[Uuid],
        lists: &CatalogueLists,
        is_new: bool,
    ) -> Result<Option<Vec<Uuid>>> {
        let mut errors = Vec::new();
        let (category, category_id, subcategory_id) = self.categories(sku, lists, &mut errors);
        let others = self.other_material_ids.as_deref();
        let others = others.unwrap_or(current_others);
        let main_material_id = self.main_material_id.unwrap_or(sku.main_material_id);
        self.check_materials(
            (sku.main_material_id, current_others),
            (main_material_id, others),
            lists,
            &mut errors,
        );
        let material = main_material_id.and_then(|id| lists.materials.get(&id));
        let fabric = self.finish(sku, material, is_new);
        if fabric.chars().count() > 255 {
            errors.push((
                "colour_name",
                "Colour and material together are too long".into(),
            ));
        }
        let (sell_multiple, min_sell_qty) = self.selling_rule(sku, &mut errors);
        let reorder_min = self.reorder_min.unwrap_or(sku.reorder_min);
        let order_up_to = self.order_up_to.unwrap_or(sku.order_up_to);
        if let (Some(least), Some(most)) = (reorder_min, order_up_to)
            && most < least
        {
            let field = if self.order_up_to.is_some() {
                "order_up_to"
            } else {
                "reorder_min"
            };
            errors.push((
                field,
                format!("Order up to ({most}) must be at least the reorder minimum ({least})"),
            ));
        }
        if !errors.is_empty() {
            return Err(Error::fields(errors));
        }

        sku.category_id = category_id;
        sku.subcategory_id = subcategory_id;
        if let Some(category) = category {
            sku.category = Some(category.name.clone());
        } else if self.category.is_some() || self.category_id.is_some() {
            sku.category = None;
        }
        if let Some(colour_name) = &self.colour_name {
            sku.colour_name.clone_from(colour_name);
        }
        sku.main_material_id = main_material_id;
        if let Some(Some(design)) = &self.design {
            sku.design.clone_from(design);
        }
        sku.fabric = fabric;
        sku.sell_multiple = sell_multiple;
        sku.min_sell_qty = min_sell_qty;
        sku.reorder_min = reorder_min;
        sku.order_up_to = order_up_to;
        if let Some(Some(do_not_reorder)) = self.do_not_reorder {
            sku.do_not_reorder = do_not_reorder;
        }
        Ok((others != current_others).then(|| others.to_vec()))
    }

    /// The category, and the IDs of category and sub-category to store.
    fn categories<'a>(
        &self,
        sku: &Sku,
        lists: &'a CatalogueLists,
        errors: &mut Vec<(&'static str, String)>,
    ) -> (Option<&'a SkuCategory>, Option<Uuid>, Option<Uuid>) {
        let mut target = self.category_id.unwrap_or(sku.category_id);
        if self.category.is_some() {
            let named = lists.named.as_ref().map(|category| category.id);
            if let Some(name) = self.category_name().filter(|_| named.is_none()) {
                errors.push(("category", unknown_category_message(name)));
            }
            if self.category_id.is_some_and(|id| id != named) {
                let message = "category and category_id name different categories";
                errors.push(("category", message.into()));
            }
            target = named;
        }
        let field = if self.category_id.is_some() {
            "category_id"
        } else {
            "category"
        };
        let mut category = target.and_then(|id| lists.categories.get(&id));
        match category {
            None if target.is_some() => errors.push((field, "Category not found".into())),
            Some(row) if row.parent_id.is_some() => {
                let name = &row.name;
                let message = format!("'{name}' is a sub-category; choose a category");
                errors.push((field, message));
                category = None;
            }
            Some(row) if row.is_archived && target != sku.category_id => {
                errors.push((field, format!("Category '{}' is archived", row.name)));
            }
            _ => {}
        }

        let mut target_sub = self.subcategory_id.unwrap_or(sku.subcategory_id);
        let sub = target_sub.and_then(|id| lists.categories.get(&id));
        let fits = sub.is_some_and(|row| row.parent_id == target);
        if self.subcategory_id.is_none() {
            // Changing the category clears a sub-category that no longer fits.
            target_sub = target_sub.filter(|_| fits);
        } else if target_sub.is_some() {
            let refusal = match sub {
                _ if target.is_none() => Some("Choose a category before a sub-category".into()),
                None => Some("Sub-category not found".into()),
                Some(row) if !fits => {
                    let parent = category.map_or("this category", |row| row.name.as_str());
                    Some(format!("'{}' is not a sub-category of {parent}", row.name))
                }
                Some(row) if row.is_archived && target_sub != sku.subcategory_id => {
                    Some(format!("Sub-category '{}' is archived", row.name))
                }
                Some(_) => None,
            };
            errors.extend(refusal.map(|message| ("subcategory_id", message)));
        }
        (category, target, target_sub)
    }

    /// One main material, any number of others, never the same one twice. What the SKU already
    /// has may stay, also when it is archived.
    fn check_materials(
        &self,
        (current_main, current_others): (Option<Uuid>, &[Uuid]),
        (main, others): (Option<Uuid>, &[Uuid]),
        lists: &CatalogueLists,
        errors: &mut Vec<(&'static str, String)>,
    ) {
        if others.iter().collect::<BTreeSet<_>>().len() != others.len() {
            let message = "A material is listed more than once";
            errors.push(("other_material_ids", message.into()));
        }
        if main.is_some_and(|main| others.contains(&main)) {
            let field = if self.other_material_ids.is_some() {
                "other_material_ids"
            } else {
                "main_material_id"
            };
            let message = "A material cannot be both the main material and another material";
            errors.push((field, message.into()));
        }
        let refusal = |id: &Uuid| match lists.materials.get(id) {
            None => Some("Material not found".to_owned()),
            Some(row) if row.is_archived => Some(format!("Material '{}' is archived", row.name)),
            Some(_) => None,
        };
        if main != current_main {
            let refused = main.as_ref().and_then(refusal);
            errors.extend(refused.map(|message| ("main_material_id", message)));
        }
        let mut seen: BTreeSet<&Uuid> = current_others.iter().collect();
        let added = others.iter().filter(|id| seen.insert(*id));
        errors.extend(
            added
                .filter_map(refusal)
                .map(|message| ("other_material_ids", message)),
        );
    }

    /// The finish label. Only a real change makes a new one: sending the stored colour or
    /// material again, null included, keeps a label that came from the old free text.
    fn finish(&self, sku: &Sku, material: Option<&Material>, is_new: bool) -> String {
        let colour = self.colour_name.as_ref().unwrap_or(&sku.colour_name);
        let changes = *colour != sku.colour_name
            || self.main_material_id.unwrap_or(sku.main_material_id) != sku.main_material_id
            || self.fabric.is_some();
        if !is_new && !changes {
            return sku.fabric.clone();
        }
        let typed = self.fabric.iter().flatten().map(|fabric| strip(fabric));
        finish_label(colour.as_deref(), material.map(|row| row.name.as_str()))
            .or_else(|| {
                let mut typed = typed.filter(|fabric| !fabric.is_empty());
                typed.next().map(str::to_owned)
            })
            .unwrap_or_else(|| FABRIC_PLACEHOLDER.into())
    }

    /// The multiple and the minimum, which is always a multiple of it.
    fn selling_rule(&self, sku: &Sku, errors: &mut Vec<(&'static str, String)>) -> (i32, i32) {
        if self.sell_multiple == Some(None) {
            errors.push(("sell_multiple", "sell_multiple must not be null".into()));
        }
        if self.do_not_reorder == Some(None) {
            errors.push(("do_not_reorder", "do_not_reorder must not be null".into()));
        }
        let multiple = self.sell_multiple.unwrap_or(Some(sku.sell_multiple));
        let multiple = multiple.filter(|multiple| *multiple != 0).unwrap_or(1);
        let Some(minimum) = self.min_sell_qty.flatten() else {
            // Keep the stored minimum, raised to the next multiple when it no longer fits.
            let minimum = sku.min_sell_qty.max(1);
            return (multiple, (minimum + multiple - 1) / multiple * multiple);
        };
        if minimum % multiple != 0 {
            let message = format!("Minimum quantity must be a multiple of {multiple}");
            errors.push(("min_sell_qty", message));
        }
        (multiple, minimum)
    }
}

/// One price, excluding or including VAT. Only excluding is stored.
#[derive(Debug, Clone, Copy, Default)]
pub struct PriceChange {
    pub ex_vat: Option<Option<Decimal>>,
    pub inc_vat: Option<Option<Decimal>>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct PriceChanges {
    pub stockist: PriceChange,
    pub wholesale: PriceChange,
    pub decorator: PriceChange,
    pub retail: PriceChange,
}

impl PriceChanges {
    /// Writes the prices of `sku`, converting at `vat_rate`.
    pub fn apply(&self, sku: &mut Sku, vat_rate: Decimal) -> Result<()> {
        let is_retail = true;
        let tiers = [
            (self.stockist, "stockist", &mut sku.stockist_ex_vat, false),
            (
                self.wholesale,
                "wholesale",
                &mut sku.wholesale_ex_vat,
                false,
            ),
            (
                self.decorator,
                "decorator",
                &mut sku.decorator_ex_vat,
                false,
            ),
            (self.retail, "retail", &mut sku.retail_ex_vat, is_retail),
        ];
        for (change, tier, price, is_retail) in tiers {
            let (ex_field, inc_field) = (format!("{tier}_ex_vat"), format!("{tier}_inc_vat"));
            let non_negative = |value: Option<Decimal>, field: &str| {
                value.map_or(Ok(()), |value| validate_non_negative_price(value, field))
            };
            match (change.ex_vat, change.inc_vat) {
                (None, None) => {}
                (Some(_), Some(_)) => {
                    return Err(Error::validation(format!(
                        "Cannot set both {ex_field} and {inc_field}"
                    )));
                }
                (Some(value), None) => {
                    non_negative(value, &ex_field)?;
                    *price = value.map(|value| if is_retail { cents(value) } else { value });
                }
                (None, Some(value)) => {
                    non_negative(value, &inc_field)?;
                    let convert = if is_retail {
                        retail_inc_to_ex
                    } else {
                        inc_to_ex
                    };
                    *price = value.map(|value| convert(value, vat_rate));
                }
            }
        }
        Ok(())
    }
}

/// When an offer ends, as it was sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfferExpiry {
    At(UtcTimestamp),
    /// Refused, after the other fields were checked.
    WithoutTimezone,
}

/// The made-to-order offer: how many the shop may sell before there is stock.
#[derive(Debug, Clone, Copy, Default)]
pub struct OfferChange {
    pub capacity: Option<Option<i32>>,
    pub lead_time_min_days: Option<Option<i32>>,
    pub lead_time_max_days: Option<Option<i32>>,
    pub expires_at: Option<Option<OfferExpiry>>,
}

impl OfferChange {
    /// `new_offer_id` starts a new allocation cycle: for a new allowance, and after the last
    /// offer ended. The shop keeps the paid orders of earlier cycles by their offer ID.
    pub fn apply(&self, sku: &mut Sku, now: UtcTimestamp, new_offer_id: Uuid) -> Result<()> {
        let is_sent = self.capacity.is_some()
            || self.lead_time_min_days.is_some()
            || self.lead_time_max_days.is_some()
            || self.expires_at.is_some();
        if !is_sent {
            return Ok(());
        }
        let stored_expiry = sku.made_to_order_expires_at;
        let offer = (
            self.capacity.unwrap_or(sku.made_to_order_capacity),
            self.lead_time_min_days
                .unwrap_or(sku.made_to_order_lead_time_min_days),
            self.lead_time_max_days
                .unwrap_or(sku.made_to_order_lead_time_max_days),
            self.expires_at
                .unwrap_or(stored_expiry.map(OfferExpiry::At)),
        );
        let (capacity, lead_min, lead_max, expires_at) = match offer {
            (None, None, None, None) => {
                sku.made_to_order_capacity = None;
                sku.made_to_order_lead_time_min_days = None;
                sku.made_to_order_lead_time_max_days = None;
                sku.made_to_order_expires_at = None;
                sku.made_to_order_offer_id = None;
                return Ok(());
            }
            (Some(capacity), Some(lead_min), Some(lead_max), Some(expires_at)) => {
                (capacity, lead_min, lead_max, expires_at)
            }
            _ => {
                return Err(Error::validation(
                    "Made-to-order capacity, lead-time range, and expiry must be set together",
                ));
            }
        };
        if lead_min > lead_max {
            return Err(Error::validation(
                "Made-to-order maximum lead time must be at least the minimum",
            ));
        }
        let OfferExpiry::At(expires_at) = expires_at else {
            return Err(Error::validation(
                "Made-to-order expiry must include a timezone",
            ));
        };
        if expires_at <= now {
            return Err(Error::validation(
                "Made-to-order expiry must be in the future",
            ));
        }
        if sku.made_to_order_capacity != Some(capacity)
            || sku.made_to_order_offer_id.is_none()
            || stored_expiry.is_some_and(|expiry| expiry <= now)
        {
            sku.made_to_order_offer_id = Some(new_offer_id);
        }
        sku.made_to_order_capacity = Some(capacity);
        sku.made_to_order_lead_time_min_days = Some(lead_min);
        sku.made_to_order_lead_time_max_days = Some(lead_max);
        sku.made_to_order_expires_at = Some(expires_at);
        Ok(())
    }
}

/// Size, notes and pieces: stored as sent.
#[derive(Debug, Clone, Default)]
pub struct SkuDetails {
    pub width_cm: Option<Decimal>,
    pub depth_cm: Option<Decimal>,
    pub height_cm: Option<Decimal>,
    pub diameter_cm: Option<Decimal>,
    pub notes: Option<String>,
    pub piece_count: Option<i32>,
}

#[derive(Debug, Clone, Copy)]
pub struct OpeningStock {
    pub location_id: Uuid,
    pub qty: Decimal,
    pub unit_cost_zar: Decimal,
    /// For the note in the cost history. Today when `None`.
    pub date: Option<NaiveDate>,
}

/// A SKU to create. Start from `NewSku::new`.
#[derive(Debug, Clone)]
pub struct NewSku {
    pub our_ref: String,
    /// `None` gets a `csv_style_barcode`. Never blank.
    pub our_barcode: Option<String>,
    pub name: String,
    pub supplier_ref: Option<String>,
    pub is_sellable: bool,
    pub till_no_stock_required: bool,
    pub exclude_from_commission: bool,
    pub carton_count: i32,
    /// Lower-case `#rrggbb`.
    pub swatch_hex: Option<String>,
    pub details: SkuDetails,
    /// With the design, which a new SKU must have.
    pub catalogue: CatalogueChange,
    pub opening: Option<OpeningStock>,
}

impl NewSku {
    /// What `POST /skus` makes of these three.
    pub fn new(
        our_ref: impl Into<String>,
        name: impl Into<String>,
        design: impl Into<String>,
    ) -> Self {
        Self {
            our_ref: our_ref.into(),
            our_barcode: None,
            name: name.into(),
            supplier_ref: None,
            is_sellable: true,
            till_no_stock_required: false,
            exclude_from_commission: false,
            carton_count: 1,
            swatch_hex: None,
            details: SkuDetails::default(),
            catalogue: CatalogueChange {
                design: Some(Some(design.into())),
                ..CatalogueChange::default()
            },
            opening: None,
        }
    }

    /// The SKU before `catalogue` is applied.
    pub fn blank(&self, id: Uuid, our_barcode: String, now: Timestamp) -> Sku {
        let details = self.details.clone();
        Sku {
            id,
            our_ref: self.our_ref.clone(),
            our_barcode,
            name: self.name.clone(),
            design: String::new(),
            fabric: String::new(),
            supplier_ref: self.supplier_ref.clone(),
            preferred_supplier_id: None,
            lead_time_days: None,
            made_to_order_capacity: None,
            made_to_order_lead_time_min_days: None,
            made_to_order_lead_time_max_days: None,
            made_to_order_expires_at: None,
            made_to_order_offer_id: None,
            reorder_min: None,
            category: None,
            category_id: None,
            subcategory_id: None,
            colour_name: None,
            main_material_id: None,
            sell_multiple: 1,
            min_sell_qty: 1,
            order_up_to: None,
            do_not_reorder: false,
            photo_storage_key: None,
            gallery_photo_keys: None,
            setting_photo_storage_key: None,
            detail_photo_storage_key: None,
            second_detail_photo_storage_key: None,
            swatch_hex: self.swatch_hex.clone(),
            width_cm: details.width_cm,
            depth_cm: details.depth_cm,
            height_cm: details.height_cm,
            diameter_cm: details.diameter_cm,
            notes: details.notes,
            piece_count: details.piece_count,
            storefront_catalogue_selected: false,
            stockist_ex_vat: None,
            wholesale_ex_vat: None,
            decorator_ex_vat: None,
            retail_ex_vat: None,
            carton_count: self.carton_count,
            is_sellable: self.is_sellable,
            till_no_stock_required: self.till_no_stock_required,
            exclude_from_commission: self.exclude_from_commission,
            storefront_published: false,
            storefront_hidden: false,
            is_archived: false,
            archived_at: None,
            archived_by_id: None,
            created_at: now,
            updated_at: now,
        }
    }
}

/// An edit of a SKU.
#[derive(Debug, Clone, Default)]
pub struct SkuChange {
    pub is_sellable: Option<Option<bool>>,
    pub till_no_stock_required: Option<Option<bool>>,
    pub exclude_from_commission: Option<Option<bool>>,
    pub storefront_hidden: Option<Option<bool>>,
    pub our_ref: Option<Option<String>>,
    pub our_barcode: Option<Option<String>>,
    pub name: Option<Option<String>>,
    pub catalogue: CatalogueChange,
    pub swatch_hex: Option<Option<String>>,
    pub preferred_supplier_id: Option<Option<Uuid>>,
    pub lead_time_days: Option<Option<i32>>,
    pub offer: OfferChange,
    pub supplier_ref: Option<Option<String>>,
    pub width_cm: Option<Option<Decimal>>,
    pub depth_cm: Option<Option<Decimal>>,
    pub height_cm: Option<Option<Decimal>>,
    pub diameter_cm: Option<Option<Decimal>>,
    pub notes: Option<Option<String>>,
    pub piece_count: Option<Option<i32>>,
    pub carton_count: Option<Option<i32>>,
    pub prices: PriceChanges,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> Timestamp {
        Timestamp::new("2026-01-01T00:00:00".parse().unwrap())
    }

    fn stored() -> Sku {
        let mut sku = NewSku::new("REF", "Name", "Design").blank(Uuid::nil(), "B".into(), now());
        sku.fabric = "Old text".into();
        sku
    }

    /// Expected values from Python's `csv_style_barcode`.
    #[test]
    fn barcodes_fit_the_column() {
        assert_eq!(csv_style_barcode(" A-1 ", 1), "csv:A-1");
        assert_eq!(csv_style_barcode("A-1", 12), "csv:A-1-12");
        let long = "é".repeat(64);
        assert_eq!(csv_style_barcode(&long, 1).chars().count(), 64);
        let numbered = csv_style_barcode(&long, 10);
        assert_eq!(numbered.chars().count(), 64);
        assert!(numbered.ends_with("é-10"));
    }

    #[test]
    fn a_finish_changes_only_when_its_parts_do() {
        let finish = |change: &CatalogueChange| {
            let mut sku = stored();
            let lists = CatalogueLists::default();
            change.apply(&mut sku, &[], &lists, false).unwrap();
            sku.fabric
        };
        assert_eq!(finish(&CatalogueChange::default()), "Old text");
        let resent = CatalogueChange {
            colour_name: Some(None),
            main_material_id: Some(None),
            ..CatalogueChange::default()
        };
        assert_eq!(finish(&resent), "Old text");
        let colour = CatalogueChange {
            colour_name: Some(Some("Oat".into())),
            fabric: Some(Some("Typed".into())),
            ..CatalogueChange::default()
        };
        assert_eq!(finish(&colour), "Oat");
        let typed = |text: Option<&str>| CatalogueChange {
            fabric: Some(text.map(str::to_owned)),
            ..CatalogueChange::default()
        };
        assert_eq!(finish(&typed(Some(" Linen "))), "Linen");
        assert_eq!(finish(&typed(None)), "-");
    }

    #[test]
    fn the_stored_minimum_rises_to_the_next_multiple() {
        let mut sku = stored();
        sku.min_sell_qty = 5;
        let lists = CatalogueLists::default();
        let change = |multiple, minimum| CatalogueChange {
            sell_multiple: multiple,
            min_sell_qty: minimum,
            ..CatalogueChange::default()
        };
        let sixes = change(Some(Some(4)), None);
        sixes.apply(&mut sku, &[], &lists, false).unwrap();
        assert_eq!((sku.sell_multiple, sku.min_sell_qty), (4, 8));
        let wrong = change(None, Some(Some(6)));
        assert!(wrong.apply(&mut sku, &[], &lists, false).is_err());
    }

    #[test]
    fn an_offer_keeps_its_cycle_until_the_allowance_changes_or_it_ends() {
        let at = |text: &str| UtcTimestamp(text.parse().unwrap());
        let (today, later) = (at("2026-01-10T00:00:00Z"), at("2026-02-01T00:00:00Z"));
        let ids: Vec<Uuid> = (1..5).map(Uuid::from_u128).collect();
        let mut sku = stored();
        let offer = OfferChange {
            capacity: Some(Some(3)),
            lead_time_min_days: Some(Some(10)),
            lead_time_max_days: Some(Some(20)),
            expires_at: Some(Some(OfferExpiry::At(later))),
        };
        offer.apply(&mut sku, today, ids[0]).unwrap();
        offer.apply(&mut sku, today, ids[1]).unwrap();
        assert_eq!(sku.made_to_order_offer_id, Some(ids[0]));
        let more = OfferChange {
            capacity: Some(Some(4)),
            ..OfferChange::default()
        };
        more.apply(&mut sku, today, ids[1]).unwrap();
        assert_eq!(sku.made_to_order_offer_id, Some(ids[1]));
        // Only the expiry is sent, after the old one passed.
        let extended = OfferChange {
            expires_at: Some(Some(OfferExpiry::At(at("2026-04-01T00:00:00Z")))),
            ..OfferChange::default()
        };
        let march = at("2026-03-01T00:00:00Z");
        assert!(more.apply(&mut sku, march, ids[2]).is_err());
        extended.apply(&mut sku, march, ids[2]).unwrap();
        assert_eq!(sku.made_to_order_offer_id, Some(ids[2]));
        let part = OfferChange {
            capacity: Some(None),
            ..OfferChange::default()
        };
        assert!(part.apply(&mut sku, march, ids[3]).is_err());
    }

    #[test]
    fn prices_convert_and_never_clash() {
        let d = |value: &str| value.parse::<Decimal>().unwrap();
        let (mut sku, rate) = (stored(), d("0.15"));
        let mut prices = PriceChanges::default();
        prices.retail.inc_vat = Some(Some(d("999.00")));
        prices.wholesale.inc_vat = Some(Some(d("999.00")));
        prices.stockist.ex_vat = Some(Some(d("1.005")));
        prices.apply(&mut sku, rate).unwrap();
        assert_eq!(sku.retail_ex_vat, Some(d("868.6956")));
        assert_eq!(sku.wholesale_ex_vat, Some(d("868.70")));
        assert_eq!(sku.stockist_ex_vat, Some(d("1.005")));
        prices.retail.ex_vat = Some(None);
        let refused = prices.apply(&mut sku, rate).unwrap_err().to_string();
        assert_eq!(refused, "Cannot set both retail_ex_vat and retail_inc_vat");
    }
}
