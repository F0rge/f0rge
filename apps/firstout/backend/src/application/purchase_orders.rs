//! Purchase-order lifecycle, commercial documents, and stock receipt.

use std::collections::{BTreeMap, HashMap, HashSet};

use bigdecimal::BigDecimal;
use rust_decimal::Decimal;
use uuid::Uuid;

use super::{
    bills, books_periods, cost_audit, numbering, settings, skus, stock_movements, stocktakes,
    suppliers, team_settings,
};
use crate::{
    domain::{
        cost_audit::{CostChange, OrderLine as AuditLine, UnitCostAuditSource},
        error::{Error, Found, Result},
        landed_cost::{
            compute_landed_unit_costs, convert_landing_amount_to_zar, exact_factory_subtotal,
            landed_cost_spelling, landing_approval_total_zar, stored_unit_cost,
            validate_landing_bill_storage,
        },
        money::wide_decimal,
        numbering::DocumentType,
        page::{Page, PageParams},
        party_archive::assert_supplier_active,
        permissions::USERS_MANAGE,
        purchase_orders::{
            LandingUpload, LineWrite, NewPurchaseOrder, OrderLine, PurchaseOrder,
            PurchaseOrderListItem, PurchaseOrderResponse, PurchaseOrderStatus as Status,
            SupplierOrderDocument, SupplierOrderLine, convert_to_zar, nonblank,
            require_complete_lines,
        },
        sku_changes::NewSku,
        sku_supplier_prices::SupplierPrice,
        skus::Sku,
        stock_movements::{Place, Reason},
        suppliers::{Supplier, normalize_currency, require_proforma_currency},
        text::strip,
        text_enum::TextEnum,
    },
    infrastructure::{
        db::{
            Tx, locations, proformas, purchase_orders as orders, sku_supplier_prices,
            suppliers as supplier_rows,
        },
        pdf::{
            packing_sheet::{self, PackingLine},
            purchase_order,
        },
        storage::already_exists,
    },
};

pub fn list(
    tx: &mut Tx<'_>,
    params: &PageParams,
    status: Option<Status>,
    needs_skus: bool,
) -> Result<Page<PurchaseOrderListItem>> {
    Ok(orders::list(tx, params, status, needs_skus)?)
}

/// The order headers and their line counts for record workspace hydration.
pub fn list_by_ids(tx: &mut Tx<'_>, ids: &[Uuid]) -> Result<Vec<PurchaseOrderListItem>> {
    Ok(orders::by_ids(tx, ids)?)
}

/// The detail projection, including the Books bills that may still be linked to it.
pub fn get(tx: &mut Tx<'_>, id: Uuid) -> Result<PurchaseOrderResponse> {
    let mut response = read_response(tx, id)?;
    response.linked_bills = bills::linked_to_order(tx, id)?;
    let billed: HashMap<_, _> = response
        .linked_bills
        .iter()
        .map(|link| (strip(&link.supplier_ref).to_lowercase(), link.id))
        .collect();
    for bill in &mut response.bills {
        bill.bill_id = billed
            .get(&strip(&bill.invoice_number).to_lowercase())
            .copied();
    }
    Ok(response)
}

fn find(tx: &mut Tx<'_>, id: Uuid, lock: bool) -> Result<PurchaseOrder> {
    orders::get(tx, id, lock)?.found("Purchase order not found")
}

fn read_response(tx: &mut Tx<'_>, id: Uuid) -> Result<PurchaseOrderResponse> {
    let order = find(tx, id, false)?;
    let supplier = suppliers::get(tx, order.supplier_id)?;
    let lines = orders::lines(tx, id)?;
    let bills = orders::landing_bills(tx, id)?;
    Ok(order.into_response(supplier.name, lines, bills))
}

fn commit_and_read(tx: &mut Tx<'_>, id: Uuid) -> Result<PurchaseOrderResponse> {
    tx.checkpoint()?;
    read_response(tx, id)
}

