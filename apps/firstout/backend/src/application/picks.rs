use crate::domain::text_enum::TextEnum;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use rust_decimal::Decimal;
use uuid::Uuid;

use super::{
    Tx, deliveries, numbering, sale_kit_stock, settings, skus, team_settings, till_invoice_pick,
    transfers,
};
use crate::{
    domain::{
        archive_documents::assert_operational_document,
        deliveries::{DeliveryDraft, DeliverySource, NewDeliveryLine},
        error::{Error, Result},
        laybys::LaybyStatus,
        locations::{Location, LocationType},
        numbering::DocumentType,
        picks::{
            Allocation, COMMITMENT_STATUSES, DefaultAllocation, DefaultLineAllocations, OnHand,
            PickAllocationResponse, PickDefaultAllocationsResponse, PickLineResponse, PickOrigin,
            PickPreviewResponse, PickRecord, PickResponse, PickSourceType, PickStatus, allocate,
            allocations_need_confirm, walk_order,
        },
        quantity::Quantity,
        sale_kit_stock::{StagingTransfer, staging_coverage},
        sales_orders::SalesOrderStatus,
        sku_bom::{BomLine, whole_component_qty},
        tax_invoices::KitComponentWithdrawal,
        transfers::{TransferDraft, TransferLineDraft, TransferStatus},
    },
    infrastructure::{
        db::{
            customers, laybys, location_stock, locations, picks as db, sale_kit_stock as kit_rows,
            sales_orders, tax_invoices,
        },
        pdf::pick_sheet,
    },
};

struct Snapshot {
    locations: Vec<Location>,
    on_hand: OnHand,
}

type ComponentNeeds = Vec<(Uuid, i32)>;

impl Snapshot {
    fn load(tx: &mut Tx<'_>, skus: &[Uuid]) -> Result<Self> {
        let locations = locations::list(tx)?;
        let on_hand = location_stock::list_for_skus(tx, skus)?
            .into_iter()
            .map(|row| {
                let stock = row.stock;
                ((stock.sku_id, stock.location_id), stock.on_hand)
            })
            .collect();
        Ok(Self { locations, on_hand })
    }

    fn cells(&self, sku_id: Uuid, allocations: &[(Uuid, i32)]) -> Vec<PickAllocationResponse> {
        let quantities = allocations.iter().copied().collect::<BTreeMap<_, _>>();
        self.locations
            .iter()
            .filter(|location| !location.is_archived)
            .map(|location| PickAllocationResponse {
                location_id: location.id,
                location_name: location.name.clone(),
                qty: quantities.get(&location.id).copied().unwrap_or_default(),
                on_hand: Quantity(
                    self.on_hand
                        .get(&(sku_id, location.id))
                        .copied()
                        .unwrap_or_default(),
                ),
            })
            .collect()
    }
}

fn settings_for(tx: &mut Tx<'_>) -> Result<(bool, Vec<Uuid>)> {
    let settings = team_settings::get_or_create(tx)?;
    Ok((
        settings.always_prefer_warehouse,
        settings.pick_priority_ids()?,
    ))
}

fn get_record(tx: &mut Tx<'_>, id: Uuid, lock: bool) -> Result<PickRecord> {
    db::by_id(tx, id, lock)?.ok_or_else(|| Error::not_found("Pick not found"))
}

pub fn lock(tx: &mut Tx<'_>, id: Uuid) -> Result<()> {
    db::lock(tx, id)?.ok_or_else(|| Error::not_found("Pick not found"))?;
    Ok(())
}

fn active_location(tx: &mut Tx<'_>, id: Uuid) -> Result<Location> {
    let team = tx.team_id()?;
    let location =
        locations::by_id(tx, team, id)?.ok_or_else(|| Error::not_found("Location not found"))?;
    if location.is_archived {
        return Err(Error::conflict("Location is archived"));
    }
    Ok(location)
}

fn new_kit_needs(tx: &mut Tx<'_>, id: Uuid, qty: i32) -> Result<ComponentNeeds> {
    skus::lock(tx, &[id])?;
    let sku = skus::find(tx, id)?;
    if sku.is_archived {
        return Err(Error::validation(format!(
            "Restore SKU {} before creating a new pick",
            sku.our_ref
        )));
    }
    let needs = sale_kit_stock::requirements(tx, id, qty)?;
    if needs.is_empty() {
        return Err(Error::validation("SKU is not a kit"));
    }
    Ok(needs)
}

