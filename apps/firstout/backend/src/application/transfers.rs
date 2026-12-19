use rust_decimal::Decimal;
use uuid::Uuid;

use super::{location_bins, numbering, permissions, picks, settings, stock_movements, stocktakes};
use crate::{
    application::{Tx, books_periods},
    domain::{
        cost_audit::UnitCostAuditSource,
        error::{Error, Result},
        numbering::DocumentType,
        permissions::{STOCK_COST_VIEW, USERS_MANAGE},
        stock_movements::{Place, Reason},
        transfers::{TransferDraft, TransferResponse, TransferStatus, receipt_quantities},
    },
    infrastructure::{
        db::{locations, transfers as db},
        pdf::transfer_note,
    },
};

fn load(tx: &mut Tx<'_>, id: Uuid, lock: bool) -> Result<TransferResponse> {
    let team = tx.team_id()?;
    db::by_id(tx, team, id, lock)?.ok_or_else(|| Error::not_found("Transfer not found"))
}

fn show_cost(tx: &mut Tx<'_>, user: Uuid) -> Result<bool> {
    permissions::current_member_has_any(tx, user, &[STOCK_COST_VIEW])
}

fn viewed(tx: &mut Tx<'_>, mut transfer: TransferResponse, user: Uuid) -> Result<TransferResponse> {
    transfer.mask_costs(show_cost(tx, user)?);
    Ok(transfer)
}

pub fn list(
    tx: &mut Tx<'_>,
    status: Option<TransferStatus>,
    to: Option<Uuid>,
    user: Uuid,
) -> Result<Vec<TransferResponse>> {
    let mut rows = db::list(tx, status, to)?;
    let show_cost = show_cost(tx, user)?;
    rows.iter_mut().for_each(|row| row.mask_costs(show_cost));
    Ok(rows)
}

/// Workspace reads use the same per-viewer cost masking as HTTP reads.
pub fn list_by_ids(tx: &mut Tx<'_>, ids: &[Uuid], user: Uuid) -> Result<Vec<TransferResponse>> {
    let show_cost = show_cost(tx, user)?;
    let mut rows = db::by_ids(tx, ids)?;
    rows.iter_mut().for_each(|row| row.mask_costs(show_cost));
    Ok(rows)
}

pub fn get(tx: &mut Tx<'_>, id: Uuid, user: Uuid) -> Result<TransferResponse> {
    let row = load(tx, id, false)?;
    viewed(tx, row, user)
}

pub fn create(tx: &mut Tx<'_>, draft: TransferDraft, user: Uuid) -> Result<TransferResponse> {
    if draft.pick_id.is_some() {
        return Err(Error::conflict("Stage the pick to create its transfers"));
    }
    stage_draft(tx, draft, user)
}

/// Make a draft in the caller's transaction; stock stays at its source.
pub fn stage_draft(tx: &mut Tx<'_>, draft: TransferDraft, user: Uuid) -> Result<TransferResponse> {
    if draft.from_location_id == draft.to_location_id {
        return Err(Error::validation(
            "Source and destination locations must differ",
        ));
    }
    active_location(tx, draft.from_location_id, false)?;
    active_location(tx, draft.to_location_id, true)?;
    for line in &draft.lines {
        if !db::sku_exists(tx, line.sku_id)? {
            return Err(Error::not_found("SKU not found"));
        }
        if line.from_bin_id.is_some() {
            location_bins::resolve_for_movement(
                tx,
                draft.from_location_id,
                line.from_bin_id,
                false,
            )?;
        }
        if line.to_bin_id.is_some() {
            location_bins::resolve_for_movement(tx, draft.to_location_id, line.to_bin_id, true)?;
        }
    }
    if let Some(pick_id) = draft.pick_id {
        picks::lock(tx, pick_id)?;
    }
    let number = numbering::allocate(tx, DocumentType::Transfer)?;
    let (team, now) = (tx.team_id()?, tx.now());
    let id = db::insert(tx, team, user, &number, draft, now)?;
    load(tx, id, false)
}

/// Withdraw stock and snapshot its cost. Public dispatch must recheck linkage under lock.
pub fn stage_dispatch(
    tx: &mut Tx<'_>,
    id: Uuid,
    user: Uuid,
    standalone_only: bool,
) -> Result<TransferResponse> {
    books_periods::assert_date_postable(tx, tx.now().shop_date())?;
    let transfer = load(tx, id, true)?;
    transfer.require_status(TransferStatus::Draft, "Transfer is not a draft")?;
    if standalone_only && transfer.pick_id.is_some() {
        return Err(Error::conflict(
            "Cancel this draft and stage the pick to dispatch its stock",
        ));
    }
    stocktakes::assert_location_unlocked(tx, transfer.from_location_id)?;
    stocktakes::assert_location_unlocked(tx, transfer.to_location_id)?;
    active_location(tx, transfer.from_location_id, false)?;
    active_location(tx, transfer.to_location_id, true)?;
    let reason = Reason::new(user, UnitCostAuditSource::Receive, "Transfer out").unaudited();
    let now = tx.now();
    for line in transfer.lines_in_movement_order() {
        let place = Place::new(line.sku_id, transfer.from_location_id).in_bin(line.from_bin_id);
        let cost = stock_movements::take_out(tx, place, line.qty_dispatched.0, &reason)?
            .unit_cost_zar
            .ok_or_else(|| Error::conflict("Source location has no unit cost for this SKU"))?;
        db::save_dispatch_cost(tx, line.id, cost, now)?;
    }
    db::mark_dispatched(tx, id, user, now)?;
    get(tx, id, user)
}

