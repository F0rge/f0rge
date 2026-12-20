//! The catalogue: products, their photos, kits and supplier prices.

use actix_web::{FromRequest, HttpRequest, delete, get, patch, post, put};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::Serialize;
use serde_json::Value;
use utoipa::ToSchema;
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{FormFields, Json, Path, Query},
    input::{
        DateInput, Fault, FromInput, Patch, Reader, SchemaRef, StrictInt, digits, ge, gt, le,
        matches_pattern, max_length, min_length,
    },
    reply::{Reply, created, no_content, ok},
    session::{Staff, blocking},
    stored_files::{
        BinaryDownload, StoredImage, admit_photo_read, photo_decoder, photo_form,
        stored_image_admitted,
    },
};
use crate::{
    application::{
        sku_bom, sku_overview, sku_supplier_prices,
        skus::{self, PricePreview},
    },
    domain::{
        customers::PriceClassification,
        error::Error,
        permissions::Require,
        quantity::Quantity,
        sku_bom::{BomLine, Component},
        sku_changes::{
            CatalogueChange, NewSku, OfferChange, OfferExpiry, OpeningStock, PriceChange,
            PriceChanges, SkuChange, SkuDetails,
        },
        sku_overview::SkuOverviewResponse,
        sku_supplier_prices::{SkuSupplierPriceResponse, SupplierPriceWrite},
        skus::{
            LAST_PHOTO_SLOT, Lifecycle, SkuFilter, SkuLabel, SkuListPage, SkuOption, SkuResponse,
            SkuUnitCostPage,
        },
        stored_files::{ImageSize, UPLOAD_LONGEST_EDGE},
        text::strip,
        time::UtcTimestamp,
    },
    input, text_enum,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_skus)
        .service(list_sku_labels)
        .service(list_sku_options)
        .service(list_sku_unit_costs)
        .service(create_sku)
        .service(get_sku)
        .service(preview_sku_price)
        .service(update_sku)
        .service(delete_sku)
        .service(upload_sku_photo)
        .service(get_sku_photo)
        .service(get_sku_bom)
        .service(replace_sku_bom)
        .service(get_sku_overview)
        .service(list_sku_supplier_prices)
        .service(replace_sku_supplier_prices);
}

// Requests.

/// Typed text without the blanks around it. Blank means none. A fault shows the text as it was
/// checked, as after a Pydantic `BeforeValidator`.
#[derive(Debug, Clone, Default)]
pub struct Cleaned<const LOWER: bool>(Option<String>);

pub type TidyText = Cleaned<false>;
pub type LowerText = Cleaned<true>;

impl<const LOWER: bool> FromInput for Cleaned<LOWER> {
    type Inner = String;

    fn schema_ref() -> SchemaRef {
        Option::<String>::schema_ref()
    }

    fn read(
        value: &Value,
        reader: &mut Reader,
        rule: &dyn Fn(String) -> Result<String, Fault>,
    ) -> Option<Self> {
        let Some(text) = value.as_str().map(strip) else {
            return Option::<String>::read(value, reader, rule).map(Self);
        };
        let text = if LOWER {
            text.to_lowercase()
        } else {
            text.to_owned()
        };
        if text.is_empty() {
            reader.capture_null();
            return Some(Self(None));
        }
        String::read(&text.into(), reader, rule).map(|text| Self(Some(text)))
    }
}

impl<const LOWER: bool> Patch<Cleaned<LOWER>> {
    pub(super) fn cleaned(self) -> Option<Option<String>> {
        self.into_option().map(|text| text.and_then(|text| text.0))
    }
}

fn is_colour_code(text: &str) -> bool {
    let digits = text.strip_prefix('#').map(str::as_bytes);
    digits.is_some_and(|digits| digits.len() == 6 && digits.iter().all(u8::is_ascii_hexdigit))
}

/// The document shows the pattern from here.
const COLOUR_CODE: &str = "^#[0-9a-fA-F]{6}$";

/// A bound on an `i32` that only takes a JSON integer.
fn strict_i32(value: StrictInt) -> Option<i32> {
    i32::try_from(value.0).ok()
}