pub fn create(tx: &mut Tx<'_>, mut data: NewPurchaseOrder) -> Result<PurchaseOrderResponse> {
    // Initializing settings can commit. Do it before taking either of the reference locks.
    let threshold = team_settings::get_or_create(tx)?.po_approval_threshold_zar;
    let supplier = suppliers::get(tx, data.supplier_id)?;
    assert_supplier_active(supplier.is_archived)?;
    if let Some(id) = data.proforma_id {
        let proforma = proformas::get(tx, id, true)?.found("Proforma not found")?;
        if proforma.is_archived {
            return Err(Error::validation(
                "Restore the proforma before using it on a new purchase order",
            ));
        }
        if proforma.supplier_id != data.supplier_id {
            return Err(Error::validation(
                "Proforma must belong to the same supplier",
            ));
        }
        require_proforma_currency(&proforma.currency, Some(&supplier.default_currency))?;
    }
    let catalogue = validate_lines(tx, &data.lines, &[])?;
    fill_codes(tx, data.supplier_id, &catalogue, &mut data.lines)?;
    let total = factory_total(tx, &supplier, &data.lines)?;
    let requires_approval = threshold.is_some_and(|cap| total.is_none_or(|amount| amount > cap))
        && !tx.may(USERS_MANAGE);
    let status = if data.submit_for_approval
        || requires_approval
        || data.lines.iter().any(|line| line.sku_id.is_none())
    {
        Status::PendingApproval
    } else {
        Status::Open
    };
    let number = numbering::allocate(tx, DocumentType::PurchaseOrder)?;
    let id = Uuid::new_v4();
    let now = tx.now();
    orders::insert(tx, id, &number, &data, status, now)?;
    let ids = orders::insert_lines(tx, id, &data.lines, now)?;
    let mut response = commit_and_read(tx, id)?;
    // The legacy loop holds only the final inserted line through the response reload.
    if let Some((id, write)) = ids.into_iter().zip(data.lines).next_back()
        && let Some(spelling) = write.factory_amount_spelling
        && let Some(line) = response.lines.iter_mut().find(|line| line.id == id)
    {
        line.factory_unit_amount = Some(spelling);
    }
    Ok(response)
}

pub fn update_pending(
    tx: &mut Tx<'_>,
    id: Uuid,
    reference: Option<Option<String>>,
    notes: Option<Option<String>>,
    mut lines: Vec<LineWrite>,
) -> Result<PurchaseOrderResponse> {
    skus::lock(tx, &[])?;
    let order = find(tx, id, false)?;
    ensure_pending_edit(&order)?;
    let existing = orders::lines(tx, id)?;
    let catalogue = validate_lines(tx, &lines, &existing)?;
    fill_codes(tx, order.supplier_id, &catalogue, &mut lines)?;
    let now = tx.now();
    let tidy = |value: Option<String>| nonblank(value.as_deref());
    let mut header = Some((reference.map(tidy), notes.map(tidy)));
    let mut stored: HashMap<_, _> = existing
        .into_iter()
        .map(|line| (line.row.id, line.row))
        .collect();
    let mut seen = HashSet::new();
    // Python flushes staged edits when it inserts a new line. Within each flush,
    // the last edit to an existing line wins, even when it restores the prior values.
    for batch in lines.split_inclusive(|line| line.id.is_none()) {
        let mut edits = BTreeMap::new();
        for line in batch {
            if let Some(line_id) = line.id {
                stored
                    .get(&line_id)
                    .found("Purchase order line not found")?;
                edits.insert(line_id, line);
            }
        }
        if let Some((reference, notes)) = header.take() {
            orders::edit_header(tx, &order, reference, notes, now)?;
        }
        for (line_id, edit) in edits {
            let before = stored
                .get_mut(&line_id)
                .found("Purchase order line not found")?;
            *before = orders::edit_line(tx, before, edit, now)?;
            seen.insert(line_id);
        }
        if let Some(new) = batch.last().filter(|line| line.id.is_none()) {
            seen.extend(orders::insert_lines(
                tx,
                id,
                std::slice::from_ref(new),
                now,
            )?);
        }
    }
    orders::delete_lines(tx, id, &seen)?;
    let mut response = commit_and_read(tx, id)?;
    // The existing-line map in the legacy edit retains each line's final assignment.
    let mut edited_amounts: HashMap<_, _> = lines
        .into_iter()
        .filter_map(|line| Some((line.id?, line.factory_amount_spelling?)))
        .collect();
    for line in &mut response.lines {
        if let Some(spelling) = edited_amounts.remove(&line.id) {
            line.factory_unit_amount = Some(spelling);
        }
    }
    Ok(response)
}