fn document_needs(
    tx: &mut Tx<'_>,
    rows: impl IntoIterator<Item = (Uuid, i32)>,
) -> Result<(Uuid, i32, ComponentNeeds)> {
    let mut kits = BTreeMap::<Uuid, (i32, Vec<BomLine>)>::new();
    for (sku, qty) in rows {
        let recipe = super::sku_bom::list(tx, sku)?;
        if !recipe.is_empty() {
            let (total, observed) = kits.entry(sku).or_default();
            *total += qty;
            *observed = recipe;
        }
    }
    let (kit, (qty, recipe)) = match kits.len() {
        0 => return Err(Error::validation("Document has no kit lines")),
        1 => kits.into_iter().next().expect("one kit"),
        _ => return Err(Error::validation("Pick supports one kit SKU")),
    };
    // Expand the rows that established this was a kit. A later SELECT could
    // see a concurrent recipe edit and leave a persisted pick with no lines.
    let needs = recipe
        .into_iter()
        .map(|line| Ok((line.component_sku_id, whole_component_qty(line.qty.0, qty)?)))
        .collect::<Result<_>>()?;
    Ok((kit, qty, needs))
}

pub fn preview(tx: &mut Tx<'_>, sku: Uuid, qty: i32) -> Result<PickPreviewResponse> {
    let needs = new_kit_needs(tx, sku, qty)?;
    let (prefer, priority) = settings_for(tx)?;
    let ids = needs.iter().map(|&(id, _)| id).collect::<Vec<_>>();
    let snapshot = Snapshot::load(tx, &ids)?;
    let choices = allocate(
        &needs,
        &snapshot.locations,
        &snapshot.on_hand,
        prefer,
        &priority,
    );
    let needs_confirm = allocations_need_confirm(&choices, &snapshot.locations, &snapshot.on_hand);
    let names = db::sku_labels(tx, &ids)?;
    let lines = project_lines(&choices, &snapshot, &names)?;
    Ok(PickPreviewResponse {
        kit_sku_id: sku,
        kit_qty: qty,
        needs_confirm,
        has_short_line: lines.iter().any(|line| line.qty_short > 0),
        lines,
    })
}

pub enum PickInput {
    Till {
        sku: Uuid,
        qty: i32,
        customer: Option<Uuid>,
    },
    Invoice(Uuid),
    Layby(Uuid),
    OrderLine(Uuid),
}

pub fn create(tx: &mut Tx<'_>, input: PickInput) -> Result<PickResponse> {
    let (prefer, priority) = settings_for(tx)?;
    let origin = match input {
        PickInput::Till { sku, qty, customer } => {
            let needs = new_kit_needs(tx, sku, qty)?;
            let team = tx.team_id()?;
            if let Some(id) = customer {
                customers::by_id(tx, team, id)?
                    .ok_or_else(|| Error::not_found("Customer not found"))?;
            }
            PickOrigin {
                source_type: PickSourceType::Till,
                source_id: None,
                kit_sku_id: Some(sku),
                kit_qty: Some(qty),
                customer_id: customer,
                invoice_id: None,
                sales_order_line_id: None,
                needs,
            }
        }
        PickInput::Invoice(id) => {
            let invoice =
                tax_invoices::lock(tx, id)?.ok_or_else(|| Error::not_found("Invoice not found"))?;
            deliveries::assert_invoice_can_fulfil(&invoice)?;
            let deliverable = deliveries::deliverable_invoice_lines(tx, &invoice)?;
            let (sku, qty, needs) = document_needs(
                tx,
                deliverable
                    .into_iter()
                    .filter_map(|(line, qty)| line.sku_id.map(|sku| (sku, qty))),
            )?;
            PickOrigin {
                source_type: PickSourceType::Invoice,
                source_id: Some(id),
                kit_sku_id: Some(sku),
                kit_qty: Some(qty),
                customer_id: Some(invoice.customer_id),
                invoice_id: Some(id),
                sales_order_line_id: None,
                needs,
            }
        }
        PickInput::Layby(id) => {
            let layby =
                laybys::by_id(tx, id, true)?.ok_or_else(|| Error::not_found("Layby not found"))?;
            if !matches!(layby.status, LaybyStatus::Open | LaybyStatus::Ready) {
                return Err(Error::conflict("Layby is not open"));
            }
            let lines = laybys::lines(tx, &[id])?;
            let (sku, qty, needs) =
                document_needs(tx, lines.into_iter().map(|line| (line.sku_id, line.qty)))?;
            PickOrigin {
                source_type: PickSourceType::Layby,
                source_id: Some(id),
                kit_sku_id: Some(sku),
                kit_qty: Some(qty),
                customer_id: Some(layby.customer_id),
                invoice_id: None,
                sales_order_line_id: None,
                needs,
            }
        }
        PickInput::OrderLine(id) => {
            let line = sales_orders::line_by_id(tx, id)?
                .ok_or_else(|| Error::not_found("Sales order line not found"))?;
            let order = sales_orders::by_id(tx, line.sales_order_id, true)?
                .ok_or_else(|| Error::not_found("Sales order not found"))?;
            assert_operational_document(order.is_archive)?;
            if order.status == SalesOrderStatus::Cancelled {
                return Err(Error::conflict("Sales order is cancelled"));
            }
            if db::active_for_order_line(tx, id)? {
                return Err(Error::conflict(
                    "Pick already exists for this sales order line",
                ));
            }
            let mut needs = match line.kit_hold {
                Some(hold) => serde_json::from_value::<Vec<KitComponentWithdrawal>>(hold)
                    .map_err(Error::internal)?
                    .into_iter()
                    .map(|part| (part.sku_id, part.qty))
                    .collect(),
                None => sale_kit_stock::requirements(tx, line.sku_id, line.qty)?,
            };
            let kit = !needs.is_empty();
            if !kit {
                needs.push((line.sku_id, line.qty));
            }
            PickOrigin {
                source_type: PickSourceType::SalesOrder,
                source_id: Some(order.id),
                kit_sku_id: kit.then_some(line.sku_id),
                kit_qty: kit.then_some(line.qty),
                customer_id: Some(order.customer_id),
                invoice_id: None,
                sales_order_line_id: Some(id),
                needs,
            }
        }
    };
    let id = stage_draft(tx, origin, prefer, &priority)?;
    get(tx, id)
}

