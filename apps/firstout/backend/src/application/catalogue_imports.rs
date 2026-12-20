use std::collections::{HashMap, HashSet};

use rust_decimal::Decimal;
use uuid::Uuid;

use super::{Tx, sku_classification, skus, stock_movements, stocktakes, team_settings};
use crate::{
    domain::{
        catalogue_imports::{
            CatalogueImportCommitResponse, CatalogueImportFilePreview,
            CatalogueImportPreviewResponse, CatalogueImportRowError, ImportFile, ImportUpload,
            InventoryRow, Parsed, SohRow, parse_inventory, parse_soh,
        },
        cost_audit::UnitCostAuditSource,
        error::{Error, Result},
        sku_changes::NewSku,
        sku_classification::{
            FABRIC_PLACEHOLDER, unknown_category_message, unknown_subcategory_message,
        },
        skus::Sku,
        stock_movements::{Place, Reason},
        vat::retail_inc_to_ex,
    },
    infrastructure::db::{catalogue_imports as queries, location_stock, skus as sku_rows},
};

struct Category {
    id: Uuid,
    name: String,
    subcategory: Option<Uuid>,
}

struct Checked {
    inventory: Parsed<InventoryRow>,
    soh: Option<Parsed<SohRow>>,
    errors: Vec<CatalogueImportRowError>,
    categories: HashMap<usize, Category>,
    existing: HashMap<String, Sku>,
}

pub fn preview(tx: &mut Tx<'_>, upload: &ImportUpload) -> Result<CatalogueImportPreviewResponse> {
    let checked = validate(tx, upload)?;
    let update_count = checked.existing.len();
    let distinct_refs: HashSet<_> = checked
        .inventory
        .rows
        .iter()
        .filter_map(|row| row.our_ref.as_ref())
        .collect();
    let inventory = checked.inventory.preview;
    Ok(CatalogueImportPreviewResponse {
        ok: checked.errors.is_empty(),
        errors: checked.errors,
        inventory: CatalogueImportFilePreview {
            headers: inventory.headers,
            suggested_map: inventory.suggested_map,
            applied_map: inventory.applied_map,
            sample_row: inventory.sample_row,
            row_count: inventory.row_count,
            create_count: distinct_refs.len() - update_count,
            update_count,
        },
        soh: checked.soh.map(|soh| soh.preview),
    })
}

pub fn commit(tx: &mut Tx<'_>, upload: &ImportUpload) -> Result<CatalogueImportCommitResponse> {
    skus::lock(tx, &[])?;
    let checked = validate(tx, upload)?;
    if let Some(first) = checked.errors.first() {
        return Err(Error::validation(first.message.clone()));
    }

    let rate = team_settings::current_vat_rate(tx)?;
    let unit_costs = inventory_costs(&checked.inventory.rows);
    let mut ids = HashMap::new();
    let mut receipt = CatalogueImportCommitResponse::default();
    let has_subcategory = checked
        .inventory
        .preview
        .applied_map
        .contains_key("sub_category");
    for row in &checked.inventory.rows {
        let our_ref = required(row.our_ref.as_deref())?;
        let category = required(checked.categories.get(&row.number))?;
        let existing = checked.existing.get(our_ref);
        let id = apply_sku(tx, existing, row, category, has_subcategory, rate)?;
        ids.insert(our_ref, id);
        if existing.is_some() {
            receipt.updated_skus += 1;
        } else {
            receipt.created_skus += 1;
        }
    }
    if let Some(soh) = checked.soh {
        receipt.soh_rows = soh.preview.row_count;
        apply_soh(tx, &soh.rows, &ids, &unit_costs)?;
    }
    Ok(receipt)
}

fn required<T>(value: Option<T>) -> Result<T> {
    value.ok_or_else(|| Error::internal("Validated catalogue import is missing a required value"))
}

fn validate(tx: &mut Tx<'_>, upload: &ImportUpload) -> Result<Checked> {
    let mut inventory = parse_inventory(&upload.inventory, upload.inventory_map.as_deref())?;
    let mut soh = upload
        .soh
        .as_deref()
        .map(|bytes| parse_soh(bytes, upload.soh_map.as_deref()))
        .transpose()?;
    let mut errors = std::mem::take(&mut inventory.errors);
    let (categories, existing) = validate_inventory(tx, &inventory.rows, &mut errors)?;
    if let Some(soh) = &mut soh {
        errors.append(&mut soh.errors);
        validate_soh(tx, &inventory.rows, &soh.rows, &mut errors)?;
    }
    Ok(Checked {
        inventory,
        soh,
        errors,
        categories,
        existing,
    })
}