pub fn create_line_sku(
    tx: &mut Tx<'_>,
    id: Uuid,
    line_id: Uuid,
    mut new: NewSku,
) -> Result<PurchaseOrderResponse> {
    let order = find(tx, id, false)?;
    ensure_pending_edit(&order)?;
    let old = orders::lines(tx, id)?;
    let line = old
        .iter()
        .find(|line| line.row.id == line_id)
        .found("Purchase order line not found")?;
    if line.row.sku_id.is_some() {
        return Err(Error::conflict("This line already has a SKU."));
    }
    let code = nonblank(line.row.supplier_code.as_deref());
    new.supplier_ref = code.as_ref().map(|code| code.chars().take(64).collect());
    let user = tx.user_id()?;
    let created = skus::create_and_reload(tx, &new, user)?;
    // SKU creation committed independently. The assignment must re-lock and validate the SKU.
    let created = skus::lock_one(tx, created.id)?;
    if created.is_archived {
        return Err(Error::validation(format!(
            "Restore SKU {} before assigning it to a purchase order",
            created.our_ref
        )));
    }
    let order = find(tx, id, false)?;
    let current = orders::lines(tx, id)?;
    let line = current
        .iter()
        .find(|line| line.row.id == line_id)
        .found("Purchase order line not found")?;
    let now = tx.now();
    skus::retain_purchase_order_supplier(tx, &created, order.supplier_id)?;
    sku_supplier_prices::insert(
        tx,
        &SupplierPrice {
            id: Uuid::new_v4(),
            sku_id: created.id,
            supplier_id: order.supplier_id,
            supplier_sku: code,
            latest_price: line.row.factory_unit_amount,
            fixed_price: None,
            min_order_qty: None,
            pack_multiple: None,
            updated_at: now,
        },
    )?;
    orders::assign_sku(tx, line_id, created.id, now)?;
    commit_and_read(tx, id)
}

fn ensure_pending_edit(order: &PurchaseOrder) -> Result<()> {
    order.operational()?;
    if order.status != Status::PendingApproval {
        return Err(Error::conflict(
            "Only a purchase order waiting for approval can be edited.",
        ));
    }
    Ok(())
}

pub fn approve(tx: &mut Tx<'_>, id: Uuid) -> Result<PurchaseOrderResponse> {
    approval(tx, id, Status::Open)
}

pub fn reject(tx: &mut Tx<'_>, id: Uuid) -> Result<PurchaseOrderResponse> {
    approval(tx, id, Status::Rejected)
}

fn approval(tx: &mut Tx<'_>, id: Uuid, status: Status) -> Result<PurchaseOrderResponse> {
    let order = find(tx, id, false)?;
    order.operational()?;
    if order.status != Status::PendingApproval {
        return Err(Error::conflict("Purchase order is not pending approval"));
    }
    if status == Status::Open {
        require_complete_lines(&orders::lines(tx, id)?, "approving")?;
    }
    let now = tx.now();
    orders::set_status(tx, &order, status, now)?;
    commit_and_read(tx, id)
}

pub fn mark_on_water(tx: &mut Tx<'_>, id: Uuid) -> Result<PurchaseOrderResponse> {
    let order = find(tx, id, false)?;
    order.operational()?;
    let lines = orders::lines(tx, id)?;
    require_complete_lines(&lines, "this step")?;
    if order.status != Status::Open {
        return Err(Error::conflict("Purchase order is not open"));
    }
    let now = tx.now();
    orders::set_status(tx, &order, Status::OnWater, now)?;
    for line in lines {
        if let Some(sku_id) = line.row.sku_id {
            stock_movements::add_on_order(tx, sku_id, line.row.qty)?;
        }
    }
    commit_and_read(tx, id)
}

