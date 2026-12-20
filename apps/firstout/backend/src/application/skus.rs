//! Products: reading, creating and editing them.

use rust_decimal::Decimal;
use uuid::Uuid;

use super::{inventory, sku_classification, stock_movements, team_settings::current_vat_rate};
use crate::{
    domain::{
        cost_audit::UnitCostAuditSource,
        customers::PriceClassification,
        error::{Error, Found, Result},
        location_stock::{priced_stock_total, sku_average_cost_text},
        money::{cents, divide},
        party_archive::assert_supplier_active,
        permissions::STOCK_COST_VIEW,
        pricing::resolve_classification_price,
        sale_line_pricing::{LineAmounts, line_amounts},
        sku_changes::{
            CatalogueChange, CatalogueLists, NewSku, PriceChanges, SkuChange, csv_style_barcode,
        },
        sku_classification::DUPLICATE_FINISH_MESSAGE,
        skus::{
            Lifecycle, PhotoKeys, Sku, SkuFilter, SkuLabel, SkuListPage, SkuOption, SkuResponse,
            SkuSurroundings, SkuUnitCostItem, SkuUnitCostPage,
        },
        stock_movements::{Place, Reason},
        stored_files::content_digest,
        time::UtcTimestamp,
        vat::ex_to_inc,
    },
    infrastructure::{
        db::{
            IntegrityViolation, OnIntegrity, Tx, cost_audit, location_stock, locations, sku_bom,
            skus, suppliers,
        },
        storage::already_exists,
    },
};

/// The lock order for archiving, kit changes and new business: the business's row first, then
/// the SKUs by ID. The first lock also covers kit lines that do not exist yet.
///
/// With no IDs it takes the first lock only. Returns the SKUs as they are now; use these, not
/// ones read before the lock.
pub fn lock(tx: &mut Tx<'_>, ids: &[Uuid]) -> Result<Vec<Sku>> {
    let team_id = tx.team_id()?;
    skus::lock_catalogue(tx, team_id)?;
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    Ok(skus::lock_by_ids(tx, team_id, ids)?)
}

/// The one SKU of a request that edits it.
pub(super) fn lock_one(tx: &mut Tx<'_>, id: Uuid) -> Result<Sku> {
    lock(tx, &[id])?.pop().found("SKU not found")
}

pub(super) fn find(tx: &mut Tx<'_>, id: Uuid) -> Result<Sku> {
    let team_id = tx.team_id()?;
    skus::by_id(tx, team_id, id)?.found("SKU not found")
}

/// Assigns the committed supplier of an existing PO to its newly created SKU. An archived
/// supplier remains valid on that order. The caller must pass the SKU read under `lock`.
pub(super) fn retain_purchase_order_supplier(
    tx: &mut Tx<'_>,
    before: &Sku,
    supplier_id: Uuid,
) -> Result<()> {
    let mut changed = before.clone();
    changed.preferred_supplier_id = Some(supplier_id);
    let now = tx.now();
    skus::save(tx, before, &changed, now)?;
    Ok(())
}

// Reading.

