use rust_decimal::Decimal;
use serde::Serialize;
use serde_json::{Map, Value};
use utoipa::ToSchema;
use uuid::Uuid;

use super::time::UtcTimestamp;

#[derive(Default)]
pub struct ProductOptions {
    pub catalogue_version: i64,
    pub include_setting_photo: bool,
    pub include_detail_photo: bool,
    pub include_second_detail_photo: bool,
    pub include_swatch: bool,
    pub include_sell_rules: bool,
    pub include_shop_subcategory: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct OpsMadeToOrderOfferResponse {
    pub id: Uuid,
    #[schema(minimum = 0)]
    pub capacity: i32,
    #[schema(minimum = 1)]
    pub min_lead_time_days: i32,
    #[schema(minimum = 1)]
    pub max_lead_time_days: i32,
    pub expires_at: UtcTimestamp,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct OpsCatalogueDimensions {
    pub width: Option<f64>,
    pub depth: Option<f64>,
    pub height: Option<f64>,
    pub diameter: Option<f64>,
}

impl OpsCatalogueDimensions {
    pub fn is_empty(&self) -> bool {
        [self.width, self.depth, self.height, self.diameter]
            .iter()
            .all(Option::is_none)
    }
}

/// Published operational inventory. Cost, barcode and supplier data never enter this read model.
pub struct PublishedProduct {
    pub id: Uuid,
    pub sku: String,
    pub name: String,
    pub retail_ex_vat: Decimal,
    pub available_quantity: i64,
    pub revision: UtcTimestamp,
    pub observed_at: UtcTimestamp,
    pub product_group_id: Option<Uuid>,
    pub product_title: Option<String>,
    /// In the stored order, which names the shop's variants.
    pub options: Map<String, Value>,
    pub acknowledged_commitment_ids: Vec<String>,
    pub made_to_order_offer: Option<OpsMadeToOrderOfferResponse>,
    pub photo_key: Option<String>,
    pub shop_category: Option<String>,
    pub shop_subcategory: Option<String>,
    pub gallery_keys: Vec<String>,
    pub dimensions: OpsCatalogueDimensions,
    pub piece_count: Option<i32>,
    pub setting_key: Option<String>,
    pub detail_key: Option<String>,
    pub second_detail_key: Option<String>,
    pub swatch_hex: Option<String>,
    pub sell_multiple: i32,
    pub min_sell_qty: i32,
}

impl PublishedProduct {
    /// The key of a slot. A blank key is no photo.
    pub fn photo(&self, slot: i64) -> Option<&str> {
        let key = match (self.gallery_keys.is_empty(), slot) {
            (true, 1) => self.photo_key.as_deref(),
            (false, 1..=3) => self
                .gallery_keys
                .get((slot - 1) as usize)
                .map(String::as_str),
            (false, 4) => self.setting_key.as_deref(),
            (false, 5) => self.detail_key.as_deref(),
            (false, 6) if self.photo(5).is_some() => self.second_detail_key.as_deref(),
            _ => None,
        };
        key.filter(|key| !key.is_empty())
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct OpsProductResponse {
    pub source_sku_id: Uuid,
    pub sku: String,
    pub name: String,
    pub price_minor_zar: i64,
    pub available_quantity: i64,
    pub revision: String,
    pub observed_at: UtcTimestamp,
    pub product_group_id: Option<Uuid>,
    pub product_title: Option<String>,
    #[schema(value_type = BTreeMap<String, String>)]
    pub options: Map<String, Value>,
    pub acknowledged_commitment_ids: Vec<String>,
    pub made_to_order_offer: Option<OpsMadeToOrderOfferResponse>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub photo_token: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shop_category: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<String>, min_length = 1, max_length = 64)]
    pub shop_subcategory: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dimensions_cm: Option<Option<OpsCatalogueDimensions>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub piece_count: Option<Option<i32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gallery_photo_tokens: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub setting_photo_token: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail_photo_token: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub second_detail_photo_token: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub swatch_hex: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sell_multiple: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_quantity: Option<i32>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct OpsProductsResponse {
    pub company_id: Uuid,
    pub products: Vec<OpsProductResponse>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub curated_catalogue: Option<bool>,
}