pub fn land(
    tx: &mut Tx<'_>,
    id: Uuid,
    fx: &BigDecimal,
    fx_spelling: String,
    uploads: &[LandingUpload; 3],
) -> Result<PurchaseOrderResponse> {
    if *fx <= 0 {
        return Err(Error::validation("fx_to_zar must be positive"));
    }
    let order = find(tx, id, false)?;
    order.operational()?;
    let lines = orders::lines(tx, id)?;
    require_complete_lines(&lines, "this step")?;
    if order.status != Status::OnWater {
        return Err(Error::conflict("Purchase order must be on water to land"));
    }
    let supplier = suppliers::get(tx, order.supplier_id)?;
    let currencies = [
        normalize_currency(
            uploads[0]
                .currency
                .as_deref()
                .filter(|value| !value.is_empty())
                .or(Some(&supplier.default_currency)),
        ),
        normalize_currency(uploads[1].currency.as_deref()),
        normalize_currency(uploads[2].currency.as_deref()),
    ];
    if currencies
        .iter()
        .filter(|currency| currency.as_str() != "ZAR")
        .collect::<HashSet<_>>()
        .len()
        > 1
    {
        return Err(Error::validation(
            "One exchange rate can only convert one foreign currency.",
        ));
    }
    let line_amounts: Vec<_> = lines
        .iter()
        .map(|line| {
            line.row
                .factory_unit_amount
                .map(|price| (line.row.qty, price))
                .ok_or_else(|| Error::internal("Missing factory unit amount on a landing line"))
        })
        .collect::<Result<_>>()?;
    let exact_subtotal = exact_factory_subtotal(&line_amounts);
    let cap = team_settings::get_or_create(tx)?.po_approval_threshold_zar;
    if let Some(cap) = cap.filter(|cap| {
        !tx.may(USERS_MANAGE)
            && landing_approval_total_zar(&exact_subtotal, &uploads[0].amount, &currencies[0], fx)
                > wide_decimal(*cap)
    }) {
        return Err(Error::conflict(format!(
            "Purchase order total exceeds approval threshold ({cap} ZAR)"
        )));
    }
    if uploads.iter().any(|file| file.pdf.is_empty()) {
        return Err(Error::validation("All three bill PDFs are required"));
    }
    let bills_zar = std::array::from_fn(|i| {
        convert_landing_amount_to_zar(uploads[i].amount.clone(), &currencies[i], fx)
    });
    let landed = compute_landed_unit_costs(&line_amounts, bills_zar, exact_subtotal)?;
    let now = tx.now();
    let user_id = tx.user_id()?;
    let note = format!("Landed on {}", order.po_number);
    for (index, (line, wide_cost)) in lines.iter().zip(&landed).enumerate() {
        if *wide_cost <= 0 {
            return Err(Error::validation("Computed unit cost must be positive"));
        }
        if index == 0 {
            // The first audit insert flushes the header after this line's validation.
            orders::land(tx, &order, fx, now)?;
        }
        let sku_id = line.row.sku_id.found("SKU not found")?;
        let cost = stored_unit_cost(wide_cost)?;
        orders::cost_line(tx, line.row.id, cost, now)?;
        cost_audit::record(
            tx,
            &CostChange {
                sku_id,
                location_id: None,
                order_line: Some(AuditLine {
                    po_id: id,
                    po_line_id: line.row.id,
                }),
                old_cost_zar: None,
                new_cost_zar: cost,
                changed_by_user_id: user_id,
                source: UnitCostAuditSource::Land,
                note: Some(&note),
            },
        )?;
    }
    let tenant = tx.team_id()?;
    for bill in uploads {
        validate_landing_bill_storage(&bill.amount)?;
    }
    for (bill, currency) in uploads.iter().zip(currencies) {
        let path = format!(
            "landing-bills/{id}/{}-{}.pdf",
            bill.kind.as_str(),
            Uuid::new_v4()
        );
        let key = tx.ports().storage.save(tenant, &path, &bill.pdf)?;
        orders::insert_bill(tx, id, bill, &currency, &key, now)?;
    }
    let mut response = commit_and_read(tx, id)?;
    response.fx_to_zar = Some(fx_spelling);
    let mut unit_costs: HashMap<_, _> = lines
        .into_iter()
        .zip(landed)
        .map(|(line, cost)| (line.row.id, cost))
        .collect();
    for line in &mut response.lines {
        if let Some(wide_cost) = unit_costs.remove(&line.id) {
            line.unit_cost_zar = Some(landed_cost_spelling(&wide_cost));
        }
    }
    // Legacy has already loaded the empty bill relationship when it inserts these three
    // unique bill kinds. The committed bills appear in a later request.
    response.bills.clear();
    Ok(response)
}

