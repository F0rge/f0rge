use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use uuid::Uuid;

use super::{Tx, numbering, picks, storefront_fulfillment};
use crate::{
    domain::{
        archive_documents::assert_operational_document,
        deliveries::{
            DeliveryDraft, DeliveryFilter, DeliveryListItem, DeliveryResponse, DeliverySource,
            DeliveryStatus, NewDeliveryLine,
        },
        error::{Error, Result},
        laybys::{Layby, LaybyStatus},
        numbering::DocumentType,
        page::{Page, PageParams},
        picks::{PickRecord, PickSourceType, PickStatus},
        sale_kit_stock::staging_coverage,
        sales_orders::{SalesOrder, SalesOrderStatus},
        settlement::assert_invoice_fulfillable,
        tax_invoices::{InvoiceLine, TaxInvoice},
    },
    infrastructure::db::{
        deliveries::{self as db, Change},
        laybys, locations, picks as pick_rows, sales_orders, tax_invoices,
    },
};

enum Source {
    Invoice(TaxInvoice),
    Layby(Layby),
    SalesOrder(SalesOrder),
}

impl Source {
    fn invoice_id(&self) -> Option<Uuid> {
        match self {
            Self::Invoice(invoice) => Some(invoice.id),
            Self::Layby(layby) => layby.invoice_id,
            Self::SalesOrder(order) => order.invoice_id,
        }
    }
}

struct SourceLine {
    id: Uuid,
    sku_id: Option<Uuid>,
    qty: i32,
    description: String,
}

type Quantities = BTreeMap<Option<Uuid>, i64>;

fn quantities(rows: impl IntoIterator<Item = (Option<Uuid>, i32)>) -> Quantities {
    let mut total = Quantities::new();
    for (sku, qty) in rows {
        *total.entry(sku).or_default() += i64::from(qty);
    }
    total
}

enum DeliveryError {
    Other(Error),
    Staging(String),
    Rebook(String),
}

impl From<Error> for DeliveryError {
    fn from(error: Error) -> Self {
        Self::Other(error)
    }
}

impl From<diesel::result::Error> for DeliveryError {
    fn from(error: diesel::result::Error) -> Self {
        Self::Other(error.into())
    }
}

impl From<DeliveryError> for Error {
    fn from(error: DeliveryError) -> Self {
        match error {
            DeliveryError::Other(error) => error,
            DeliveryError::Staging(message) => Error::conflict(message),
            DeliveryError::Rebook(message) => {
                Error::coded_conflict("delivery_rebooking_required", message)
            }
        }
    }
}

pub fn list(
    tx: &mut Tx<'_>,
    page: &PageParams,
    filters: &DeliveryFilter,
) -> Result<Page<DeliveryListItem>> {
    Ok(db::list(tx, page, filters)?)
}

/// A line count and source label without loading the delivery's lines.
pub fn list_by_ids(tx: &mut Tx<'_>, ids: &[Uuid]) -> Result<Vec<DeliveryListItem>> {
    Ok(db::by_ids(tx, ids)?)
}

fn load(tx: &mut Tx<'_>, id: Uuid, lock: bool) -> Result<DeliveryResponse> {
    db::by_id(tx, id, lock)?.ok_or_else(|| Error::not_found("Delivery not found"))
}

pub fn get(tx: &mut Tx<'_>, id: Uuid) -> Result<DeliveryResponse> {
    load(tx, id, false)
}

pub fn has_active(tx: &mut Tx<'_>, source: DeliverySource) -> Result<bool> {
    Ok(db::active(tx, source)?)
}

pub fn create(tx: &mut Tx<'_>, draft: DeliveryDraft, user: Uuid) -> Result<DeliveryResponse> {
    let lines = prepare(tx, &draft, None)?;
    let id = save_new(tx, draft, user, lines)?;
    get(tx, id)
}

/// A staging/rebooking conflict leaves the successfully staged pick intact.
pub fn create_from_pick(
    tx: &mut Tx<'_>,
    draft: DeliveryDraft,
    user: Uuid,
    overrides: Vec<NewDeliveryLine>,
) -> Result<()> {
    match prepare(tx, &draft, Some(overrides)) {
        Ok(lines) => {
            save_new(tx, draft, user, lines)?;
        }
        Err(DeliveryError::Staging(_) | DeliveryError::Rebook(_)) => {}
        Err(error) => return Err(error.into()),
    }
    Ok(())
}