fn stage_draft(
    tx: &mut Tx<'_>,
    origin: PickOrigin,
    prefer: bool,
    priority: &[Uuid],
) -> Result<Uuid> {
    let mut held_location = None;
    if let Some(id) = origin.sales_order_line_id {
        held_location = sales_orders::line_by_id(tx, id)?
            .filter(|line| {
                line.held_qty >= line.qty
                    && (origin.kit_sku_id.is_none() || line.kit_hold.is_some())
            })
            .and_then(|line| line.hold_location_id);
    }
    let choices = if let Some(location) = held_location {
        origin
            .needs
            .iter()
            .map(|&(sku_id, qty_needed)| Allocation {
                sku_id,
                qty_needed,
                allocations: vec![(location, qty_needed)],
            })
            .collect()
    } else {
        let ids = origin.needs.iter().map(|&(id, _)| id).collect::<Vec<_>>();
        let snapshot = Snapshot::load(tx, &ids)?;
        allocate(
            &origin.needs,
            &snapshot.locations,
            &snapshot.on_hand,
            prefer,
            priority,
        )
    };
    let number = numbering::allocate(tx, DocumentType::Pick)?;
    let (team, now) = (tx.team_id()?, tx.now());
    Ok(db::insert(tx, team, &number, &origin, &choices, now)?)
}

/// Draft pick for stock a till invoice holds off-site, inside the sale's transaction.
pub fn stage_till_invoice_pick(
    tx: &mut Tx<'_>,
    invoice: Uuid,
    customer: Uuid,
    remainders: Vec<(Uuid, i32)>,
) -> Result<Uuid> {
    let (prefer, priority) = settings_for(tx)?;
    stage_draft(
        tx,
        PickOrigin {
            source_type: PickSourceType::Till,
            source_id: None,
            kit_sku_id: None,
            kit_qty: None,
            customer_id: Some(customer),
            invoice_id: Some(invoice),
            sales_order_line_id: None,
            needs: remainders,
        },
        prefer,
        &priority,
    )
}

pub fn list(
    tx: &mut Tx<'_>,
    source: Option<PickSourceType>,
    open_only: bool,
    exclude: &[PickStatus],
) -> Result<Vec<PickResponse>> {
    let rows = db::list(tx, source, open_only, exclude)?;
    project(tx, rows, exclude)
}

/// Same stock and reported-status projection for warehouse workspace rows.
pub fn list_by_ids(tx: &mut Tx<'_>, ids: &[Uuid]) -> Result<Vec<PickResponse>> {
    let rows = db::by_ids(tx, ids)?;
    project(tx, rows, &[])
}

pub fn get(tx: &mut Tx<'_>, id: Uuid) -> Result<PickResponse> {
    let record = get_record(tx, id, false)?;
    project(tx, vec![record], &[])?
        .pop()
        .ok_or_else(|| Error::not_found("Pick not found"))
}

fn allocation_lines(row: &PickRecord) -> Vec<Allocation> {
    row.pick
        .lines
        .iter()
        .map(|line| Allocation {
            sku_id: line.sku_id,
            qty_needed: line.qty_needed,
            allocations: line.allocations.clone(),
        })
        .collect()
}