/// SKUs as the catalogue answers with them, in the order given. Nine queries however many.
/// Costs are shown to a colleague with `stock.cost.view` only.
pub fn responses(tx: &mut Tx<'_>, found: Vec<Sku>) -> Result<Vec<SkuResponse>> {
    if found.is_empty() {
        return Ok(Vec::new());
    }
    let team_id = tx.team_id()?;
    let ids: Vec<Uuid> = found.iter().map(|sku| sku.id).collect();
    let supplier_ids: Vec<Uuid> = found
        .iter()
        .filter_map(|sku| sku.preferred_supplier_id)
        .collect();
    let other_materials = skus::other_materials(tx, team_id, &ids)?;
    let shows_cost = tx.may(STOCK_COST_VIEW);
    let mut average_costs = std::collections::HashMap::new();
    let mut average_cost_texts = std::collections::HashMap::new();
    for (sku_id, rows) in location_stock::on_hand_cost_pairs(tx, &ids)? {
        let (quantity, value) = priced_stock_total(rows);
        if let Some(cost) = divide(value, quantity) {
            average_costs.insert(sku_id, cost);
        }
        if shows_cost && let Some(text) = sku_average_cost_text(value, quantity) {
            average_cost_texts.insert(sku_id, text);
        }
    }
    let around = SkuSurroundings {
        vat_rate: current_vat_rate(tx)?,
        shows_cost,
        landed_costs: cost_audit::latest_landed_costs(tx, &ids)?,
        average_costs,
        average_cost_texts,
        supplier_names: suppliers::names_by_ids(tx, &supplier_ids)?,
        kits: sku_bom::kits(tx, team_id, Some(&ids))?,
        categories: sku_classification::categories_by_id(
            tx,
            found
                .iter()
                .flat_map(|sku| [sku.category_id, sku.subcategory_id]),
        )?,
        materials: sku_classification::materials_by_id(
            tx,
            found
                .iter()
                .map(|sku| sku.main_material_id)
                .chain(other_materials.values().flatten().copied().map(Some)),
        )?,
        other_materials,
    };
    let found = found.into_iter();
    Ok(found.map(|sku| SkuResponse::new(sku, &around)).collect())
}

fn response(tx: &mut Tx<'_>, sku: Sku) -> Result<SkuResponse> {
    responses(tx, vec![sku])?.pop().found("SKU not found")
}

pub fn list(tx: &mut Tx<'_>, filter: &SkuFilter) -> Result<Vec<SkuResponse>> {
    let team_id = tx.team_id()?;
    let found = skus::list_all(tx, team_id, filter)?;
    responses(tx, found)
}

pub fn page(tx: &mut Tx<'_>, filter: &SkuFilter, limit: i64, offset: i64) -> Result<SkuListPage> {
    let team_id = tx.team_id()?;
    let (found, total) = skus::list_page(tx, team_id, filter, limit, offset)?;
    Ok(SkuListPage {
        items: responses(tx, found)?,
        total,
        categories: skus::list_categories(tx, team_id, filter.lifecycle)?,
    })
}

pub fn get(tx: &mut Tx<'_>, id: Uuid) -> Result<SkuResponse> {
    let sku = find(tx, id)?;
    response(tx, sku)
}

/// In no particular order.
pub fn list_by_ids(tx: &mut Tx<'_>, ids: &[Uuid]) -> Result<Vec<SkuResponse>> {
    let team_id = tx.team_id()?;
    let found = skus::list_by_ids(tx, team_id, ids)?;
    responses(tx, found)
}

pub fn list_labels(tx: &mut Tx<'_>, q: Option<&str>, limit: Option<i64>) -> Result<Vec<SkuLabel>> {
    let team_id = tx.team_id()?;
    Ok(skus::list_labels(tx, team_id, q, limit)?)
}

pub fn list_options(
    tx: &mut Tx<'_>,
    lifecycle: Lifecycle,
    our_barcode: Option<&str>,
) -> Result<Vec<SkuOption>> {
    let team_id = tx.team_id()?;
    let rows = skus::list_options(tx, team_id, lifecycle, our_barcode)?;
    let kits = sku_bom::kits(tx, team_id, None)?;
    let vat_rate = current_vat_rate(tx)?;
    let options = rows.into_iter().map(|row| {
        let photo_version = PhotoKeys::from(row.photos).version();
        SkuOption {
            is_kit: kits.contains(&row.id),
            id: row.id,
            our_ref: row.our_ref,
            our_barcode: row.our_barcode,
            name: row.name,
            fabric: row.fabric,
            category: row.category,
            supplier_ref: row.supplier_ref,
            preferred_supplier_id: row.preferred_supplier_id,
            is_archived: row.is_archived,
            is_sellable: row.is_sellable,
            till_no_stock_required: row.till_no_stock_required,
            exclude_from_commission: row.exclude_from_commission,
            sell_multiple: row.sell_multiple,
            min_sell_qty: row.min_sell_qty,
            stockist_ex_vat: row.stockist_ex_vat,
            wholesale_ex_vat: row.wholesale_ex_vat,
            decorator_ex_vat: row.decorator_ex_vat,
            retail_ex_vat: row.retail_ex_vat.map(cents),
            retail_inc_vat: row.retail_ex_vat.map(|ex| ex_to_inc(ex, vat_rate)),
            has_photo: photo_version.is_some(),
            photo_version,
        }
    });
    Ok(options.collect())
}