type Categories = HashMap<usize, Category>;
type ExistingSkus = HashMap<String, Sku>;

fn validate_inventory(
    tx: &mut Tx<'_>,
    rows: &[InventoryRow],
    errors: &mut Vec<CatalogueImportRowError>,
) -> Result<(Categories, ExistingSkus)> {
    let team = tx.team_id()?;
    let (mut categories, mut existing) = (HashMap::new(), HashMap::new());
    let (mut seen_refs, mut seen_barcodes) = (HashSet::new(), HashMap::new());
    for row in rows {
        let issue =
            |message| CatalogueImportRowError::new(ImportFile::Inventory, row.number, message);
        if let Some(name) = row.category.as_deref().filter(|_| row.valid) {
            match resolve_category(tx, name, row.sub_category.as_deref())? {
                Ok(category) => {
                    categories.insert(row.number, category);
                }
                Err(message) => errors.push(issue(message)),
            }
        }
        let Some(our_ref) = row.our_ref.as_deref() else {
            continue;
        };
        if !seen_refs.insert(our_ref) {
            errors.push(issue(format!("Duplicate our_ref: {our_ref}")));
            continue;
        }
        let sku = sku_rows::by_our_ref(tx, team, our_ref)?;
        let barcode = row
            .barcode
            .clone()
            .or_else(|| sku.is_none().then(|| format!("csv:{our_ref}")));
        if let Some(sku) = sku {
            let archived = sku.is_archived;
            existing.insert(our_ref.into(), sku);
            if archived {
                errors.push(issue(format!(
                    "Restore SKU {our_ref} before editing it through CSV import"
                )));
                continue;
            }
        }
        let Some(barcode) = barcode else {
            continue;
        };
        let collision = || issue(format!("Barcode collides with another SKU: {barcode}"));
        if seen_barcodes
            .get(&barcode)
            .is_some_and(|&seen| seen != our_ref)
        {
            errors.push(collision());
            continue;
        }
        if sku_rows::by_our_barcode(tx, team, &barcode)?.is_some_and(|sku| sku.our_ref != our_ref) {
            errors.push(collision());
        }
        seen_barcodes.insert(barcode, our_ref);
    }
    Ok((categories, existing))
}

fn resolve_category(
    tx: &mut Tx<'_>,
    name: &str,
    sub: Option<&str>,
) -> Result<Result<Category, String>> {
    let Some(category) = sku_classification::category_by_name(tx, name, None)? else {
        return Ok(Err(unknown_category_message(name)));
    };
    let subcategory = if let Some(sub) = sub {
        let Some(found) = sku_classification::category_by_name(tx, sub, Some(category.id))? else {
            return Ok(Err(unknown_subcategory_message(sub)));
        };
        Some(found.id)
    } else {
        None
    };
    Ok(Ok(Category {
        id: category.id,
        name: category.name,
        subcategory,
    }))
}

fn inventory_costs(rows: &[InventoryRow]) -> HashMap<&str, Decimal> {
    let mut costs = HashMap::new();
    for row in rows {
        if let (Some(our_ref), Some(cost)) = (row.our_ref.as_deref(), row.cost_zar) {
            costs.entry(our_ref).or_insert(cost);
        }
    }
    costs
}

// Python's `soh_cost or inventory_cost or location_cost` regards the first two zeroes as absent.
fn effective_cost(
    row: &SohRow,
    inventory: Option<Decimal>,
    current: Option<Decimal>,
) -> Option<Decimal> {
    row.unit_cost_zar
        .filter(|cost| !cost.is_zero())
        .or_else(|| inventory.filter(|cost| !cost.is_zero()))
        .or(current)
}