fn save_new(
    tx: &mut Tx<'_>,
    draft: DeliveryDraft,
    user: Uuid,
    lines: Vec<NewDeliveryLine>,
) -> Result<Uuid> {
    let number = numbering::allocate(tx, DocumentType::Delivery)?;
    let (team, now) = (tx.team_id()?, tx.now());
    Ok(db::insert(tx, team, user, &number, draft, lines, now)?)
}

fn lock_source(tx: &mut Tx<'_>, source: DeliverySource) -> Result<Source> {
    let source = match source {
        DeliverySource::Invoice(id) => {
            db::lock_invoice_origins(tx, id)?;
            return Ok(Source::Invoice(
                tax_invoices::lock(tx, id)?.ok_or_else(|| Error::not_found("Invoice not found"))?,
            ));
        }
        DeliverySource::Layby(id) => Source::Layby(
            laybys::by_id(tx, id, true)?.ok_or_else(|| Error::not_found("Layby not found"))?,
        ),
        DeliverySource::SalesOrder(id) => Source::SalesOrder(
            sales_orders::by_id(tx, id, true)?
                .ok_or_else(|| Error::not_found("Sales order not found"))?,
        ),
    };
    if let Some(id) = source.invoice_id() {
        tax_invoices::lock(tx, id)?;
    }
    Ok(source)
}

pub fn assert_invoice_can_fulfil(invoice: &TaxInvoice) -> Result<()> {
    assert_operational_document(invoice.is_archive)?;
    assert_invoice_fulfillable(
        &invoice.invoice_number,
        invoice.total_inc_vat,
        invoice.amount_paid,
        invoice.amount_credited,
    )
}

/// The invoice's quantities remaining after completed returns, shared with Picks.
pub fn deliverable_invoice_lines(
    tx: &mut Tx<'_>,
    invoice: &TaxInvoice,
) -> Result<Vec<(InvoiceLine, i32)>> {
    let lines = outstanding(tx, invoice.id)?;
    if lines.is_empty() {
        return Err(Error::validation(format!(
            "{} was returned in full, so there is nothing to fulfil.",
            invoice.invoice_number
        )));
    }
    Ok(lines)
}

fn outstanding(tx: &mut Tx<'_>, invoice: Uuid) -> Result<Vec<(InvoiceLine, i32)>> {
    let returns = db::returned_qty_by_invoice_line(tx, invoice)?;
    Ok(tax_invoices::lines(tx, invoice)?
        .into_iter()
        .filter_map(|line| {
            let qty = i64::from(line.qty) - returns.get(&line.id).copied().unwrap_or_default();
            (qty > 0).then_some((line, qty as i32))
        })
        .collect())
}

fn source_lines(tx: &mut Tx<'_>, source: &Source, strict_invoice: bool) -> Result<Vec<SourceLine>> {
    Ok(match source {
        Source::Invoice(invoice) => {
            let lines = if strict_invoice {
                deliverable_invoice_lines(tx, invoice)?
            } else {
                outstanding(tx, invoice.id)?
            };
            lines
                .into_iter()
                .map(|(line, qty)| SourceLine {
                    id: line.id,
                    sku_id: line.sku_id,
                    qty,
                    description: line.description,
                })
                .collect()
        }
        Source::Layby(layby) => laybys::lines(tx, &[layby.id])?
            .into_iter()
            .map(|line| SourceLine {
                id: line.id,
                sku_id: Some(line.sku_id),
                qty: line.qty,
                description: String::new(),
            })
            .collect(),
        Source::SalesOrder(order) => sales_orders::lines(tx, &[order.id])?
            .into_iter()
            .map(|line| SourceLine {
                id: line.id,
                sku_id: Some(line.sku_id),
                qty: line.qty,
                description: line.description,
            })
            .collect(),
    })
}