/// Every SKU of the filter for no limit.
pub fn unit_costs(
    tx: &mut Tx<'_>,
    filter: &SkuFilter,
    limit: Option<i64>,
    offset: i64,
) -> Result<SkuUnitCostPage> {
    let team_id = tx.team_id()?;
    let (ids, total) = skus::list_ids(tx, team_id, filter, limit, offset)?;
    let costs = inventory::unit_costs(tx, &ids)?;
    let items = ids.into_iter().map(|sku_id| SkuUnitCostItem {
        sku_id,
        unit_cost_zar: costs.get(&sku_id).copied().flatten(),
    });
    Ok(SkuUnitCostPage {
        items: items.collect(),
        total,
    })
}

/// `None` when there is no such SKU.
pub fn photos(tx: &mut Tx<'_>, id: Uuid) -> Result<Option<PhotoKeys>> {
    let team_id = tx.team_id()?;
    Ok(skus::photos(tx, team_id, id)?)
}

/// What a customer of a classification would pay with prices that are not saved yet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PricePreview {
    pub vat_rate: Decimal,
    pub unit_ex_vat: Decimal,
    pub amounts: LineAmounts,
    /// Which catalogue price it is, see `ResolvedUnitPrice`.
    pub source: &'static str,
}

pub fn price_preview(
    tx: &mut Tx<'_>,
    id: Uuid,
    classification: PriceClassification,
    quantity: i32,
    prices: &PriceChanges,
) -> Result<PricePreview> {
    let mut sku = find(tx, id)?;
    let vat_rate = current_vat_rate(tx)?;
    prices.apply(&mut sku, vat_rate)?;
    let is_sent = prices.retail.ex_vat.is_some() || prices.retail.inc_vat.is_some();
    if is_sent
        && sku
            .retail_ex_vat
            .is_some_and(|price| cents(price) > MOST_RETAIL)
    {
        return Err(Error::validation(
            "Retail price exceeds the maximum supported price",
        ));
    }
    let resolved = resolve_classification_price(&sku, classification)?;
    let unit_ex_vat = cents(resolved.unit_ex_vat);
    Ok(PricePreview {
        vat_rate,
        unit_ex_vat,
        amounts: line_amounts(unit_ex_vat, quantity, None, vat_rate),
        source: resolved.source,
    })
}

/// 9 999 999 999.99, the most an invoice line holds.
const MOST_RETAIL: Decimal = Decimal::from_parts(3_567_587_327, 232, 0, false, 2);

// Writing.

fn ref_taken() -> Error {
    Error::conflict("A SKU with this our_ref already exists")
}

fn barcode_taken() -> Error {
    Error::conflict("A SKU with this our_barcode already exists")
}

/// What another request took between the checks and the insert.
fn taken_meanwhile(violation: &IntegrityViolation) -> Error {
    let text = violation.text.to_lowercase();
    if text.contains("design") && text.contains("fabric") {
        Error::conflict(DUPLICATE_FINISH_MESSAGE)
    } else if text.contains("our_barcode") {
        barcode_taken()
    } else if text.contains("our_ref") {
        ref_taken()
    } else {
        Error::conflict("SKU already exists")
    }
}

/// Creates a SKU, with its opening stock when given. `user_id` is who the cost history names.
pub fn create(tx: &mut Tx<'_>, new: &NewSku, user_id: Uuid) -> Result<SkuResponse> {
    let sku = insert(tx, new, user_id)?;
    response(tx, sku)
}