const MOST_PIECES: i64 = i32::MAX as i64;
const MOST_SOLD_TOGETHER: i64 = 100_000;

input! {
    #[derive(Debug)]
    pub struct SkuListQuery {
        pub category: Option<String> = None;
        pub limit: Option<i64> = None, [ge(1), le(100)];
        pub offset: i64 = 0, [ge(0)];
        pub q: Option<String> = None;
        pub preferred_supplier_id: Option<Uuid> = None;
        pub lifecycle: Lifecycle = Lifecycle::Active;
    }
}

fn not_blank(text: Option<String>) -> Option<String> {
    let text = strip(text.as_deref()?);
    (!text.is_empty()).then(|| text.to_owned())
}

impl SkuListQuery {
    fn split(self) -> (SkuFilter, Option<i64>, i64) {
        let filter = SkuFilter {
            category: not_blank(self.category),
            q: not_blank(self.q),
            preferred_supplier_id: self.preferred_supplier_id,
            lifecycle: self.lifecycle,
        };
        (filter, self.limit, self.offset)
    }
}

input! {
    #[derive(Debug)]
    pub struct SkuLabelQuery {
        pub q: Option<String> = None;
        pub limit: Option<i64> = None, [ge(1), le(100)];
    }
}

text_enum! {
    /// The catalogue price a preview used.
    pub enum PreviewedPrice: Literal {
        Stockist = "stockist",
        Wholesale = "wholesale",
        Decorator = "decorator",
        Retail = "retail",
        RetailFallback = "retail_fallback",
    }
}

text_enum! {
    /// Which SKUs a picker offers.
    pub enum SkuOptionLifecycle: Literal { Active = "active", All = "all" }
}

input! {
    #[derive(Debug)]
    pub struct SkuOptionQuery {
        pub lifecycle: SkuOptionLifecycle = SkuOptionLifecycle::Active;
        pub our_barcode: Option<String> = None;
    }
}

input! {
    #[derive(Debug)]
    pub struct SkuPhotoQuery {
        pub slot: i64 = 1, [ge(1), le(LAST_PHOTO_SLOT)];
        /// Longest edge: thumb 160 px, card 640 px. Omit for the original.
        pub size: Option<ImageSize> = None;
        /// The SKU's photo_version. While current, the browser may keep the image.
        pub v: Option<String> = None;
    }
}

input! {
    #[derive(Debug)]
    pub struct SkuCreate {
        pub width_cm: Option<Decimal> = None, [digits(8, 2), gt(0)];
        pub depth_cm: Option<Decimal> = None, [digits(8, 2), gt(0)];
        pub height_cm: Option<Decimal> = None, [digits(8, 2), gt(0)];
        pub diameter_cm: Option<Decimal> = None, [digits(8, 2), gt(0)];
        pub notes: Option<String> = None, [max_length(4000)];
        pub piece_count: Option<StrictInt> = None, [ge(1), le(MOST_PIECES)];
        pub is_sellable: bool = true;
        pub till_no_stock_required: bool = false;
        pub exclude_from_commission: bool = false;
        pub our_ref: String, [min_length(1), max_length(64)];
        /// Blank means the server assigns `csv:<our_ref>`.
        pub our_barcode: TidyText = Cleaned(None), [max_length(64)];
        pub name: String, [min_length(1)];
        pub design: String, [min_length(1)];
        /// Deprecated: the label is derived from colour name and main material. Used only while
        /// the SKU has neither; a create with none of the three stores "-".
        pub fabric: Option<String> = None, [min_length(1), max_length(255)];
        pub supplier_ref: Option<String> = None, [max_length(64)];
        /// Deprecated: a name resolved to an existing top-level category. Send category_id.
        pub category: Patch<String>, [max_length(64)];
        pub category_id: Patch<Uuid>;
        pub subcategory_id: Option<Uuid> = None;
        /// What customers read beside the swatch ("Oat").
        pub colour_name: TidyText = Cleaned(None), [max_length(64)];
        pub main_material_id: Option<Uuid> = None;
        /// The other materials, in display order.
        pub other_material_ids: Vec<Uuid> = Vec::new() => factory, [max_length(20)];
        pub sell_multiple: StrictInt = StrictInt(1), [ge(1), le(MOST_SOLD_TOGETHER)];
        /// Omitted: the smallest valid minimum, which is the sell multiple.
        pub min_sell_qty: Option<StrictInt> = None, [ge(1), le(MOST_SOLD_TOGETHER)];
        pub reorder_min: Option<i32> = None, [ge(1)];
        pub order_up_to: Option<i32> = None, [ge(1)];
        pub do_not_reorder: bool = false;
        pub opening_location_id: Option<Uuid> = None;
        pub opening_qty: Option<Quantity> = None, [gt(0)];
        pub opening_unit_cost_zar: Option<Decimal> = None, [gt(0)];
        pub opening_date: Option<NaiveDate> = None;
        pub carton_count: i32 = 1, [ge(1)];
        /// Finish colour as #rrggbb. Blank clears it.
        pub swatch_hex: LowerText = Cleaned(None), [matches_pattern(COLOUR_CODE, is_colour_code)];
    }
    check opening_fields_together
}