fn project_lines(
    choices: &[Allocation],
    snapshot: &Snapshot,
    names: &HashMap<Uuid, (String, String)>,
) -> Result<Vec<PickLineResponse>> {
    choices
        .iter()
        .map(|choice| {
            let (sku_our_ref, sku_name) = names
                .get(&choice.sku_id)
                .ok_or_else(|| Error::not_found("SKU not found"))?
                .clone();
            let qty_allocated = choice.allocated();
            Ok(PickLineResponse {
                sku_id: choice.sku_id,
                sku_our_ref,
                sku_name,
                qty_needed: choice.qty_needed,
                qty_allocated,
                qty_short: (choice.qty_needed - qty_allocated).max(0),
                allocations: snapshot.cells(choice.sku_id, &choice.allocations),
            })
        })
        .collect()
}

fn project(
    tx: &mut Tx<'_>,
    rows: Vec<PickRecord>,
    exclude: &[PickStatus],
) -> Result<Vec<PickResponse>> {
    let staged = rows
        .iter()
        .filter(|row| row.status == PickStatus::Staged)
        .map(|row| row.pick.id)
        .collect::<Vec<_>>();
    let transfers = staging_transfers(tx, &staged, false)?;
    let rows = rows
        .into_iter()
        .filter_map(|row| {
            let status = reported_status(
                &row,
                transfers
                    .get(&row.pick.id)
                    .map(Vec::as_slice)
                    .unwrap_or_default(),
            );
            (!exclude.contains(&status)).then_some((row, status))
        })
        .collect::<Vec<_>>();
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let ids = rows
        .iter()
        .flat_map(|(row, _)| row.pick.lines.iter().map(|line| line.sku_id))
        .collect::<Vec<_>>();
    let snapshot = Snapshot::load(tx, &ids)?;
    let mut label_ids = ids;
    label_ids.extend(rows.iter().filter_map(|(row, _)| row.pick.kit_sku_id));
    let names = db::sku_labels(tx, &label_ids)?;
    let customers = db::customer_names(
        tx,
        &rows
            .iter()
            .filter_map(|(row, _)| row.customer_id)
            .collect::<Vec<_>>(),
    )?;
    rows.into_iter()
        .map(|(row, status)| {
            let choices = allocation_lines(&row);
            let lines = project_lines(&choices, &snapshot, &names)?;
            let pick = row.pick;
            let kit = pick.kit_sku_id.and_then(|id| names.get(&id));
            let first = lines.first();
            let text = |lookup: fn(&(String, String)) -> &String,
                        field: fn(&PickLineResponse) -> &String| {
                kit.map(lookup)
                    .filter(|s| !s.is_empty())
                    .or_else(|| first.map(field))
                    .cloned()
                    .unwrap_or_default()
            };
            let sku_id = pick
                .kit_sku_id
                .or_else(|| first.map(|line| line.sku_id))
                .map(|id| id.to_string())
                .unwrap_or_default();
            let listed_allocations_short = lines.iter().any(|line| {
                line.allocations
                    .iter()
                    .map(|a| i64::from(a.qty))
                    .sum::<i64>()
                    < i64::from(line.qty_needed)
            });
            Ok(PickResponse {
                id: pick.id,
                pick_number: pick.number.clone(),
                number: pick.number,
                source_type: row.source_type,
                source_id: row.source_id,
                kit_sku_id: pick.kit_sku_id,
                kit_sku_our_ref: kit.map(|(code, _)| code.clone()),
                kit_sku_name: kit.map(|(_, name)| name.clone()),
                kit_qty: pick.kit_qty,
                sales_order_line_id: pick.sales_order_line_id,
                status,
                staging_location_id: pick.staging_location_id,
                customer_id: row.customer_id,
                customer_name: row.customer_id.and_then(|id| customers.get(&id).cloned()),
                invoice_id: pick.invoice_id,
                needs_confirm: allocations_need_confirm(
                    &choices,
                    &snapshot.locations,
                    &snapshot.on_hand,
                ),
                created_at: row.created_at,
                updated_at: row.updated_at,
                sku_id,
                sku_our_ref: text(|label| &label.0, |line| &line.sku_our_ref),
                sku_name: text(|label| &label.1, |line| &line.sku_name),
                qty: pick
                    .kit_qty
                    .filter(|&qty| qty != 0)
                    .or_else(|| first.map(|line| line.qty_needed))
                    .unwrap_or_default(),
                listed_allocations_short,
                is_till_commitment: row.source_type == PickSourceType::Till
                    && pick.kit_sku_id.is_some()
                    && pick.kit_qty.is_some_and(|qty| qty > 0)
                    && pick.invoice_id.is_none()
                    && COMMITMENT_STATUSES.contains(&status),
                lines,
            })
        })
        .collect()
}

