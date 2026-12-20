//! Drafting, cancelling and completing stock returns, including the credit and stock reversal.

use std::collections::HashMap;

use rust_decimal::Decimal;
use uuid::Uuid;

use super::{
    category_accounts, credit_notes, ledger, numbering, stock_movements, stocktakes, tax_invoices,
    till_invoice_pick,
};
use crate::{
    domain::{
        accounts::CODE_INVENTORY,
        cost_audit::UnitCostAuditSource,
        error::{Error, Found, Result},
        journals::{JournalDocumentType, Posting, PostingLine, collapse},
        numbering::DocumentType,
        page::{Page, PageParams},
        stock_movements::{Place, Reason, StockCost},
        stock_returns::{
            NewStockReturn, RequestedReturnLine, RestockMovement, StockReturnDisposition,
            StockReturnListItem, StockReturnResponse, StockReturnStatus, credit_amounts,
            kit_restock, validate_lines,
        },
        tax_invoices::InvoiceLine,
        text_enum::TextEnum,
    },
    infrastructure::db::{
        Tx, location_stock, locations, sku_bom, skus, stock_returns as db, tax_invoices as invoices,
    },
};

const NOT_FOUND: &str = "Return not found";

pub fn list(
    tx: &mut Tx<'_>,
    page: &PageParams,
    status: Option<StockReturnStatus>,
) -> Result<Page<StockReturnListItem>> {
    let team = tx.team_id()?;
    db::list(tx, team, page, status)
}

pub fn list_by_ids(tx: &mut Tx<'_>, ids: &[Uuid]) -> Result<Vec<StockReturnListItem>> {
    let team = tx.team_id()?;
    db::by_ids(tx, team, ids)
}

pub fn get(tx: &mut Tx<'_>, id: Uuid) -> Result<StockReturnResponse> {
    let team = tx.team_id()?;
    let header = list_by_ids(tx, &[id])?.pop().found(NOT_FOUND)?;
    Ok(header.with_lines(db::lines(tx, team, id)?))
}

/// A storefront refund can use only a completed return tied to the same invoice and credit.
pub fn completed_for_credit(
    tx: &mut Tx<'_>,
    invoice_id: Uuid,
    credit_note_id: Uuid,
) -> Result<Option<Uuid>> {
    let team = tx.team_id()?;
    Ok(db::completed_for_credit(
        tx,
        team,
        invoice_id,
        credit_note_id,
    )?)
}

pub fn create(
    tx: &mut Tx<'_>,
    mut data: NewStockReturn,
    actor_id: Uuid,
) -> Result<StockReturnResponse> {
    let team = tx.team_id()?;
    let invoice = tax_invoices::lock(tx, data.invoice_id)?;
    invoice.require_operational()?;
    till_invoice_pick::assert_picks_confirmed(tx, invoice.id, &invoice.invoice_number)?;
    credit_notes::require_uncredited(tx, invoice.id)?;
    if db::has_active(tx, team, invoice.id)? {
        return Err(Error::conflict("This invoice already has a return"));
    }
    let location = locations::by_id(tx, team, data.location_id)?.found("Location not found")?;
    if location.is_archived {
        return Err(Error::conflict("Cannot return to archived location"));
    }
    let sold = sold_lines(tx, invoice.id)?;
    validate_lines(&data.lines, &sold)?;
    for line in &mut data.lines {
        if let Some(sku_id) = sold[&line.invoice_line_id].sku_id {
            line.sku_id = Some(sku_id);
        } else if let Some(sku_id) = line.sku_id {
            skus::by_id(tx, team, sku_id)?.found("SKU not found")?;
        }
    }
    if data.disposition == StockReturnDisposition::Restock {
        restock_movements(tx, invoice.id, location.id, &data.lines, &sold)?;
    }
    let number = numbering::allocate(tx, DocumentType::StockReturn)?;
    let (id, now) = (Uuid::new_v4(), tx.now());
    db::insert(tx, team, id, &number, &data, actor_id, now)?;
    get(tx, id)
}