fn opening_fields_together(body: &SkuCreate) -> Result<(), Fault> {
    let required = [
        body.opening_location_id.is_some(),
        body.opening_qty.is_some(),
        body.opening_unit_cost_zar.is_some(),
    ];
    let any = required.contains(&true) || body.opening_date.is_some();
    if any && required.contains(&false) {
        return Err(Fault::value_error(
            "opening_location_id, opening_qty, and opening_unit_cost_zar \
             are required when any opening field is set",
        ));
    }
    Ok(())
}

impl From<SkuCreate> for NewSku {
    fn from(body: SkuCreate) -> Self {
        let opening = body
            .opening_location_id
            .zip(body.opening_qty)
            .zip(body.opening_unit_cost_zar);
        Self {
            our_barcode: body.our_barcode.0,
            supplier_ref: body.supplier_ref,
            is_sellable: body.is_sellable,
            till_no_stock_required: body.till_no_stock_required,
            exclude_from_commission: body.exclude_from_commission,
            carton_count: body.carton_count,
            swatch_hex: body.swatch_hex.0,
            details: SkuDetails {
                width_cm: body.width_cm,
                depth_cm: body.depth_cm,
                height_cm: body.height_cm,
                diameter_cm: body.diameter_cm,
                notes: body.notes,
                piece_count: body.piece_count.and_then(strict_i32),
            },
            catalogue: CatalogueChange {
                category: body.category.into_option(),
                category_id: body.category_id.into_option(),
                subcategory_id: Some(body.subcategory_id),
                colour_name: Some(body.colour_name.0),
                main_material_id: Some(body.main_material_id),
                other_material_ids: Some(body.other_material_ids),
                fabric: Some(body.fabric),
                design: Some(Some(body.design)),
                sell_multiple: Some(strict_i32(body.sell_multiple)),
                min_sell_qty: Some(body.min_sell_qty.and_then(strict_i32)),
                reorder_min: Some(body.reorder_min),
                order_up_to: Some(body.order_up_to),
                do_not_reorder: Some(Some(body.do_not_reorder)),
            },
            opening: opening.map(|((location_id, qty), unit_cost_zar)| OpeningStock {
                location_id,
                qty: qty.0,
                unit_cost_zar,
                date: body.opening_date,
            }),
            ..Self::new(body.our_ref, body.name, "")
        }
    }
}