/// Purchasing next assigns the SKU in a separate transaction, after the creation response.
pub(super) fn create_and_reload(tx: &mut Tx<'_>, new: &NewSku, user: Uuid) -> Result<SkuResponse> {
    let id = insert(tx, new, user)?.id;
    tx.checkpoint()?;
    reload_written_sku(tx, id)
}

fn reload_written_sku(tx: &mut Tx<'_>, id: Uuid) -> Result<SkuResponse> {
    let team = tx.team_id()?;
    let sku = skus::by_id(tx, team, id)?
        .ok_or_else(|| Error::internal("Written SKU could not be reloaded"))?;
    response(tx, sku)
}

fn insert(tx: &mut Tx<'_>, new: &NewSku, user_id: Uuid) -> Result<Sku> {
    let team_id = tx.team_id()?;
    let our_barcode = match &new.our_barcode {
        Some(our_barcode) => our_barcode.clone(),
        None => free_barcode(tx, &new.our_ref)?,
    };
    if skus::by_our_ref(tx, team_id, &new.our_ref)?.is_some() {
        return Err(ref_taken());
    }
    if skus::by_our_barcode(tx, team_id, &our_barcode)?.is_some() {
        return Err(barcode_taken());
    }
    if let Some(opening) = &new.opening {
        let location = locations::by_id(tx, team_id, opening.location_id)?;
        if location.found("Location not found")?.is_archived {
            return Err(Error::conflict(
                "Cannot set opening stock at archived location",
            ));
        }
    }
    let mut sku = new.blank(Uuid::new_v4(), our_barcode, tx.now());
    let other_materials = apply_catalogue(tx, &mut sku, &new.catalogue, true)?;
    tx.recover_integrity(
        |tx| {
            let now = tx.now();
            skus::insert(tx, &sku)?;
            if let Some(material_ids) = &other_materials {
                skus::replace_other_materials(tx, team_id, sku.id, material_ids, now)?;
            }
            if let Some(opening) = &new.opening {
                let date = opening.date.unwrap_or_else(|| tx.today());
                let note = format!("Opening stock {date}");
                stock_movements::put_in(
                    tx,
                    Place::new(sku.id, opening.location_id),
                    opening.qty,
                    Some(opening.unit_cost_zar),
                    &Reason::new(user_id, UnitCostAuditSource::Opening, &note),
                )?;
            }
            Ok(())
        },
        |_, violation| Err(taken_meanwhile(violation)),
    )?;
    Ok(sku)
}

fn free_barcode(tx: &mut Tx<'_>, our_ref: &str) -> Result<String> {
    let team_id = tx.team_id()?;
    for attempt in 1..1000 {
        let barcode = csv_style_barcode(our_ref, attempt);
        if skus::by_our_barcode(tx, team_id, &barcode)?.is_none() {
            return Ok(barcode);
        }
    }
    Err(Error::conflict("Could not allocate a unique barcode"))
}

/// Writes category, materials, finish and rules to `sku`. Returns the other materials to
/// store when they change.
fn apply_catalogue(
    tx: &mut Tx<'_>,
    sku: &mut Sku,
    change: &CatalogueChange,
    is_new: bool,
) -> Result<Option<Vec<Uuid>>> {
    let team_id = tx.team_id()?;
    let named = match change.category_name() {
        Some(name) => sku_classification::category_by_name(tx, name, None)?,
        None => None,
    };
    let current_others = if is_new {
        Vec::new()
    } else {
        let mut stored = skus::other_materials(tx, team_id, &[sku.id])?;
        stored.remove(&sku.id).unwrap_or_default()
    };
    let sent_others = change.other_material_ids.iter().flatten().copied();
    let lists = CatalogueLists {
        categories: sku_classification::categories_by_id(
            tx,
            [
                named.as_ref().map(|category| category.id),
                change.category_id.flatten(),
                sku.category_id,
                change.subcategory_id.flatten(),
                sku.subcategory_id,
            ],
        )?,
        materials: sku_classification::materials_by_id(
            tx,
            [change.main_material_id.flatten(), sku.main_material_id]
                .into_iter()
                .chain(sent_others.map(Some)),
        )?,
        named,
    };
    let before = (sku.design.clone(), sku.fabric.to_lowercase());
    let other_materials = change.apply(sku, &current_others, &lists, is_new)?;
    if is_new || before != (sku.design.clone(), sku.fabric.to_lowercase()) {
        let holder = skus::by_design_and_finish(tx, team_id, &sku.design, &sku.fabric)?;
        if holder.is_some_and(|id| id != sku.id) {
            return Err(Error::conflict(DUPLICATE_FINISH_MESSAGE));
        }
    }
    Ok(other_materials)
}

