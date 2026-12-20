//! Products: what they are and what the catalogue shows of them. Creating and editing is in
//! `sku_changes`.

use std::collections::{HashMap, HashSet};

use rust_decimal::Decimal;
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    catalogue_lists::{Material, SkuCategory},
    error::{Error, Result},
    money::cents,
    quantity::Quantity,
    stored_files::keys_digest,
    suspect_price::tier_price_below_cost,
    time::{Timestamp, UtcTimestamp},
    vat::ex_to_inc,
};
use crate::text_enum;

#[derive(Debug, Clone, PartialEq)]
pub struct Sku {
    pub id: Uuid,
    pub our_ref: String,
    pub our_barcode: String,
    pub name: String,
    pub design: String,
    /// The finish label: colour and material.
    pub fabric: String,
    pub supplier_ref: Option<String>,
    pub preferred_supplier_id: Option<Uuid>,
    pub lead_time_days: Option<i32>,
    pub made_to_order_capacity: Option<i32>,
    pub made_to_order_lead_time_min_days: Option<i32>,
    pub made_to_order_lead_time_max_days: Option<i32>,
    pub made_to_order_expires_at: Option<UtcTimestamp>,
    pub made_to_order_offer_id: Option<Uuid>,
    pub reorder_min: Option<i32>,
    /// Always the top-level category's name.
    pub category: Option<String>,
    pub category_id: Option<Uuid>,
    pub subcategory_id: Option<Uuid>,
    pub colour_name: Option<String>,
    pub main_material_id: Option<Uuid>,
    /// A sale line's quantity is a multiple of this and at least `min_sell_qty`.
    pub sell_multiple: i32,
    pub min_sell_qty: i32,
    pub order_up_to: Option<i32>,
    pub do_not_reorder: bool,
    pub photo_storage_key: Option<String>,
    pub gallery_photo_keys: Option<Vec<String>>,
    pub setting_photo_storage_key: Option<String>,
    pub detail_photo_storage_key: Option<String>,
    pub second_detail_photo_storage_key: Option<String>,
    /// Lower-case `#rrggbb`.
    pub swatch_hex: Option<String>,
    pub width_cm: Option<Decimal>,
    pub depth_cm: Option<Decimal>,
    pub height_cm: Option<Decimal>,
    pub diameter_cm: Option<Decimal>,
    pub notes: Option<String>,
    pub piece_count: Option<i32>,
    pub storefront_catalogue_selected: bool,
    pub stockist_ex_vat: Option<Decimal>,
    pub wholesale_ex_vat: Option<Decimal>,
    pub decorator_ex_vat: Option<Decimal>,
    pub retail_ex_vat: Option<Decimal>,
    pub carton_count: i32,
    pub is_sellable: bool,
    pub till_no_stock_required: bool,
    /// Delivery, installation and similar lines earn no sales commission.
    pub exclude_from_commission: bool,
    pub storefront_published: bool,
    pub storefront_hidden: bool,
    pub is_archived: bool,
    pub archived_at: Option<Timestamp>,
    pub archived_by_id: Option<Uuid>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl Sku {
    /// For new sales only; stock and existing commitments keep their SKU.
    pub fn assert_sellable(&self) -> Result<()> {
        let our_ref = &self.our_ref;
        if self.is_archived {
            return Err(Error::validation(format!(
                "Restore SKU {our_ref} before adding it to new business"
            )));
        }
        if !self.is_sellable {
            return Err(Error::validation(format!(
                "SKU {our_ref} is not available for new sales"
            )));
        }
        Ok(())
    }

    pub fn photos(&self) -> PhotoKeys {
        PhotoKeys {
            photo_storage_key: self.photo_storage_key.clone(),
            gallery_photo_keys: self.gallery_photo_keys.clone(),
            setting_photo_storage_key: self.setting_photo_storage_key.clone(),
            detail_photo_storage_key: self.detail_photo_storage_key.clone(),
            second_detail_photo_storage_key: self.second_detail_photo_storage_key.clone(),
        }
    }
}

/// The last photo slot: the gallery or the one photo, then setting, detail, second detail.
pub const LAST_PHOTO_SLOT: i64 = 6;

/// Where a SKU's photos are stored.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PhotoKeys {
    pub photo_storage_key: Option<String>,
    /// Three photos. They replace `photo_storage_key`.
    pub gallery_photo_keys: Option<Vec<String>>,
    pub setting_photo_storage_key: Option<String>,
    pub detail_photo_storage_key: Option<String>,
    pub second_detail_photo_storage_key: Option<String>,
}