input! {
    #[derive(Debug)]
    pub struct SkuUpdate {
        pub width_cm: Patch<Decimal>, [digits(8, 2), gt(0)];
        pub depth_cm: Patch<Decimal>, [digits(8, 2), gt(0)];
        pub height_cm: Patch<Decimal>, [digits(8, 2), gt(0)];
        pub diameter_cm: Patch<Decimal>, [digits(8, 2), gt(0)];
        pub notes: Patch<String>, [max_length(4000)];
        pub piece_count: Patch<StrictInt>, [ge(1), le(MOST_PIECES)];
        pub is_sellable: Patch<bool>;
        pub till_no_stock_required: Patch<bool>;
        pub exclude_from_commission: Patch<bool>;
        pub storefront_hidden: Patch<bool>;
        pub our_ref: Patch<String>, [min_length(1), max_length(64)];
        pub our_barcode: Patch<String>, [min_length(1), max_length(64)];
        pub name: Patch<String>, [min_length(1)];
        pub design: Patch<String>, [min_length(1)];
        /// Deprecated, see SkuCreate.fabric.
        pub fabric: Patch<String>, [min_length(1), max_length(255)];
        /// Deprecated, see SkuCreate.category. Null clears the category.
        pub category: Patch<String>, [max_length(64)];
        pub category_id: Patch<Uuid>;
        pub subcategory_id: Patch<Uuid>;
        pub colour_name: Patch<TidyText>, [max_length(64)];
        pub main_material_id: Patch<Uuid>;
        pub other_material_ids: Patch<Vec<Uuid>>, [max_length(20)];
        pub sell_multiple: Patch<StrictInt>, [ge(1), le(MOST_SOLD_TOGETHER)];
        pub min_sell_qty: Patch<StrictInt>, [ge(1), le(MOST_SOLD_TOGETHER)];
        pub order_up_to: Patch<i32>, [ge(1)];
        pub do_not_reorder: Patch<bool>;
        pub preferred_supplier_id: Patch<Uuid>;
        pub lead_time_days: Patch<i32>, [ge(0)];
        pub made_to_order_capacity: Patch<i32>, [ge(0)];
        pub made_to_order_lead_time_min_days: Patch<i32>, [ge(1)];
        pub made_to_order_lead_time_max_days: Patch<i32>, [ge(1)];
        pub made_to_order_expires_at: Patch<DateInput>;
        pub reorder_min: Patch<i32>, [ge(1)];
        pub supplier_ref: Patch<String>, [max_length(64)];
        pub stockist_ex_vat: Patch<Decimal>;
        pub stockist_inc_vat: Patch<Decimal>;
        pub wholesale_ex_vat: Patch<Decimal>;
        pub wholesale_inc_vat: Patch<Decimal>;
        pub decorator_ex_vat: Patch<Decimal>;
        pub decorator_inc_vat: Patch<Decimal>;
        pub retail_ex_vat: Patch<Decimal>;
        pub retail_inc_vat: Patch<Decimal>;
        pub carton_count: Patch<i32>, [ge(1)];
        pub swatch_hex: Patch<LowerText>, [matches_pattern(COLOUR_CODE, is_colour_code)];
    }
    strict
}

fn strict(value: Patch<StrictInt>) -> Option<Option<i32>> {
    value.into_option().map(|value| value.and_then(strict_i32))
}

fn expiry(value: DateInput) -> OfferExpiry {
    match value {
        DateInput::Naive(_) => OfferExpiry::WithoutTimezone,
        DateInput::Aware(_) => OfferExpiry::At(UtcTimestamp(value.to_utc())),
    }
}

fn price(ex_vat: Patch<Decimal>, inc_vat: Patch<Decimal>) -> PriceChange {
    PriceChange {
        ex_vat: ex_vat.into_option(),
        inc_vat: inc_vat.into_option(),
    }
}