pub fn default_allocations(tx: &mut Tx<'_>, id: Uuid) -> Result<PickDefaultAllocationsResponse> {
    let row = get_record(tx, id, false)?;
    require_draft(&row)?;
    let (prefer, priority) = settings_for(tx)?;
    let needs = row
        .pick
        .lines
        .into_iter()
        .map(|line| (line.sku_id, line.qty_needed))
        .collect::<Vec<_>>();
    let ids = needs.iter().map(|&(id, _)| id).collect::<Vec<_>>();
    let snapshot = Snapshot::load(tx, &ids)?;
    let lines = allocate(
        &needs,
        &snapshot.locations,
        &snapshot.on_hand,
        prefer,
        &priority,
    )
    .into_iter()
    .map(|line| DefaultLineAllocations {
        sku_id: line.sku_id,
        allocations: line
            .allocations
            .into_iter()
            .map(|(location_id, qty)| DefaultAllocation {
                location_id,
                qty,
                location_name: snapshot
                    .locations
                    .iter()
                    .find(|row| row.id == location_id)
                    .expect("allocator uses known locations")
                    .name
                    .clone(),
            })
            .collect(),
    })
    .collect();
    Ok(PickDefaultAllocationsResponse { lines })
}

fn require_draft(row: &PickRecord) -> Result<()> {
    if row.status != PickStatus::Draft {
        return Err(Error::conflict("Pick is not a draft"));
    }
    Ok(())
}

fn held_kit_location(tx: &mut Tx<'_>, row: &PickRecord) -> Result<Option<Uuid>> {
    let Some(line_id) = row
        .pick
        .sales_order_line_id
        .filter(|_| row.pick.kit_sku_id.is_some())
    else {
        return Ok(None);
    };
    let Some(line) = sales_orders::line_by_id(tx, line_id)? else {
        return Ok(None);
    };
    let Some(snapshot) = line.kit_hold else {
        return Ok(None);
    };
    if line.held_qty < line.qty || line.hold_location_id.is_none() {
        return Err(Error::conflict("Sales order kit hold has been released"));
    }
    let expected = serde_json::from_value::<Vec<KitComponentWithdrawal>>(snapshot)
        .map_err(Error::internal)?
        .into_iter()
        .map(|part| (part.sku_id, part.location_id, part.qty))
        .collect::<BTreeSet<_>>();
    let actual = row
        .pick
        .lines
        .iter()
        .flat_map(|part| {
            part.allocations
                .iter()
                .map(|&(location, qty)| (part.sku_id, location, qty))
        })
        .collect::<BTreeSet<_>>();
    if actual != expected {
        return Err(Error::conflict(
            "Pick allocations do not match the sales order's kit hold",
        ));
    }
    Ok(line.hold_location_id)
}

pub fn update(
    tx: &mut Tx<'_>,
    id: Uuid,
    replacements: BTreeMap<Uuid, Vec<(Uuid, i32)>>,
) -> Result<PickResponse> {
    let row = get_record(tx, id, true)?;
    require_draft(&row)?;
    if held_kit_location(tx, &row)?.is_some() {
        return Err(Error::conflict(
            "Pick allocations come from the sales order's existing kit hold",
        ));
    }
    let expected = row
        .pick
        .lines
        .iter()
        .map(|line| line.sku_id)
        .collect::<BTreeSet<_>>();
    if !expected.iter().eq(replacements.keys()) {
        return Err(Error::validation("PATCH must include every pick line"));
    }
    let snapshot = Snapshot::load(tx, &expected.into_iter().collect::<Vec<_>>())?;
    for line in &row.pick.lines {
        let changed = &replacements[&line.sku_id];
        if changed.iter().map(|&(_, qty)| i64::from(qty)).sum::<i64>() > i64::from(line.qty_needed)
        {
            return Err(Error::validation("Allocated qty exceeds need"));
        }
        let mut seen = BTreeSet::new();
        for &(location, qty) in changed {
            if !seen.insert(location) {
                return Err(Error::validation("Duplicate allocation location"));
            }
            let available = snapshot
                .locations
                .iter()
                .find(|l| l.id == location && !l.is_archived)
                .and_then(|_| snapshot.on_hand.get(&(line.sku_id, location)))
                .copied()
                .unwrap_or_default();
            if Decimal::from(qty) > available {
                return Err(Error::validation("Allocated qty exceeds on-hand"));
            }
            active_location(tx, location)?;
        }
    }
    let (team, now) = (tx.team_id()?, tx.now());
    db::replace_allocations(tx, team, id, &replacements, now)?;
    get(tx, id)
}

