//! Products as other documents read them. Lane i-skus adds creating and editing.

use rust_decimal::Decimal;
use uuid::Uuid;

use super::{
    error::{Error, Result},
    time::{Timestamp, UtcTimestamp},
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
}

text_enum! {
    /// Which records a list shows.
    pub enum Lifecycle { Active = "active", Archived = "archived", All = "all" }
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

impl Default for Lifecycle {
    fn default() -> Self {
        Self::Active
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