/// For a field that may be left out of an edit and not cleared.
fn set<T: Clone>(
    field: &mut T,
    value: &Option<Option<T>>,
    refuse: impl Fn() -> Error,
) -> Result<()> {
    match value {
        None => Ok(()),
        Some(Some(value)) => {
            field.clone_from(value);
            Ok(())
        }
        Some(None) => Err(refuse()),
    }
}

/// Python stops on an assertion here, which is a 500.
fn unexpected_null(field: &'static str) -> impl Fn() -> Error {
    move || Error::internal(format!("{field} is null"))
}

fn not_null(field: &'static str) -> impl Fn() -> Error {
    move || Error::validation(format!("{field} must not be null"))
}

fn copy<T: Clone>(field: &mut T, value: &Option<T>) {
    if let Some(value) = value {
        field.clone_from(value);
    }
}

pub fn update(tx: &mut Tx<'_>, id: Uuid, change: &SkuChange) -> Result<SkuResponse> {
    let saved = save(tx, id, change)?;
    response(tx, saved)
}

pub(super) fn update_and_reload(
    tx: &mut Tx<'_>,
    id: Uuid,
    change: &SkuChange,
) -> Result<SkuResponse> {
    save(tx, id, change)?;
    tx.checkpoint()?;
    reload_written_sku(tx, id)
}

fn save(tx: &mut Tx<'_>, id: Uuid, change: &SkuChange) -> Result<Sku> {
    let before = lock_one(tx, id)?;
    if before.is_archived {
        return Err(Error::conflict("Restore the SKU before editing it"));
    }
    let team_id = tx.team_id()?;
    let mut sku = before.clone();
    set(
        &mut sku.is_sellable,
        &change.is_sellable,
        not_null("is_sellable"),
    )?;
    set(
        &mut sku.till_no_stock_required,
        &change.till_no_stock_required,
        not_null("till_no_stock_required"),
    )?;
    if change.till_no_stock_required == Some(Some(true))
        && !sku_bom::list_by_parent(tx, id)?.is_empty()
    {
        return Err(Error::conflict("Kits require stock at the till"));
    }
    set(
        &mut sku.exclude_from_commission,
        &change.exclude_from_commission,
        not_null("exclude_from_commission"),
    )?;
    set(
        &mut sku.storefront_hidden,
        &change.storefront_hidden,
        not_null("storefront_hidden"),
    )?;
    set(
        &mut sku.our_ref,
        &change.our_ref,
        unexpected_null("our_ref"),
    )?;
    if change.our_ref.is_some() {
        let holder = skus::by_our_ref(tx, team_id, &sku.our_ref)?;
        if holder.is_some_and(|holder| holder.id != id) {
            return Err(ref_taken());
        }
    }
    set(
        &mut sku.our_barcode,
        &change.our_barcode,
        unexpected_null("our_barcode"),
    )?;
    if change.our_barcode.is_some() {
        let holder = skus::by_our_barcode(tx, team_id, &sku.our_barcode)?;
        if holder.is_some_and(|holder| holder.id != id) {
            return Err(barcode_taken());
        }
    }
    set(&mut sku.name, &change.name, unexpected_null("name"))?;
    if change.catalogue.design == Some(None) {
        return Err(unexpected_null("design")());
    }
    let other_materials = apply_catalogue(tx, &mut sku, &change.catalogue, false)?;
    copy(&mut sku.swatch_hex, &change.swatch_hex);
    if let Some(supplier_id) = change.preferred_supplier_id {
        if let Some(supplier_id) = supplier_id {
            let supplier =
                suppliers::standing(tx, team_id, supplier_id)?.found("Supplier not found")?;
            if sku.preferred_supplier_id != Some(supplier_id) {
                assert_supplier_active(supplier.is_archived)?;
            }
        }
        sku.preferred_supplier_id = supplier_id;
    }
    copy(&mut sku.lead_time_days, &change.lead_time_days);
    let now = UtcTimestamp(tx.now().and_utc());
    change.offer.apply(&mut sku, now, Uuid::new_v4())?;
    copy(&mut sku.supplier_ref, &change.supplier_ref);
    copy(&mut sku.width_cm, &change.width_cm);
    copy(&mut sku.depth_cm, &change.depth_cm);
    copy(&mut sku.height_cm, &change.height_cm);
    copy(&mut sku.diameter_cm, &change.diameter_cm);
    copy(&mut sku.notes, &change.notes);
    copy(&mut sku.piece_count, &change.piece_count);
    set(
        &mut sku.carton_count,
        &change.carton_count,
        unexpected_null("carton_count"),
    )?;
    // Catalogue prices convert at the team's rate today (ADR 0003).
    let vat_rate = current_vat_rate(tx)?;
    change.prices.apply(&mut sku, vat_rate)?;

    let now = tx.now();
    if let Some(material_ids) = &other_materials {
        skus::replace_other_materials(tx, team_id, id, material_ids, now)?;
    }
    Ok(skus::save(tx, &before, &sku, now)?)
}