pub fn receive(
    tx: &mut Tx<'_>,
    id: Uuid,
    location: Uuid,
    bin: Option<Uuid>,
) -> Result<PurchaseOrderResponse> {
    let today = tx.today();
    books_periods::assert_date_postable(tx, today)?;
    stocktakes::assert_location_unlocked(tx, location)?;
    let order = find(tx, id, true)?;
    order.operational()?;
    let lines = orders::lines(tx, id)?;
    require_complete_lines(&lines, "this step")?;
    if order.status == Status::Received {
        return Err(Error::conflict("Purchase order already received"));
    }
    if order.status != Status::Landed {
        return Err(Error::conflict("Landed cost is required before receive"));
    }
    let tenant = tx.team_id()?;
    let destination = locations::by_id(tx, tenant, location)?.found("Location not found")?;
    if destination.is_archived {
        return Err(Error::conflict("Cannot receive into archived location"));
    }
    let now = tx.now();
    let user_id = tx.user_id()?;
    orders::receive(tx, &order, location, now)?;
    let note = format!("Received {} into location", order.po_number);
    for line in lines {
        let Some(sku_id) = line.row.sku_id else {
            continue;
        };
        let why =
            Reason::new(user_id, UnitCostAuditSource::Receive, &note).for_order_line(AuditLine {
                po_id: id,
                po_line_id: line.row.id,
            });
        stock_movements::receive_ordered(
            tx,
            Place::new(sku_id, location).in_bin(bin),
            line.row.qty,
            line.row.unit_cost_zar,
            &why,
        )?;
    }
    commit_and_read(tx, id)
}

pub fn packing_pdf(tx: &mut Tx<'_>, id: Uuid) -> Result<Vec<u8>> {
    let order = find(tx, id, false)?;
    order.operational()?;
    let lines = orders::lines(tx, id)?;
    require_complete_lines(&lines, "this step")?;
    let packing: Vec<_> = lines
        .into_iter()
        .map(|line| {
            let sku = line.sku.found("SKU not found")?;
            Ok(PackingLine {
                our_ref: sku.our_ref,
                our_barcode: sku.our_barcode,
                name: sku.name,
                fabric: sku.fabric,
                qty: line.row.qty,
                carton_count: sku.carton_count,
            })
        })
        .collect::<Result<_>>()?;
    let bytes = packing_sheet::build(&order.po_number, &packing, &settings::seller_details(tx)?);
    let key = format!("packing-sheets/{id}.pdf");
    match tx.ports().storage.save(tx.team_id()?, &key, &bytes) {
        Err(error) if !already_exists(&error) => Err(error),
        _ => Ok(bytes),
    }
}

pub fn supplier_pdf(tx: &mut Tx<'_>, id: Uuid) -> Result<(String, Vec<u8>)> {
    let order = find(tx, id, false)?;
    if !order.source_currency_known() {
        return Err(Error::conflict(
            "Historical source did not provide currency; commercial PDF is unavailable",
        ));
    }
    let lines = orders::lines(tx, id)?;
    if lines
        .iter()
        .any(|line| line.row.factory_unit_amount.is_none())
    {
        return Err(Error::conflict(
            "Verified unit prices are unavailable; commercial PDF is unavailable",
        ));
    }
    if order.status == Status::Rejected {
        return Err(Error::conflict(
            "A rejected purchase order cannot be downloaded.",
        ));
    }
    let supplier = suppliers::get(tx, order.supplier_id)?;
    let currency = normalize_currency(Some(&supplier.default_currency));
    let date = order
        .ordered_at
        .map_or(order.created_at.date(), |stamp| stamp.0.date_naive());
    let seller = settings::seller_details(tx)?;
    let lines = lines
        .into_iter()
        .map(|line| {
            let code = resolve_code(
                tx,
                order.supplier_id,
                line.row.sku_id,
                line.row.supplier_code.as_deref(),
                None,
            )?;
            Ok(SupplierOrderLine {
                supplier_code: code,
                description: line.description().into(),
                our_ref: line.sku.as_ref().map(|sku| sku.our_ref.clone()),
                fabric: nonblank(line.sku.as_ref().map(|sku| sku.fabric.as_str()))
                    .filter(|fabric| fabric != "-"),
                notes: nonblank(line.row.notes.as_deref()),
                qty: line.row.qty,
                unit_price: line
                    .row
                    .factory_unit_amount
                    .ok_or_else(|| Error::internal("Missing factory unit amount"))?,
            })
        })
        .collect::<Result<_>>()?;
    let filename = format!("{}.pdf", order.po_number);
    let document = SupplierOrderDocument {
        po_number: order.po_number,
        date,
        status: order.status,
        supplier_name: supplier.name,
        supplier_ref: nonblank(order.supplier_ref.as_deref()),
        currency,
        notes: nonblank(order.notes.as_deref()),
        lines,
    };
    Ok((
        filename,
        purchase_order::build(&document, &seller).map_err(Error::internal)?,
    ))
}