impl From<SkuUpdate> for SkuChange {
    fn from(body: SkuUpdate) -> Self {
        Self {
            is_sellable: body.is_sellable.into_option(),
            till_no_stock_required: body.till_no_stock_required.into_option(),
            exclude_from_commission: body.exclude_from_commission.into_option(),
            storefront_hidden: body.storefront_hidden.into_option(),
            our_ref: body.our_ref.into_option(),
            our_barcode: body.our_barcode.into_option(),
            name: body.name.into_option(),
            catalogue: CatalogueChange {
                category: body.category.into_option(),
                category_id: body.category_id.into_option(),
                subcategory_id: body.subcategory_id.into_option(),
                colour_name: body.colour_name.cleaned(),
                main_material_id: body.main_material_id.into_option(),
                other_material_ids: body
                    .other_material_ids
                    .into_option()
                    .map(Option::unwrap_or_default),
                fabric: body.fabric.into_option(),
                design: body.design.into_option(),
                sell_multiple: strict(body.sell_multiple),
                min_sell_qty: strict(body.min_sell_qty),
                reorder_min: body.reorder_min.into_option(),
                order_up_to: body.order_up_to.into_option(),
                do_not_reorder: body.do_not_reorder.into_option(),
            },
            swatch_hex: body.swatch_hex.cleaned(),
            preferred_supplier_id: body.preferred_supplier_id.into_option(),
            lead_time_days: body.lead_time_days.into_option(),
            offer: OfferChange {
                capacity: body.made_to_order_capacity.into_option(),
                lead_time_min_days: body.made_to_order_lead_time_min_days.into_option(),
                lead_time_max_days: body.made_to_order_lead_time_max_days.into_option(),
                expires_at: body
                    .made_to_order_expires_at
                    .into_option()
                    .map(|value| value.map(expiry)),
            },
            supplier_ref: body.supplier_ref.into_option(),
            width_cm: body.width_cm.into_option(),
            depth_cm: body.depth_cm.into_option(),
            height_cm: body.height_cm.into_option(),
            diameter_cm: body.diameter_cm.into_option(),
            notes: body.notes.into_option(),
            piece_count: strict(body.piece_count),
            carton_count: body.carton_count.into_option(),
            prices: PriceChanges {
                stockist: price(body.stockist_ex_vat, body.stockist_inc_vat),
                wholesale: price(body.wholesale_ex_vat, body.wholesale_inc_vat),
                decorator: price(body.decorator_ex_vat, body.decorator_inc_vat),
                retail: price(body.retail_ex_vat, body.retail_inc_vat),
            },
        }
    }
}

input! {
    #[derive(Debug, Default)]
    pub struct SkuPricePreviewChanges {
        pub stockist_ex_vat: Patch<Decimal>, [digits(12, 2), ge(0)];
        pub wholesale_ex_vat: Patch<Decimal>, [digits(12, 2), ge(0)];
        pub decorator_ex_vat: Patch<Decimal>, [digits(12, 2), ge(0)];
        pub retail_inc_vat: Patch<Decimal>, [digits(13, 2), ge(0)];
    }
    strict
}

input! {
    #[derive(Debug)]
    pub struct SkuPricePreviewRequest {
        pub classification: PriceClassification;
        pub quantity: StrictInt, [ge(1), le(999)];
        pub price_changes: SkuPricePreviewChanges = SkuPricePreviewChanges::default() => factory;
    }
    strict
}

input! {
    #[derive(Debug)]
    pub struct SkuPhotoForm {}
}

impl FormFields for SkuPhotoForm {
    const REQUIRED_FILES: &'static [&'static str] = &["photo"];
}

/// The form as the OpenAPI document shows it.
#[derive(ToSchema)]
#[allow(dead_code)] // Read by the document only.
struct SkuPhotoBody {
    #[schema(value_type = String, format = Binary)]
    photo: Vec<u8>,
}

input! {
    #[derive(Debug)]
    pub struct SkuBomLineWrite {
        pub component_sku_id: Uuid;
        pub qty: Decimal, [digits(14, 4), gt(0)];
    }
}

input! {
    #[derive(Debug)]
    pub struct SkuBomReplace {
        pub lines: Vec<SkuBomLineWrite>;
    }
}

input! {
    #[derive(Debug)]
    pub struct SkuSupplierPriceWrite {
        pub supplier_id: Uuid;
        pub supplier_sku: Option<String> = None, [max_length(128)];
        /// Ignored (kept as stored) when null and the caller cannot see costs.
        pub latest_price: Option<Decimal> = None, [digits(18, 4), ge(0)];
        pub fixed_price: Option<Decimal> = None, [digits(18, 4), ge(0)];
        pub min_order_qty: Option<StrictInt> = None, [ge(1), le(1_000_000)];
        pub pack_multiple: Option<StrictInt> = None, [ge(1), le(1_000_000)];
    }
    strict
}