pub fn delete(tx: &mut Tx<'_>, id: Uuid) -> Result<()> {
    if lock_one(tx, id)?.is_archived {
        return Err(Error::conflict(
            "Archived SKUs are retained with their history; restore the SKU instead",
        ));
    }
    tx.unit_of_work(|tx| Ok(skus::delete(tx, id)?))
        .on_integrity(|| {
            Error::conflict("Cannot delete a SKU that has stock, orders, or sales history.")
        })
}

fn check_photo_target(sku: &Sku) -> Result<()> {
    if sku.is_archived {
        return Err(Error::conflict("Restore the SKU before editing its photo"));
    }
    if sku.gallery_photo_keys.is_some() {
        return Err(Error::conflict(
            "Replace the gallery through the curated catalogue import",
        ));
    }
    Ok(())
}

/// Rejects archived and curated-gallery targets before decoding, without keeping any locks.
pub fn check_photo_upload(tx: &mut Tx<'_>, id: Uuid) -> Result<()> {
    check_photo_target(&find(tx, id)?)
}

/// The target held across the final authorization and write.
pub fn lock_photo_upload(tx: &mut Tx<'_>, id: Uuid) -> Result<Sku> {
    lock_one(tx, id)
}

/// Rechecks the locked target before writing the prepared photo.
pub fn save_photo(tx: &mut Tx<'_>, before: Sku, jpeg: &[u8]) -> Result<SkuResponse> {
    check_photo_target(&before)?;
    let id = before.id;
    // The curated import names these files after their content.
    let digest = content_digest(jpeg);
    let is_digest = |key: &String| {
        let name = key.rsplit('/').next().unwrap_or(key);
        name.rsplit_once('.').map_or(name, |(stem, _)| stem) == digest
    };
    if before.photos().supplemental().any(is_digest) {
        return Err(Error::validation(
            "The primary photo must be distinct from the gallery photos",
        ));
    }
    let team_id = tx.team_id()?;
    let key = tx
        .ports()
        .storage
        .save(team_id, &format!("skus/{id}.jpg"), jpeg)
        .map_err(|error| {
            if already_exists(&error) {
                Error::conflict("SKU photo already exists")
            } else {
                error
            }
        })?;
    let sku = Sku {
        photo_storage_key: Some(key),
        ..before.clone()
    };
    let now = tx.now();
    let saved = skus::save(tx, &before, &sku, now)?;
    response(tx, saved)
}