fn checked_picks(
    tx: &mut Tx<'_>,
    source: &Source,
    location: Uuid,
    sku_ids: &[Uuid],
) -> std::result::Result<Vec<PickRecord>, DeliveryError> {
    let layby = match source {
        Source::Layby(row) => Some(row.id),
        _ => None,
    };
    let sales_order = match source {
        Source::SalesOrder(row) => Some(row.id),
        _ => None,
    };
    let rows =
        pick_rows::lock_delivery_picks(tx, sku_ids, source.invoice_id(), layby, sales_order)?;
    let ids = rows.iter().map(|row| row.pick.id).collect::<Vec<_>>();
    let linked = picks::staging_transfers(tx, &ids, false)?;
    let mut destinations = BTreeSet::new();
    for row in &rows {
        let transfers = linked
            .get(&row.pick.id)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let coverage = row
            .pick
            .staging_location_id
            .filter(|_| row.status == PickStatus::Staged)
            .and_then(|destination| staging_coverage(&row.pick, destination, transfers));
        if !coverage.is_some_and(|coverage| coverage.ready()) {
            return Err(DeliveryError::Staging(format!(
                "Finish staging pick {} before continuing this delivery. Retry staging if a transfer was cancelled.",
                row.pick.number
            )));
        }
        destinations.extend(row.pick.staging_location_id);
    }
    if destinations.len() > 1 {
        return Err(DeliveryError::Staging("Kit picks are staged at different locations. Reconcile their staging locations before continuing this delivery.".into()));
    }
    for row in &rows {
        if let Some(id) = row.pick.staging_location_id.filter(|&id| id != location) {
            let team = tx.team_id()?;
            let label = locations::by_id(tx, team, id)?
                .map_or_else(|| "the pick staging location".into(), |loc| loc.name);
            return Err(DeliveryError::Rebook(format!(
                "Pick {} is staged at {label}. Use that staging location. Cancel and recreate a delivery recorded elsewhere.",
                row.pick.number
            )));
        }
    }
    Ok(rows)
}

fn full_pick_quantities(
    tx: &mut Tx<'_>,
    source: &Source,
    lines: &[SourceLine],
    picks: &[PickRecord],
) -> Result<Option<Quantities>> {
    let [row] = picks else {
        return Ok(None);
    };
    let pick = &row.pick;
    let required = lines.iter().map(|line| i64::from(line.qty)).sum::<i64>();
    if lines.is_empty()
        || lines.iter().any(|line| line.sku_id != pick.kit_sku_id)
        || Some(required) != pick.kit_qty.map(i64::from)
    {
        return Ok(None);
    }
    match source {
        Source::SalesOrder(_)
            if lines.len() != 1 || pick.sales_order_line_id != Some(lines[0].id) =>
        {
            return Ok(None);
        }
        Source::Layby(layby)
            if row.source_type != PickSourceType::Layby || row.source_id != Some(layby.id) =>
        {
            return Ok(None);
        }
        _ => {}
    }
    if let Some(invoice) = source.invoice_id() {
        if pick.invoice_id != Some(invoice) {
            return Ok(None);
        }
        let invoice_lines = tax_invoices::lines(tx, invoice)?;
        let sold = invoice_lines
            .iter()
            .filter(|line| {
                line.kit_fulfillment
                    .as_ref()
                    .is_some_and(|kit| kit.pick_id == Some(pick.id))
            })
            .collect::<Vec<_>>();
        if !sold.is_empty() {
            if matches!(source, Source::Invoice(_))
                && lines.iter().map(|line| line.id).collect::<BTreeSet<_>>()
                    != sold.iter().map(|line| line.id).collect::<BTreeSet<_>>()
            {
                return Ok(None);
            }
            if sold.iter().map(|line| i64::from(line.qty)).sum::<i64>() != required
                || sold.iter().any(|line| line.sku_id != pick.kit_sku_id)
            {
                return Ok(None);
            }
            return Ok(Some(quantities(
                sold.into_iter()
                    .filter_map(|line| line.kit_fulfillment.as_ref())
                    .flat_map(|kit| {
                        kit.components
                            .iter()
                            .map(|part| (Some(part.sku_id), part.qty))
                    }),
            )));
        }
        if matches!(source, Source::Invoice(_))
            && (row.source_type != PickSourceType::Invoice
                || row.source_id != Some(invoice)
                || invoice_lines
                    .iter()
                    .any(|line| line.kit_fulfillment.is_some()))
        {
            return Ok(None);
        }
    }
    Ok(Some(quantities(
        pick.lines
            .iter()
            .map(|line| (Some(line.sku_id), line.qty_needed)),
    )))
}