input! {
    #[derive(Debug)]
    pub struct SkuSupplierPricesReplace {
        pub rows: Vec<SkuSupplierPriceWrite>, [max_length(50)];
    }
    strict
}

impl From<SkuSupplierPriceWrite> for SupplierPriceWrite {
    fn from(row: SkuSupplierPriceWrite) -> Self {
        Self {
            supplier_id: row.supplier_id,
            supplier_sku: row.supplier_sku,
            latest_price: row.latest_price,
            fixed_price: row.fixed_price,
            min_order_qty: row.min_order_qty.and_then(strict_i32),
            pack_multiple: row.pack_multiple.and_then(strict_i32),
        }
    }
}

// Responses.

/// A page when a limit was asked for, else every SKU.
#[derive(Debug, Serialize, ToSchema)]
#[serde(untagged)]
enum SkuList {
    All(Vec<SkuResponse>),
    Page(SkuListPage),
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SkuPricePreviewResponse {
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub vat_rate: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub unit_ex_vat: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub subtotal_ex_vat: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub vat_amount: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub total_inc_vat: Decimal,
    #[schema(value_type = PreviewedPrice)]
    pub source: &'static str,
}

impl From<PricePreview> for SkuPricePreviewResponse {
    fn from(preview: PricePreview) -> Self {
        Self {
            vat_rate: preview.vat_rate,
            unit_ex_vat: preview.unit_ex_vat,
            subtotal_ex_vat: preview.amounts.ex_vat,
            vat_amount: preview.amounts.vat,
            total_inc_vat: preview.amounts.inc_vat,
            source: preview.source,
        }
    }
}

// Routes.

#[utoipa::path(tag = "skus", params(SkuListQuery), responses((status = 200, body = inline(SkuList))))]
#[get("/api/v1/skus")]
async fn list_skus(staff: Staff, query: Query<SkuListQuery>) -> Reply {
    let found = staff
        .run(Require::STAFF, query, |tx, query| {
            Ok(match query.split() {
                (filter, None, _) => SkuList::All(skus::list(tx, &filter)?),
                (filter, Some(limit), offset) => {
                    SkuList::Page(skus::page(tx, &filter, limit, offset)?)
                }
            })
        })
        .await?;
    ok(found)
}

#[utoipa::path(tag = "skus", params(SkuLabelQuery), responses((status = 200, body = Vec<SkuLabel>)))]
#[get("/api/v1/skus/labels")]
async fn list_sku_labels(staff: Staff, query: Query<SkuLabelQuery>) -> Reply {
    ok(staff
        .run(Require::STAFF, query, |tx, query| {
            skus::list_labels(tx, not_blank(query.q).as_deref(), query.limit)
        })
        .await?)
}

#[utoipa::path(tag = "skus", params(SkuOptionQuery), responses((status = 200, body = Vec<SkuOption>)))]
#[get("/api/v1/skus/options")]
async fn list_sku_options(staff: Staff, query: Query<SkuOptionQuery>) -> Reply {
    ok(staff
        .run(Require::STAFF, query, |tx, query| {
            let lifecycle = match query.lifecycle {
                SkuOptionLifecycle::Active => Lifecycle::Active,
                SkuOptionLifecycle::All => Lifecycle::All,
            };
            skus::list_options(tx, lifecycle, query.our_barcode.as_deref())
        })
        .await?)
}

#[utoipa::path(tag = "skus", params(SkuListQuery), responses((status = 200, body = SkuUnitCostPage)))]
#[get("/api/v1/skus/unit-costs")]
async fn list_sku_unit_costs(staff: Staff, query: Query<SkuListQuery>) -> Reply {
    ok(staff
        .run(Require::STAFF, query, |tx, query| {
            let (filter, limit, offset) = query.split();
            skus::unit_costs(tx, &filter, limit, offset)
        })
        .await?)
}

#[utoipa::path(tag = "skus", responses((status = 201, body = SkuResponse)))]
#[post("/api/v1/skus")]
async fn create_sku(staff: Staff, body: Json<SkuCreate>) -> Reply {
    created(
        staff
            .run(Require::CATALOGUE_MUTATE, body, |tx, body| {
                let user_id = tx.user_id()?;
                skus::create(tx, &body.into(), user_id)
            })
            .await?,
    )
}

#[utoipa::path(tag = "skus", responses((status = 200, body = SkuResponse)))]
#[get("/api/v1/skus/{sku_id}")]
async fn get_sku(staff: Staff, sku_id: Path<Uuid>) -> Reply {
    ok(staff.run(Require::STAFF, sku_id, skus::get).await?)
}

#[utoipa::path(tag = "skus", responses((status = 200, body = SkuPricePreviewResponse)))]
#[post("/api/v1/skus/{sku_id}/price-preview")]
async fn preview_sku_price(
    staff: Staff,
    sku_id: Path<Uuid>,
    body: Json<SkuPricePreviewRequest>,
) -> Reply {
    let preview = staff
        .run(Require::STAFF, (sku_id, body), |tx, (sku_id, body)| {
            let ex_vat = |value: Patch<Decimal>| price(value, Patch::Unset);
            let prices = PriceChanges {
                stockist: ex_vat(body.price_changes.stockist_ex_vat),
                wholesale: ex_vat(body.price_changes.wholesale_ex_vat),
                decorator: ex_vat(body.price_changes.decorator_ex_vat),
                retail: price(Patch::Unset, body.price_changes.retail_inc_vat),
            };
            // At most 999.
            let quantity = strict_i32(body.quantity).unwrap_or_default();
            skus::price_preview(tx, sku_id, body.classification, quantity, &prices)
        })
        .await?;
    ok(SkuPricePreviewResponse::from(preview))
}

#[utoipa::path(tag = "skus", responses((status = 200, body = SkuResponse)))]
#[patch("/api/v1/skus/{sku_id}")]
async fn update_sku(staff: Staff, sku_id: Path<Uuid>, body: Json<SkuUpdate>) -> Reply {
    ok(staff
        .run(
            Require::CATALOGUE_MUTATE,
            (sku_id, body),
            |tx, (sku_id, body)| skus::update(tx, sku_id, &body.into()),
        )
        .await?)
}

#[utoipa::path(tag = "skus", responses((status = 204)))]
#[delete("/api/v1/skus/{sku_id}")]
async fn delete_sku(staff: Staff, sku_id: Path<Uuid>) -> Reply {
    staff
        .run(Require::CATALOGUE_MUTATE, sku_id, skus::delete)
        .await?;
    no_content()
}

#[utoipa::path(
    tag = "skus",
    request_body(content = SkuPhotoBody, content_type = "multipart/form-data"),
    responses((status = 200, body = SkuResponse))
)]
#[post("/api/v1/skus/{sku_id}/photo")]
async fn upload_sku_photo(
    staff: Staff,
    request: HttpRequest,
    sku_id: Path<Uuid>,
    payload: actix_web::web::Payload,
) -> Reply {
    let (upload, form) =
        photo_form::<SkuPhotoForm>(&request, payload, Require::CATALOGUE_MUTATE).await?;
    let (id, data, upload) = staff
        .run(
            Require::CATALOGUE_MUTATE,
            (sku_id, form),
            move |tx, (id, (_, mut files))| {
                skus::check_photo_upload(tx, id)?;
                let data = files
                    .take("photo")
                    .map(|file| file.data)
                    .unwrap_or_default();
                if data.is_empty() {
                    return Err(Error::validation("Photo file is required"));
                }
                Ok((id, data, upload))
            },
        )
        .await?;
    let decoder = photo_decoder(&request).await?;
    let (jpeg, upload) = blocking(move || {
        let jpeg = decoder
            .resize_with_reserve(&data, UPLOAD_LONGEST_EDGE, data.capacity() - data.len())
            .map_err(|_| {
                Error::validation("That file isn't a readable image. Use a JPEG, PNG, or WebP.")
            })?;
        Ok((jpeg, upload))
    })
    .await?;
    // Permissions and archive/gallery state can change while the body is being decoded.
    let staff = Staff::extract(&request).await?;
    ok(staff
        .run_photo_write(
            Require::CATALOGUE_MUTATE,
            move |tx| skus::lock_photo_upload(tx, id),
            move |tx, sku| {
                let _admitted = upload;
                skus::save_photo(tx, sku, &jpeg)
            },
        )
        .await?)
}