pub fn complete(tx: &mut Tx<'_>, id: Uuid, actor_id: Uuid) -> Result<StockReturnResponse> {
    let team = tx.team_id()?;
    let invoice_id = db::invoice_id(tx, team, id)?.found(NOT_FOUND)?;
    let invoice = tax_invoices::lock(tx, invoice_id)?;
    let row = lock_draft(tx, team, id)?;
    if row.lines.is_empty() {
        return Err(Error::validation("Return has no lines"));
    }
    credit_notes::require_uncredited(tx, invoice.id)?;
    till_invoice_pick::assert_picks_confirmed(tx, invoice.id, &invoice.invoice_number)?;
    let sold = sold_lines(tx, invoice.id)?;
    let lines: Vec<_> = row.lines.iter().map(RequestedReturnLine::from).collect();
    validate_lines(&lines, &sold)?;
    let mut movements = if row.disposition == StockReturnDisposition::Restock {
        let movements = restock_movements(tx, invoice.id, row.location_id, &lines, &sold)?;
        stocktakes::assert_location_unlocked(tx, row.location_id)?;
        movements
    } else {
        Vec::new()
    };
    let credit = credit_notes::issue(
        tx,
        &invoice,
        Some(row.reason.as_str().into()),
        &credit_amounts(&lines, &sold),
    )?;
    let now = tx.now();
    db::set_status(
        tx,
        team,
        id,
        StockReturnStatus::Completed,
        Some(credit.id),
        now,
    )?;

    let memo = format!("Return {} restock", row.return_number);
    let reason = Reason::new(actor_id, UnitCostAuditSource::Return, &memo);
    let mut cogs = Vec::new();
    let mut total = Decimal::ZERO;
    movements.sort_by_key(|movement| movement.sku_id);
    for movement in movements {
        stock_movements::put_in(
            tx,
            Place::new(movement.sku_id, row.location_id),
            movement.qty,
            Some(movement.unit_cost_zar),
            &reason,
        )?;
        total += movement.cogs_zar;
        cogs.push(PostingLine::credit(movement.cogs_code, movement.cogs_zar));
    }
    if total > Decimal::ZERO {
        cogs.insert(0, PostingLine::debit(CODE_INVENTORY, total));
        let cogs = collapse(&cogs);
        let memo = format!("COGS reverse for return {}", row.return_number);
        ledger::post(
            tx,
            &Posting::new(JournalDocumentType::CreditNote, credit.id, &memo, &cogs)
                .on(credit.issue_date),
        )?;
    }
    get(tx, id)
}

pub fn cancel(tx: &mut Tx<'_>, id: Uuid) -> Result<StockReturnResponse> {
    let team = tx.team_id()?;
    let row = lock_draft(tx, team, id)?;
    let now = tx.now();
    db::set_status(
        tx,
        team,
        id,
        StockReturnStatus::Cancelled,
        row.credit_note_id,
        now,
    )?;
    get(tx, id)
}

fn lock_draft(tx: &mut Tx<'_>, team: Uuid, id: Uuid) -> Result<StockReturnResponse> {
    db::lock(tx, team, id)?.found(NOT_FOUND)?;
    let row = get(tx, id)?;
    if row.status != StockReturnStatus::Draft {
        return Err(Error::conflict("Return is not a draft"));
    }
    Ok(row)
}

fn sold_lines(tx: &mut Tx<'_>, invoice_id: Uuid) -> Result<HashMap<Uuid, InvoiceLine>> {
    Ok(invoices::lines(tx, invoice_id)?
        .into_iter()
        .map(|line| (line.id, line))
        .collect())
}

fn restock_movements(
    tx: &mut Tx<'_>,
    invoice: Uuid,
    location: Uuid,
    lines: &[RequestedReturnLine],
    sold: &HashMap<Uuid, InvoiceLine>,
) -> Result<Vec<RestockMovement>> {
    let team = tx.team_id()?;
    let categories = category_accounts::posting(tx)?;
    let mut movements = Vec::new();
    for line in lines {
        let source = &sold[&line.invoice_line_id];
        if source.till_no_stock_required {
            continue;
        }
        let sku_id = source
            .sku_id
            .ok_or_else(|| Error::validation("Restock is only available for till sales"))?;
        if let Some(kit) = &source.kit_fulfillment {
            movements.extend(kit_restock(kit, source.qty, line.qty)?);
            continue;
        }
        let cost = match source.unit_cost_zar {
            Some(cost) => cost,
            None => {
                if !sku_bom::list_by_parent(tx, sku_id)?.is_empty()
                    || db::has_till_kit_pick(tx, team, invoice, sku_id)?
                {
                    return Err(Error::validation(
                        "This kit's original stock movements are unavailable. Select Write off to credit it.",
                    ));
                }
                location_stock::by_sku_and_location(tx, sku_id, location)?
                    .and_then(|stock| stock.unit_cost_zar)
                    .ok_or_else(|| Error::validation("Original stock cost is unavailable for this line. Select Write off to credit it."))?
            }
        };
        let sku = skus::by_id(tx, team, sku_id)?;
        let category = sku.as_ref().and_then(|sku| sku.category.as_deref());
        let qty = Decimal::from(line.qty);
        movements.push(RestockMovement {
            sku_id,
            qty,
            unit_cost_zar: cost,
            cogs_code: categories.cogs_code(category).to_owned(),
            cogs_zar: StockCost {
                qty,
                unit_cost_zar: Some(cost),
            }
            .total_zar()?,
        });
    }
    if movements.is_empty() {
        return Err(Error::validation(
            "Non-stock till services cannot be restocked. Select Write off.",
        ));
    }
    Ok(movements)
}