fn prepare(
    tx: &mut Tx<'_>,
    draft: &DeliveryDraft,
    mut overrides: Option<Vec<NewDeliveryLine>>,
) -> std::result::Result<Vec<NewDeliveryLine>, DeliveryError> {
    let team = tx.team_id()?;
    let location = locations::by_id(tx, team, draft.location_id)?
        .ok_or_else(|| Error::not_found("Location not found"))?;
    if location.is_archived {
        return Err(Error::conflict("Cannot deliver from archived location").into());
    }
    let source = lock_source(tx, draft.source)?;
    let mut lines = source_lines(tx, &source, false)?;
    let sku_ids = lines
        .iter()
        .filter_map(|line| line.sku_id)
        .collect::<Vec<_>>();
    let picks = checked_picks(tx, &source, draft.location_id, &sku_ids)?;
    if !picks.is_empty()
        && let Some(proposed) = &overrides
    {
        let source_lines = source_lines(tx, &source, true)?;
        let expected = full_pick_quantities(tx, &source, &source_lines, &picks)?;
        if expected
            != Some(quantities(
                proposed.iter().map(|line| (line.sku_id, line.qty)),
            ))
        {
            overrides = None;
        }
    }
    let duplicate = match &source {
        Source::Invoice(invoice) => {
            assert_invoice_can_fulfil(invoice)?;
            "Delivery already exists for this invoice"
        }
        Source::Layby(layby) => {
            if layby.status == LaybyStatus::Cancelled {
                return Err(Error::conflict("Layby is cancelled").into());
            }
            "Delivery already exists for this layby"
        }
        Source::SalesOrder(order) => {
            assert_operational_document(order.is_archive)?;
            if order.status == SalesOrderStatus::Cancelled {
                return Err(Error::conflict("Sales order is cancelled").into());
            }
            "Delivery already exists for this sales order"
        }
    };
    if has_active(tx, draft.source)? {
        return Err(DeliveryError::Staging(duplicate.into()));
    }
    if matches!(source, Source::Invoice(_)) && lines.is_empty() {
        lines = source_lines(tx, &source, true)?;
    }
    if let Some(lines) = overrides {
        return Ok(lines);
    }
    let labels = pick_rows::sku_labels(tx, &sku_ids)?;
    Ok(lines
        .into_iter()
        .map(|line| {
            let empty = if matches!(source, Source::Invoice(_)) {
                line.description.trim().is_empty()
            } else {
                line.description.is_empty()
            };
            let label = line.sku_id.and_then(|id| labels.get(&id));
            let description = match (empty, label) {
                (true, Some((code, name))) => {
                    if name.is_empty() {
                        code.clone()
                    } else {
                        name.clone()
                    }
                }
                _ => line.description,
            };
            NewDeliveryLine {
                sku_id: line.sku_id,
                qty: line.qty,
                description,
            }
        })
        .collect())
}

fn dispatch_coverage(
    tx: &mut Tx<'_>,
    delivery: &DeliveryResponse,
    source: &Source,
) -> std::result::Result<(), DeliveryError> {
    let lines = source_lines(tx, source, false)?;
    let sku_ids = lines
        .iter()
        .filter_map(|line| line.sku_id)
        .collect::<Vec<_>>();
    let picks = checked_picks(tx, source, delivery.location_id, &sku_ids)?;
    if picks.is_empty() {
        return Ok(());
    }
    let lines = source_lines(tx, source, true)?;
    let expected = quantities(lines.iter().map(|line| (line.sku_id, line.qty)));
    let actual = quantities(delivery.lines.iter().map(|line| (line.sku_id, line.qty)));
    if actual == expected
        || Some(&actual) == full_pick_quantities(tx, source, &lines, &picks)?.as_ref()
    {
        return Ok(());
    }
    if matches!(source, Source::SalesOrder(_)) && lines.len() > 1 {
        for pick in &picks {
            if let Some(line) = lines
                .iter()
                .find(|line| Some(line.id) == pick.pick.sales_order_line_id)
                && Some(&actual)
                    == full_pick_quantities(
                        tx,
                        source,
                        std::slice::from_ref(line),
                        std::slice::from_ref(pick),
                    )?
                    .as_ref()
            {
                return Err(DeliveryError::Rebook("Delivery quantities cover only one picked order line. Recreate it before dispatch.".into()));
            }
        }
    }
    Err(Error::conflict("Delivery quantities differ from the outstanding source document.").into())
}