fn factory_total(
    tx: &mut Tx<'_>,
    supplier: &Supplier,
    lines: &[LineWrite],
) -> Result<Option<Decimal>> {
    let total: Decimal = lines
        .iter()
        .map(|line| Decimal::from(line.qty) * line.factory_unit_amount)
        .sum();
    let currency = normalize_currency(Some(&supplier.default_currency));
    if currency == "ZAR" {
        return Ok(Some(total));
    }
    Ok(orders::latest_fx(tx, supplier.id)?.map(|fx| convert_to_zar(total, &currency, fx)))
}

fn validate_lines(
    tx: &mut Tx<'_>,
    lines: &[LineWrite],
    previous: &[OrderLine],
) -> Result<HashMap<Uuid, Sku>> {
    if lines.is_empty() {
        return Err(Error::validation("At least one line is required"));
    }
    let ids: Vec<_> = lines.iter().filter_map(|line| line.sku_id).collect();
    let catalogue: HashMap<_, _> = skus::lock(tx, &ids)?
        .into_iter()
        .map(|sku| (sku.id, sku))
        .collect();
    if ids.iter().collect::<HashSet<_>>().len() != ids.len() {
        return Err(Error::validation("Duplicate SKU lines are not allowed"));
    }
    for line in lines {
        if let Some(id) = line.sku_id {
            let sku = catalogue.get(&id).found("SKU not found")?;
            let prior = previous.iter().find(|row| Some(row.row.id) == line.id);
            if sku.is_archived
                && prior.is_none_or(|row| {
                    row.row.sku_id != Some(id) || Decimal::from(line.qty) > row.row.qty
                })
            {
                return Err(Error::validation(format!(
                    "Restore SKU {} before adding or increasing a purchase order line",
                    sku.our_ref
                )));
            }
        } else if nonblank(line.description.as_deref()).is_none() {
            return Err(Error::validation(
                "A line without a SKU needs a description.",
            ));
        }
    }
    Ok(catalogue)
}

fn fill_codes(
    tx: &mut Tx<'_>,
    supplier: Uuid,
    catalogue: &HashMap<Uuid, Sku>,
    lines: &mut [LineWrite],
) -> Result<()> {
    for line in lines {
        let sku = line.sku_id.and_then(|id| catalogue.get(&id));
        line.supplier_code = resolve_code(
            tx,
            supplier,
            line.sku_id,
            line.supplier_code.as_deref(),
            sku,
        )?;
    }
    Ok(())
}

fn resolve_code(
    tx: &mut Tx<'_>,
    supplier: Uuid,
    sku: Option<Uuid>,
    given: Option<&str>,
    known: Option<&Sku>,
) -> Result<Option<String>> {
    let given = nonblank(given);
    let Some(sku_id) = sku.filter(|_| given.is_none()) else {
        return Ok(given);
    };
    let tenant = tx.team_id()?;
    if let Some(code) =
        nonblank(supplier_rows::supplier_code_for_sku(tx, tenant, supplier, sku_id)?.as_deref())
    {
        return Ok(Some(code));
    }
    let fallback = match known {
        Some(sku) => nonblank(sku.supplier_ref.as_deref()),
        None => nonblank(skus::find(tx, sku_id)?.supplier_ref.as_deref()),
    };
    Ok(fallback)
}