pub fn confirm(tx: &mut Tx<'_>, id: Uuid, confirm_split: bool, user: Uuid) -> Result<PickResponse> {
    let row = get_record(tx, id, true)?;
    require_draft(&row)?;
    let lines = allocation_lines(&row);
    if lines.iter().any(|line| line.allocated() != line.qty_needed) {
        return Err(Error::validation("Confirm requires a full allocation"));
    }
    if row.is_invoice_reserved() {
        till_invoice_pick::deduct(tx, &row, user)?;
    } else if held_kit_location(tx, &row)?.is_none() {
        let ids = lines.iter().map(|line| line.sku_id).collect::<Vec<_>>();
        let snapshot = Snapshot::load(tx, &ids)?;
        if allocations_need_confirm(&lines, &snapshot.locations, &snapshot.on_hand)
            && !confirm_split
        {
            return Err(Error::conflict("confirm_split required"));
        }
    }
    let now = tx.now();
    db::save_status(
        tx,
        id,
        PickStatus::Confirmed,
        row.pick.staging_location_id,
        now,
    )?;
    get(tx, id)
}

pub fn cancel(tx: &mut Tx<'_>, id: Uuid) -> Result<PickResponse> {
    skus::lock(tx, &[])?;
    let row = get_record(tx, id, true)?;
    if row.pick.invoice_id.is_some() {
        return Err(Error::conflict("An invoiced pick cannot be cancelled"));
    }
    if !matches!(row.status, PickStatus::Draft | PickStatus::Confirmed) {
        return Err(Error::conflict("Pick cannot be cancelled"));
    }
    let now = tx.now();
    db::save_status(
        tx,
        id,
        PickStatus::Cancelled,
        row.pick.staging_location_id,
        now,
    )?;
    get(tx, id)
}

/// Batch lookup used by delivery checks and staged-pick projections.
pub fn staging_transfers(
    tx: &mut Tx<'_>,
    ids: &[Uuid],
    lock: bool,
) -> Result<HashMap<Uuid, Vec<StagingTransfer>>> {
    Ok(kit_rows::list_by_pick_ids(tx, ids, lock)?)
}

fn transfer_staging_location(row: &PickRecord, transfers: &[StagingTransfer]) -> Option<Uuid> {
    row.pick.staging_location_id.or_else(|| {
        let destinations = transfers
            .iter()
            .filter(|t| t.status != TransferStatus::Cancelled.as_str())
            .map(|t| t.to_location_id)
            .collect::<BTreeSet<_>>();
        (destinations.len() == 1).then(|| *destinations.first().expect("one destination"))
    })
}

fn reported_status(row: &PickRecord, transfers: &[StagingTransfer]) -> PickStatus {
    if row.status == PickStatus::Staged && !transfers.is_empty() {
        let ready = transfer_staging_location(row, transfers)
            .and_then(|destination| staging_coverage(&row.pick, destination, transfers))
            .is_some_and(|coverage| coverage.ready());
        if !ready {
            return PickStatus::Picking;
        }
    }
    row.status
}

/// Workspace status changes only for persisted staged picks with transfers.
pub fn reported_staged_statuses(
    tx: &mut Tx<'_>,
    ids: &[Uuid],
) -> Result<HashMap<Uuid, PickStatus>> {
    let linked = staging_transfers(tx, ids, false)?;
    let rows = db::by_ids(tx, &linked.keys().copied().collect::<Vec<_>>())?;
    Ok(rows
        .into_iter()
        .map(|row| (row.pick.id, reported_status(&row, &linked[&row.pick.id])))
        .collect())
}

/// Commit a ready staging change before attempting delivery creation.
pub fn stage_after_transfer_received(tx: &mut Tx<'_>, id: Uuid) -> Result<bool> {
    let Some(row) = db::by_id(tx, id, true)? else {
        return Ok(false);
    };
    if !matches!(row.status, PickStatus::Confirmed | PickStatus::Picking) {
        return Ok(false);
    }
    let linked = staging_transfers(tx, &[id], false)?;
    let transfers = linked.get(&id).map(Vec::as_slice).unwrap_or_default();
    let Some(destination) = transfer_staging_location(&row, transfers) else {
        return Ok(false);
    };
    if !staging_coverage(&row.pick, destination, transfers).is_some_and(|coverage| coverage.ready())
    {
        return Ok(false);
    }
    let now = tx.now();
    db::save_status(tx, id, PickStatus::Staged, Some(destination), now)?;
    Ok(true)
}