fn lock_for_transition(tx: &mut Tx<'_>, id: Uuid) -> Result<(DeliveryResponse, Source)> {
    let delivery = get(tx, id)?;
    if let Some(order) = delivery.sales_order_id {
        storefront_fulfillment::lock_for_order(tx, order)?;
    }
    let source = if let Some(invoice) = delivery.invoice_id {
        DeliverySource::Invoice(invoice)
    } else if let Some(layby) = delivery.layby_id {
        DeliverySource::Layby(layby)
    } else {
        DeliverySource::SalesOrder(
            delivery
                .sales_order_id
                .ok_or_else(|| Error::internal("delivery source is missing"))?,
        )
    };
    let source = lock_source(tx, source)?;
    Ok((load(tx, id, true)?, source))
}

pub enum Transition {
    Pack(Option<i32>),
    Load,
    Complete {
        date: Option<NaiveDate>,
        tracking: Option<String>,
        carrier: Option<String>,
    },
    Cancel,
}

pub fn transition(tx: &mut Tx<'_>, id: Uuid, stage: Transition) -> Result<DeliveryResponse> {
    let (delivery, source) = lock_for_transition(tx, id)?;
    let now = tx.now();
    let mut change = Change::default();
    let target = match stage {
        Transition::Pack(carton_count) => {
            require_state(
                delivery.status == DeliveryStatus::Draft,
                "Delivery is not a draft",
            )?;
            change.carton_count = carton_count;
            DeliveryStatus::Packed
        }
        Transition::Load => {
            require_state(
                delivery.status == DeliveryStatus::Packed,
                "Delivery is not packed",
            )?;
            change.loaded_at = Some(now);
            DeliveryStatus::Loaded
        }
        Transition::Complete {
            date,
            tracking,
            carrier,
        } => {
            require_state(
                matches!(
                    delivery.status,
                    DeliveryStatus::Packed | DeliveryStatus::Loaded
                ),
                "Delivery is not packed",
            )?;
            change.delivery_date = Some(date.unwrap_or_else(|| now.shop_date()));
            change.tracking_number = tracking;
            change.carrier = carrier;
            DeliveryStatus::Delivered
        }
        Transition::Cancel => {
            if matches!(
                delivery.status,
                DeliveryStatus::Packed | DeliveryStatus::Loaded
            ) {
                match dispatch_coverage(tx, &delivery, &source) {
                    Err(DeliveryError::Rebook(_)) => {}
                    Err(error) => return Err(error.into()),
                    Ok(()) => return Err(Error::conflict("Delivery is not a draft")),
                }
            } else {
                require_state(
                    delivery.status == DeliveryStatus::Draft,
                    "Delivery is not a draft",
                )?;
            }
            DeliveryStatus::Cancelled
        }
    };
    if target != DeliveryStatus::Cancelled {
        dispatch_coverage(tx, &delivery, &source)?;
    }
    change.status = Some(target);
    db::save(tx, id, change, now)?;
    if let Some(order) = delivery.sales_order_id {
        storefront_fulfillment::record_delivery_transition(tx, order, target)?;
    }
    get(tx, id)
}

fn require_state(ok: bool, message: &'static str) -> Result<()> {
    if !ok {
        return Err(Error::conflict(message));
    }
    Ok(())
}

pub fn update_tracking(
    tx: &mut Tx<'_>,
    id: Uuid,
    tracking_number: Option<String>,
    carrier: Option<String>,
) -> Result<DeliveryResponse> {
    let delivery = get(tx, id)?;
    require_state(
        !matches!(
            delivery.status,
            DeliveryStatus::Cancelled | DeliveryStatus::Delivered
        ),
        "Cannot update tracking on this delivery",
    )?;
    let tracking_number =
        tracking_number.filter(|value| delivery.tracking_number.as_ref() != Some(value));
    let carrier = carrier.filter(|value| delivery.carrier.as_ref() != Some(value));
    if tracking_number.is_some() || carrier.is_some() {
        let now = tx.now();
        db::save(
            tx,
            id,
            Change {
                tracking_number,
                carrier,
                ..Change::default()
            },
            now,
        )?;
    }
    get(tx, id)
}