fn validate_soh(
    tx: &mut Tx<'_>,
    inventory: &[InventoryRow],
    rows: &[SohRow],
    errors: &mut Vec<CatalogueImportRowError>,
) -> Result<()> {
    let team = tx.team_id()?;
    let known: HashSet<_> = inventory
        .iter()
        .filter(|row| row.valid)
        .filter_map(|row| row.our_ref.as_deref())
        .collect();
    let costs = inventory_costs(inventory);
    let mut seen = HashSet::new();
    for row in rows {
        let (Some(our_ref), Some(location), Some(qty)) =
            (row.our_ref.as_deref(), row.location.as_deref(), row.qty)
        else {
            continue;
        };
        let mut issue = |message| {
            errors.push(CatalogueImportRowError::new(
                ImportFile::Soh,
                row.number,
                message,
            ))
        };
        if !seen.insert((our_ref, location.to_lowercase())) {
            issue(format!("Duplicate SOH row for {our_ref} at {location}"));
            continue;
        }
        let sku = sku_rows::by_our_ref(tx, team, our_ref)?;
        if sku.is_none() && !known.contains(our_ref) {
            issue(format!("SKU not found: {our_ref}"));
            continue;
        }
        let Some(location_id) = queries::active_location(tx, team, location)? else {
            issue(format!("Unknown location: {location}"));
            continue;
        };
        let stock = sku
            .map(|sku| location_stock::by_sku_and_location(tx, sku.id, location_id))
            .transpose()?
            .flatten();
        let current = stock.as_ref().map_or(Decimal::ZERO, |stock| stock.on_hand);
        let cost = effective_cost(
            row,
            costs.get(our_ref).copied(),
            stock.and_then(|stock| stock.unit_cost_zar),
        );
        if qty > current && cost.is_none() {
            issue("unit cost required to increase stock".into());
        }
    }
    Ok(())
}

fn apply_sku(
    tx: &mut Tx<'_>,
    existing: Option<&Sku>,
    row: &InventoryRow,
    category: &Category,
    has_subcategory: bool,
    vat: Decimal,
) -> Result<Uuid> {
    let our_ref = required(row.our_ref.as_deref())?;
    let name = required(row.name.as_deref())?;
    let now = tx.now();
    let mut sku = if let Some(prior) = existing {
        prior.clone()
    } else {
        let design = format!("csv:{our_ref}");
        let mut new = NewSku::new(our_ref, name, &design).blank(
            Uuid::new_v4(),
            row.barcode.clone().unwrap_or_else(|| design.clone()),
            now,
        );
        new.design = design;
        new.fabric = FABRIC_PLACEHOLDER.into();
        new
    };
    sku.name = name.into();
    sku.retail_ex_vat = Some(retail_inc_to_ex(required(row.retail_inc_vat)?, vat));
    if has_subcategory || sku.category_id != Some(category.id) {
        sku.subcategory_id = category.subcategory;
    }
    sku.category_id = Some(category.id);
    sku.category = Some(category.name.clone());
    if let Some(barcode) = &row.barcode {
        sku.our_barcode.clone_from(barcode);
    }
    if let Some(cartons) = &row.carton_count {
        sku.carton_count = cartons
            .parse()
            .map_err(|_| Error::internal("Carton count exceeds database integer range"))?;
    }
    if let Some(prior) = existing {
        if *prior != sku {
            sku_rows::save(tx, prior, &sku, now)?;
        }
    } else {
        sku_rows::insert(tx, &sku)?;
    }
    Ok(sku.id)
}

fn apply_soh(
    tx: &mut Tx<'_>,
    rows: &[SohRow],
    ids: &HashMap<&str, Uuid>,
    costs: &HashMap<&str, Decimal>,
) -> Result<()> {
    let team = tx.team_id()?;
    let user = tx.user_id()?;
    let mut checked_locations = HashSet::new();
    for row in rows {
        let (Some(our_ref), Some(location), Some(qty)) =
            (row.our_ref.as_deref(), row.location.as_deref(), row.qty)
        else {
            continue;
        };
        let id = match ids.get(our_ref) {
            Some(&id) => id,
            None => required(sku_rows::by_our_ref(tx, team, our_ref)?)?.id,
        };
        let location = required(queries::active_location(tx, team, location)?)?;
        if checked_locations.insert(location) {
            stocktakes::assert_location_unlocked(tx, location)?;
        }
        let stored_cost = location_stock::by_sku_and_location(tx, id, location)?
            .and_then(|stock| stock.unit_cost_zar);
        let cost = effective_cost(row, costs.get(our_ref).copied(), stored_cost);
        stock_movements::set_on_hand(
            tx,
            Place::new(id, location),
            qty,
            cost,
            &Reason::new(
                user,
                UnitCostAuditSource::Import,
                &format!("CSV import SET on_hand={qty}"),
            ),
        )?;
    }
    Ok(())
}