fn sold_components(
    tx: &mut Tx<'_>,
    row: &PickRecord,
) -> Result<Option<Vec<KitComponentWithdrawal>>> {
    let Some(invoice) = row
        .pick
        .invoice_id
        .filter(|_| row.source_type != PickSourceType::Invoice)
    else {
        return Ok(None);
    };
    let snapshots = tax_invoices::lines(tx, invoice)?
        .into_iter()
        .filter_map(|line| line.kit_fulfillment)
        .filter(|snapshot| snapshot.pick_id == Some(row.pick.id))
        .collect::<Vec<_>>();
    if snapshots.is_empty() {
        return Ok(None);
    }
    Ok(Some(
        snapshots
            .into_iter()
            .flat_map(|snapshot| snapshot.components)
            .collect(),
    ))
}

pub fn complete(
    tx: &mut Tx<'_>,
    id: Uuid,
    requested: Option<Uuid>,
    collect_from_showroom: bool,
    user: Uuid,
) -> Result<bool> {
    let row = get_record(tx, id, true)?;
    let linked = staging_transfers(tx, &[id], true)?;
    let existing = linked.get(&id).map(Vec::as_slice).unwrap_or_default();
    if !(matches!(row.status, PickStatus::Confirmed | PickStatus::Picking)
        || (row.status == PickStatus::Staged && !existing.is_empty()))
    {
        return Err(Error::conflict("Pick is not confirmed"));
    }
    let locations = row
        .pick
        .lines
        .iter()
        .flat_map(|line| line.allocations.iter().map(|&(location, _)| location))
        .collect::<BTreeSet<_>>();
    if locations.is_empty() {
        return Err(Error::validation("Pick has no allocations"));
    }
    let sold = sold_components(tx, &row)?;
    let (selected, mut skip) = if !existing.is_empty() {
        if sold.is_some() || row.is_invoice_reserved() {
            return Err(Error::conflict("Stock for this pick has already been sold"));
        }
        let original = transfer_staging_location(&row, existing);
        if original.is_some() && requested.is_some() && original != requested {
            return Err(Error::conflict(
                "Retry staging at the pick's original staging location",
            ));
        }
        (original.or(requested), false)
    } else if let Some(sold) = sold {
        let sources = sold
            .into_iter()
            .map(|part| part.location_id)
            .collect::<BTreeSet<_>>();
        if sources.len() != 1 {
            return Err(Error::conflict(
                "This kit was sold from multiple locations and has no single staging location",
            ));
        }
        let sold_location = sources.first().copied();
        if requested.is_some() && requested != sold_location {
            return Err(Error::conflict("Use the location where this kit was sold"));
        }
        (sold_location, true)
    } else {
        let held = held_kit_location(tx, &row)?;
        let mut selected = held.or(requested);
        let mut skip = held.is_some();
        if held.is_none() && collect_from_showroom && locations.len() == 1 {
            let only = active_location(tx, *locations.first().expect("one location"))?;
            if only.kind == LocationType::Showroom {
                selected = Some(only.id);
                skip = true;
            }
        }
        (selected, skip)
    };
    let destination = match selected {
        Some(id) => id,
        None => {
            let (prefer, priority) = settings_for(tx)?;
            let locations = locations::list(tx)?;
            walk_order(&locations, prefer, &priority)
                .into_iter()
                .find(|location| location.kind == LocationType::Warehouse)
                .map(|location| location.id)
                .ok_or_else(|| Error::validation("No warehouse staging location"))?
        }
    };
    active_location(tx, destination)?;
    if existing.is_empty() {
        skip |= (row.source_type == PickSourceType::SalesOrder && row.pick.kit_sku_id.is_none())
            || row.is_invoice_reserved();
    }
    let now = tx.now();
    if skip {
        db::save_status(tx, id, PickStatus::Staged, Some(destination), now)?;
        return Ok(true);
    }
    let coverage = staging_coverage(&row.pick, destination, existing)
        .ok_or_else(|| Error::conflict("Pick transfers do not match its staging allocations"))?;
    if coverage.ready() {
        if row.status == PickStatus::Staged {
            return Err(Error::conflict("Pick is already staged"));
        }
        db::save_status(tx, id, PickStatus::Staged, Some(destination), now)?;
        return Ok(true);
    }
    if coverage.missing.is_empty() {
        return Err(Error::conflict(
            "Receive the pending staging transfers first",
        ));
    }
    let mut grouped = BTreeMap::<_, Vec<_>>::new();
    for ((origin, sku_id), qty) in coverage.missing {
        grouped.entry(origin).or_default().push(TransferLineDraft {
            sku_id,
            qty,
            from_bin_id: None,
            to_bin_id: None,
        });
    }
    for (origin, lines) in grouped {
        let transfer = transfers::stage_draft(
            tx,
            TransferDraft {
                from_location_id: origin,
                to_location_id: destination,
                notes: None,
                pick_id: Some(id),
                lines,
            },
            user,
        )?;
        transfers::stage_dispatch(tx, transfer.id, user, false)?;
    }
    db::save_status(tx, id, PickStatus::Picking, Some(destination), now)?;
    Ok(false)
}