/// Commit this receipt before asking Picks to stage a linked document.
pub fn stage_receipt(
    tx: &mut Tx<'_>,
    id: Uuid,
    input: Vec<(Uuid, Decimal)>,
    user: Uuid,
) -> Result<TransferResponse> {
    books_periods::assert_date_postable(tx, tx.now().shop_date())?;
    let transfer = load(tx, id, true)?;
    transfer.require_status(TransferStatus::InTransit, "Transfer is not in transit")?;
    stocktakes::assert_location_unlocked(tx, transfer.to_location_id)?;
    active_location(tx, transfer.to_location_id, true)?;
    let quantities = receipt_quantities(&transfer.lines, input)?;
    let name = db::display_name(tx, user)?.ok_or_else(|| Error::not_found("User not found"))?;
    let reason = Reason::new(user, UnitCostAuditSource::Receive, "Transfer in").unaudited();
    let now = tx.now();
    for line in transfer.lines_in_movement_order() {
        let qty = quantities[&line.id];
        if qty != line.qty_dispatched.0 {
            return Err(Error::validation("qty_received must equal qty_dispatched"));
        }
        let place = Place::new(line.sku_id, transfer.to_location_id).in_bin(line.to_bin_id);
        stock_movements::put_in(tx, place, qty, Some(line.dispatch_cost()?), &reason)?;
        db::save_received_qty(tx, line.id, qty, now)?;
    }
    db::mark_received(tx, id, user, name, now)?;
    get(tx, id, user)
}

pub fn cancel(tx: &mut Tx<'_>, id: Uuid, user: Uuid) -> Result<TransferResponse> {
    let transfer = load(tx, id, true)?;
    match transfer.status {
        TransferStatus::Received => {
            return Err(Error::conflict("Cannot cancel a received transfer"));
        }
        TransferStatus::Cancelled => return Err(Error::conflict("Transfer is already cancelled")),
        TransferStatus::InTransit => {
            if !permissions::current_member_has_any(tx, user, &[USERS_MANAGE])? {
                return Err(Error::conflict("Owner access required"));
            }
            stocktakes::assert_location_unlocked(tx, transfer.from_location_id)?;
            active_location(tx, transfer.from_location_id, false)?;
            let reason = Reason::new(
                user,
                UnitCostAuditSource::Receive,
                "Transfer cancel restock",
            )
            .unaudited();
            for line in transfer.lines_in_movement_order() {
                let place =
                    Place::new(line.sku_id, transfer.from_location_id).in_bin(line.from_bin_id);
                stock_movements::put_in(
                    tx,
                    place,
                    line.qty_dispatched.0,
                    Some(line.dispatch_cost()?),
                    &reason,
                )?;
            }
        }
        TransferStatus::Draft => {}
    }
    let now = tx.now();
    db::mark_cancelled(tx, id, now)?;
    get(tx, id, user)
}

/// Cancel a draft in the caller's transaction; a draft needs no stock reversal.
pub fn stage_cancel_draft(tx: &mut Tx<'_>, id: Uuid) -> Result<TransferResponse> {
    let transfer = load(tx, id, true)?;
    transfer.require_status(TransferStatus::Draft, "Transfer is not a draft")?;
    let now = tx.now();
    db::mark_cancelled(tx, id, now)?;
    let mut cancelled = load(tx, id, false)?;
    cancelled.mask_costs(false);
    Ok(cancelled)
}

fn active_location(tx: &mut Tx<'_>, id: Uuid, incoming: bool) -> Result<()> {
    let team = tx.team_id()?;
    let location = locations::by_id(tx, team, id)?.ok_or_else(|| {
        Error::not_found(if incoming {
            "Destination location not found"
        } else {
            "Source location not found"
        })
    })?;
    if location.is_archived {
        return Err(Error::conflict(if incoming {
            "Cannot transfer into archived location"
        } else {
            "Cannot transfer from archived location"
        }));
    }
    Ok(())
}

pub fn build_pdf(tx: &mut Tx<'_>, id: Uuid) -> Result<Vec<u8>> {
    let transfer = load(tx, id, false)?;
    let dispatcher = match transfer.dispatched_by_user_id {
        Some(id) => db::display_name(tx, id)?,
        None => None,
    };
    let seller = settings::seller_details(tx)?;
    Ok(transfer_note::build(
        &transfer,
        dispatcher.as_deref(),
        &seller,
    ))
}