#[utoipa::path(tag = "skus", params(SkuPhotoQuery), responses((status = 200, body = inline(BinaryDownload), content_type = "image/jpeg")))]
#[get("/api/v1/skus/{sku_id}/photo")]
async fn get_sku_photo(
    staff: Staff,
    request: HttpRequest,
    sku_id: Path<Uuid>,
    query: Query<SkuPhotoQuery>,
) -> Reply {
    let admitted = admit_photo_read(&request)?;
    let (image, admitted) = staff
        .run(
            Require::STAFF,
            (sku_id, query),
            move |tx, (sku_id, query)| {
                let photos = skus::photos(tx, sku_id)?.unwrap_or_default();
                let slot = usize::try_from(query.slot - 1).unwrap_or_default();
                Ok((
                    StoredImage {
                        tenant: tx.team_id()?,
                        storage_key: photos.slots().get(slot).map(|key| (*key).to_owned()),
                        not_found: "SKU photo not found",
                        size: query.size,
                        immutable: query.v == photos.version(),
                    },
                    admitted,
                ))
            },
        )
        .await?;
    stored_image_admitted(&request, image, admitted).await
}

#[utoipa::path(tag = "skus", responses((status = 200, body = Vec<BomLine>)))]
#[get("/api/v1/skus/{sku_id}/bom")]
async fn get_sku_bom(staff: Staff, sku_id: Path<Uuid>) -> Reply {
    ok(staff.run(Require::STAFF, sku_id, sku_bom::list).await?)
}