/// Run after the caller commits a sale, or after staging commits.
pub fn ensure_delivery(tx: &mut Tx<'_>, id: Uuid, user: Uuid) -> Result<()> {
    let row = get_record(tx, id, false)?;
    let Some(location_id) = row
        .pick
        .staging_location_id
        .filter(|_| row.status == PickStatus::Staged)
    else {
        return Ok(());
    };
    let linked = staging_transfers(tx, &[id], false)?;
    if let Some(transfers) = linked.get(&id)
        && !staging_coverage(&row.pick, location_id, transfers)
            .is_some_and(|coverage| coverage.ready())
    {
        return Ok(());
    }
    let sold = sold_components(tx, &row)?;
    if let Some(invoice) = row.pick.invoice_id
        && deliveries::has_active(tx, DeliverySource::Invoice(invoice))?
    {
        return Ok(());
    }
    let document = if row.pick.invoice_id.is_none() || sold.is_some() {
        match (row.source_type, row.source_id) {
            (PickSourceType::Layby, Some(id)) => Some(DeliverySource::Layby(id)),
            (PickSourceType::SalesOrder, Some(id)) => Some(DeliverySource::SalesOrder(id)),
            _ => None,
        }
    } else {
        None
    };
    let Some(source) = document.or_else(|| row.pick.invoice_id.map(DeliverySource::Invoice)) else {
        return Ok(());
    };
    if document.is_some() && deliveries::has_active(tx, source)? {
        return Ok(());
    }
    if document.is_some()
        && let Some(id) = row.pick.invoice_id
    {
        let invoice =
            tax_invoices::by_id(tx, id)?.ok_or_else(|| Error::not_found("Invoice not found"))?;
        deliveries::assert_invoice_can_fulfil(&invoice)?;
        deliveries::deliverable_invoice_lines(tx, &invoice)?;
    }
    let quantities = match sold {
        Some(parts) => {
            let mut quantities = HashMap::<_, i32>::new();
            for part in parts {
                *quantities.entry(part.sku_id).or_default() += part.qty;
            }
            quantities
        }
        None => row
            .pick
            .lines
            .iter()
            .map(|line| (line.sku_id, line.qty_needed))
            .collect(),
    };
    let names = db::sku_labels(
        tx,
        &row.pick
            .lines
            .iter()
            .map(|line| line.sku_id)
            .collect::<Vec<_>>(),
    )?;
    let overrides = row
        .pick
        .lines
        .into_iter()
        .map(|line| {
            let qty = quantities
                .get(&line.sku_id)
                .copied()
                .ok_or_else(|| Error::internal("pick line absent from sold kit snapshot"))?;
            let description = names
                .get(&line.sku_id)
                .map(|(_, name)| name)
                .filter(|name| !name.is_empty())
                .cloned()
                .unwrap_or(line.sku_ref);
            Ok(NewDeliveryLine {
                sku_id: Some(line.sku_id),
                description,
                qty,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    deliveries::create_from_pick(
        tx,
        DeliveryDraft {
            source,
            location_id,
            notes: None,
        },
        user,
        overrides,
    )
}

pub fn build_pdf(tx: &mut Tx<'_>, id: Uuid) -> Result<Vec<u8>> {
    let row = get_record(tx, id, false)?;
    let mut ids = row
        .pick
        .lines
        .iter()
        .map(|line| line.sku_id)
        .collect::<Vec<_>>();
    ids.extend(row.pick.kit_sku_id);
    let names = db::sku_labels(tx, &ids)?;
    let customer = match row.customer_id {
        Some(id) => db::customer_names(tx, &[id])?.remove(&id),
        None => None,
    };
    let locations = locations::list(tx)?
        .into_iter()
        .map(|row| (row.id, row.name))
        .collect();
    let seller = settings::seller_details(tx)?;
    Ok(pick_sheet::build(
        &row.pick,
        customer.as_deref(),
        &names,
        &locations,
        &seller,
    ))
}