impl PhotoKeys {
    /// The photos staff see, in the order of their slots. Slots without a photo close up.
    pub fn slots(&self) -> Vec<&str> {
        let gallery = self.gallery_photo_keys.as_deref().unwrap_or_default();
        let single = self.photo_storage_key.as_ref();
        gallery
            .iter()
            .chain(single.filter(|_| gallery.is_empty()))
            .chain(self.supplemental())
            .map(String::as_str)
            .filter(|key| !key.is_empty())
            .collect()
    }

    /// The photos only the curated import sets.
    pub fn supplemental(&self) -> impl Iterator<Item = &String> {
        [
            &self.setting_photo_storage_key,
            &self.detail_photo_storage_key,
            &self.second_detail_photo_storage_key,
        ]
        .into_iter()
        .flatten()
        .filter(|key| !key.is_empty())
    }

    /// `photo_version`: changes whenever any photo of the SKU does. `None` without a photo.
    ///
    /// Short, because lists send one per row: it only has to differ from the same SKU's
    /// earlier versions.
    pub fn version(&self) -> Option<String> {
        let slots = self.slots();
        (!slots.is_empty()).then(|| keys_digest(&slots)[..16].to_owned())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct SkuMaterialSummary {
    pub id: Uuid,
    pub name: String,
    pub family: String,
    pub is_archived: bool,
}

impl From<&Material> for SkuMaterialSummary {
    fn from(material: &Material) -> Self {
        Self {
            id: material.id,
            name: material.name.clone(),
            family: material.family.to_string(),
            is_archived: material.is_archived,
        }
    }
}

/// A SKU as the catalogue answers with it. `application::skus::responses` makes them.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct SkuResponse {
    /// Dimensions are JSON numbers.
    pub width_cm: Option<Quantity>,
    pub depth_cm: Option<Quantity>,
    pub height_cm: Option<Quantity>,
    pub diameter_cm: Option<Quantity>,
    pub notes: Option<String>,
    pub piece_count: Option<i32>,
    pub is_archived: bool,
    pub archived_at: Option<Timestamp>,
    pub archived_by_id: Option<Uuid>,
    pub is_sellable: bool,
    pub till_no_stock_required: bool,
    pub exclude_from_commission: bool,
    pub storefront_hidden: bool,
    pub id: Uuid,
    pub our_ref: String,
    pub our_barcode: String,
    pub name: String,
    pub design: String,
    pub fabric: String,
    pub supplier_ref: Option<String>,
    pub preferred_supplier_id: Option<Uuid>,
    pub preferred_supplier_name: Option<String>,
    pub lead_time_days: Option<i32>,
    pub made_to_order_capacity: Option<i32>,
    pub made_to_order_lead_time_min_days: Option<i32>,
    pub made_to_order_lead_time_max_days: Option<i32>,
    pub made_to_order_expires_at: Option<UtcTimestamp>,
    pub made_to_order_offer_id: Option<Uuid>,
    pub reorder_min: Option<i32>,
    /// Null without stock.cost.view.
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub last_landed_cost_zar: Option<Decimal>,
    /// The top-level category's name, kept in sync with category_id.
    pub category: Option<String>,
    pub category_id: Option<Uuid>,
    pub subcategory_id: Option<Uuid>,
    pub subcategory: Option<String>,
    pub colour_name: Option<String>,
    pub main_material_id: Option<Uuid>,
    pub main_material: Option<SkuMaterialSummary>,
    pub other_material_ids: Vec<Uuid>,
    pub other_materials: Vec<SkuMaterialSummary>,
    pub sell_multiple: i32,
    pub min_sell_qty: i32,
    pub order_up_to: Option<i32>,
    pub do_not_reorder: bool,
    pub swatch_hex: Option<String>,
    pub photo_storage_key: Option<String>,
    pub gallery_photo_count: usize,
    /// Null without a photo. Send as `v` on /skus/{id}/photo so the browser can keep the image.
    pub photo_version: Option<String>,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub stockist_ex_vat: Option<Decimal>,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub stockist_inc_vat: Option<Decimal>,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub wholesale_ex_vat: Option<Decimal>,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub wholesale_inc_vat: Option<Decimal>,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub decorator_ex_vat: Option<Decimal>,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub decorator_inc_vat: Option<Decimal>,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub retail_ex_vat: Option<Decimal>,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub retail_inc_vat: Option<Decimal>,
    /// On-hand weighted average. Null without stock.cost.view, or when nothing is on hand.
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub average_unit_cost_zar: Option<String>,
    /// True when that tier's ex-VAT price is strictly under the average cost. Every role sees
    /// these four; the rand amount only with stock.cost.view.
    pub stockist_below_cost: bool,
    pub wholesale_below_cost: bool,
    pub decorator_below_cost: bool,
    pub retail_below_cost: bool,
    pub carton_count: i32,
    pub is_kit: bool,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// What the answers about some SKUs read beside the SKUs themselves.
#[derive(Debug, Default)]
pub struct SkuSurroundings {
    pub vat_rate: Decimal,
    pub shows_cost: bool,
    pub landed_costs: HashMap<Uuid, Decimal>,
    pub average_costs: HashMap<Uuid, Decimal>,
    pub average_cost_texts: HashMap<Uuid, String>,
    pub supplier_names: HashMap<Uuid, String>,
    pub kits: HashSet<Uuid>,
    pub categories: HashMap<Uuid, SkuCategory>,
    pub materials: HashMap<Uuid, Material>,
    /// Per SKU, in display order.
    pub other_materials: HashMap<Uuid, Vec<Uuid>>,
}

impl SkuResponse {
    pub fn new(sku: Sku, around: &SkuSurroundings) -> Self {
        let photos = sku.photos();
        let has_gallery = photos
            .gallery_photo_keys
            .as_ref()
            .is_some_and(|keys| !keys.is_empty());
        let average_cost = around.average_costs.get(&sku.id).copied();
        let below_cost = |price| tier_price_below_cost(price, average_cost);
        let including = |price: Option<Decimal>| price.map(|ex| ex_to_inc(ex, around.vat_rate));
        let material = |id: &Uuid| around.materials.get(id).map(SkuMaterialSummary::from);
        let others = around.other_materials.get(&sku.id);
        let others = others.cloned().unwrap_or_default();
        Self {
            width_cm: sku.width_cm.map(Quantity),
            depth_cm: sku.depth_cm.map(Quantity),
            height_cm: sku.height_cm.map(Quantity),
            diameter_cm: sku.diameter_cm.map(Quantity),
            is_archived: sku.is_archived,
            archived_at: sku.archived_at,
            archived_by_id: sku.archived_by_id,
            is_sellable: sku.is_sellable,
            till_no_stock_required: sku.till_no_stock_required,
            exclude_from_commission: sku.exclude_from_commission,
            storefront_hidden: sku.storefront_hidden,
            id: sku.id,
            preferred_supplier_name: sku
                .preferred_supplier_id
                .and_then(|id| around.supplier_names.get(&id).cloned()),
            preferred_supplier_id: sku.preferred_supplier_id,
            lead_time_days: sku.lead_time_days,
            made_to_order_capacity: sku.made_to_order_capacity,
            made_to_order_lead_time_min_days: sku.made_to_order_lead_time_min_days,
            made_to_order_lead_time_max_days: sku.made_to_order_lead_time_max_days,
            made_to_order_expires_at: sku.made_to_order_expires_at,
            made_to_order_offer_id: sku.made_to_order_offer_id,
            reorder_min: sku.reorder_min,
            last_landed_cost_zar: around
                .landed_costs
                .get(&sku.id)
                .copied()
                .filter(|_| around.shows_cost),
            category_id: sku.category_id,
            subcategory: sku
                .subcategory_id
                .and_then(|id| around.categories.get(&id))
                .map(|category| category.name.clone()),
            subcategory_id: sku.subcategory_id,
            main_material: sku.main_material_id.as_ref().and_then(material),
            main_material_id: sku.main_material_id,
            other_materials: others.iter().filter_map(material).collect(),
            other_material_ids: others,
            sell_multiple: sku.sell_multiple,
            min_sell_qty: sku.min_sell_qty,
            order_up_to: sku.order_up_to,
            do_not_reorder: sku.do_not_reorder,
            gallery_photo_count: if has_gallery || photos.supplemental().next().is_some() {
                photos.slots().len()
            } else {
                0
            },
            photo_version: photos.version(),
            photo_storage_key: photos
                .gallery_photo_keys
                .and_then(|keys| keys.into_iter().next())
                .or(photos.photo_storage_key),
            stockist_ex_vat: sku.stockist_ex_vat,
            stockist_inc_vat: including(sku.stockist_ex_vat),
            wholesale_ex_vat: sku.wholesale_ex_vat,
            wholesale_inc_vat: including(sku.wholesale_ex_vat),
            decorator_ex_vat: sku.decorator_ex_vat,
            decorator_inc_vat: including(sku.decorator_ex_vat),
            retail_ex_vat: sku.retail_ex_vat.map(cents),
            retail_inc_vat: including(sku.retail_ex_vat),
            average_unit_cost_zar: around
                .shows_cost
                .then(|| {
                    around
                        .average_cost_texts
                        .get(&sku.id)
                        .cloned()
                        .or_else(|| average_cost.map(|cost| cost.to_string()))
                })
                .flatten(),
            stockist_below_cost: below_cost(sku.stockist_ex_vat),
            wholesale_below_cost: below_cost(sku.wholesale_ex_vat),
            decorator_below_cost: below_cost(sku.decorator_ex_vat),
            retail_below_cost: below_cost(sku.retail_ex_vat),
            carton_count: sku.carton_count,
            is_kit: around.kits.contains(&sku.id),
            created_at: sku.created_at,
            updated_at: sku.updated_at,
            notes: sku.notes,
            piece_count: sku.piece_count,
            our_ref: sku.our_ref,
            our_barcode: sku.our_barcode,
            name: sku.name,
            design: sku.design,
            fabric: sku.fabric,
            supplier_ref: sku.supplier_ref,
            category: sku.category,
            colour_name: sku.colour_name,
            swatch_hex: sku.swatch_hex,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct SkuListPage {
    pub items: Vec<SkuResponse>,
    pub total: i64,
    /// The categories in use, for the filter.
    pub categories: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct SkuLabel {
    pub id: Uuid,
    pub our_ref: String,
    pub name: String,
}

/// What pickers, the till and barcode scans show or decide on. No costs.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct SkuOption {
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
    pub is_kit: bool,
    pub till_no_stock_required: bool,
    pub exclude_from_commission: bool,
    pub sell_multiple: i32,
    pub min_sell_qty: i32,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub stockist_ex_vat: Option<Decimal>,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub wholesale_ex_vat: Option<Decimal>,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub decorator_ex_vat: Option<Decimal>,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub retail_ex_vat: Option<Decimal>,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub retail_inc_vat: Option<Decimal>,
    pub has_photo: bool,
    pub photo_version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct SkuUnitCostItem {
    pub sku_id: Uuid,
    /// Null without stock.cost.view.
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub unit_cost_zar: Option<Decimal>,
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct SkuUnitCostPage {
    pub items: Vec<SkuUnitCostItem>,
    pub total: i64,
}

text_enum! {
    /// Which records a list shows.
    #[derive(Default)]
    pub enum Lifecycle: Literal {
        #[default]
        Active = "active",
        Archived = "archived",
        All = "all",
    }
}

impl Lifecycle {
    /// Whether a list with this filter shows the record.
    pub fn shows(self, is_archived: bool) -> bool {
        match self {
            Self::Active => !is_archived,
            Self::Archived => is_archived,
            Self::All => true,
        }
    }
}

/// Which SKUs a list shows. The default is every active one.
#[derive(Debug, Clone, Default)]
pub struct SkuFilter {
    /// A category name, whatever its capitals.
    pub category: Option<String>,
    /// Part of the name, reference or barcode.
    pub q: Option<String>,
    pub preferred_supplier_id: Option<Uuid>,
    pub lifecycle: Lifecycle,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_close_up_and_the_version_follows_every_photo() {
        let key = |name: &str| Some(name.to_owned());
        let mut photos = PhotoKeys::default();
        assert_eq!((photos.slots().len(), photos.version()), (0, None));
        photos.photo_storage_key = key("one");
        photos.second_detail_photo_storage_key = key("close");
        assert_eq!(photos.slots(), ["one", "close"]);
        // From Python: `keys_digest("one", "close")[:16]`.
        assert_eq!(photos.version().as_deref(), Some("e165650c9aa4d0e3"));
        photos.gallery_photo_keys = Some(["a", "b", "c"].map(str::to_owned).into());
        photos.setting_photo_storage_key = key("room");
        assert_eq!(photos.slots(), ["a", "b", "c", "room", "close"]);
    }
}