#[utoipa::path(tag = "skus", responses((status = 200, body = Vec<BomLine>)))]
#[put("/api/v1/skus/{sku_id}/bom")]
async fn replace_sku_bom(staff: Staff, sku_id: Path<Uuid>, body: Json<SkuBomReplace>) -> Reply {
    ok(staff
        .run(
            Require::CATALOGUE_MUTATE,
            (sku_id, body),
            |tx, (sku_id, body)| {
                let components: Vec<Component> = body
                    .lines
                    .iter()
                    .map(|line| Component {
                        sku_id: line.component_sku_id,
                        qty: line.qty,
                    })
                    .collect();
                sku_bom::replace(tx, sku_id, &components)
            },
        )
        .await?)
}

#[utoipa::path(tag = "skus", responses((status = 200, body = SkuOverviewResponse)))]
#[get("/api/v1/skus/{sku_id}/overview")]
async fn get_sku_overview(staff: Staff, sku_id: Path<Uuid>) -> Reply {
    ok(staff.run(Require::STAFF, sku_id, sku_overview::get).await?)
}

#[utoipa::path(tag = "skus", responses((status = 200, body = Vec<SkuSupplierPriceResponse>)))]
#[get("/api/v1/skus/{sku_id}/supplier-prices")]
async fn list_sku_supplier_prices(staff: Staff, sku_id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::STAFF, sku_id, sku_supplier_prices::list)
        .await?)
}

#[utoipa::path(tag = "skus", responses((status = 200, body = Vec<SkuSupplierPriceResponse>)))]
#[put("/api/v1/skus/{sku_id}/supplier-prices")]
async fn replace_sku_supplier_prices(
    staff: Staff,
    sku_id: Path<Uuid>,
    body: Json<SkuSupplierPricesReplace>,
) -> Reply {
    ok(staff
        .run(
            Require::CATALOGUE_MUTATE,
            (sku_id, body),
            |tx, (sku_id, body)| {
                let rows: Vec<SupplierPriceWrite> = body.rows.into_iter().map(Into::into).collect();
                sku_supplier_prices::replace(tx, sku_id, &rows)
            },
        )
        .await?)
}
