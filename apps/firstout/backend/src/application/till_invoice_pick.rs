use std::collections::BTreeMap;

use rust_decimal::{Decimal, RoundingStrategy};
use uuid::Uuid;

use super::{
    Tx, books_periods, category_accounts, sales_orders, skus, stock_movements, stocktakes,
};
use crate::{
    domain::{
        cost_audit::UnitCostAuditSource,
        error::{Error, Result},
        journals::PostingLine,
        picks::PickRecord,
        stock_movements::{Place, Reason},
        stock_reservations::Holder,
    },
    infrastructure::db::{location_stock, locations, picks, stock_reservations, tax_invoices},
};

/// A return must not credit stock that an off-site pick has yet to deduct.
pub fn assert_picks_confirmed(
    tx: &mut Tx<'_>,
    invoice_id: Uuid,
    invoice_number: &str,
) -> Result<()> {
    if picks::invoice_draft_exists(tx, invoice_id)? {
        return Err(Error::conflict(format!(
            "Confirm the pick list for {invoice_number} before processing a return."
        )));
    }
    Ok(())
}

/// Reserve the till invoice's remaining quantities in the sale transaction, without expiry.
pub fn reserve(
    tx: &mut Tx<'_>,
    invoice: Uuid,
    location: Uuid,
    remainders: &[(Uuid, i32)],
) -> Result<()> {
    for &line in remainders {
        stock_reservations::insert(tx, Holder::invoice(invoice), location, line, None)?;
    }
    Ok(())
}

/// Deduct off-site stock, book COGS, snapshot wholly picked line costs, and release reservations.
pub fn deduct(tx: &mut Tx<'_>, row: &PickRecord, user: Uuid) -> Result<()> {
    let pick = &row.pick;
    let invoice_id = pick
        .invoice_id
        .ok_or_else(|| Error::internal("reserved pick has no invoice"))?;
    let invoice = tax_invoices::by_id(tx, invoice_id)?
        .ok_or_else(|| Error::not_found("Invoice not found"))?;
    let today = tx.today();
    books_periods::assert_date_postable(tx, today)?;
    let team = tx.team_id()?;
    let category = category_accounts::posting(tx)?;
    let mut movements = Vec::new();
    for line in &pick.lines {
        for &(location, qty) in &line.allocations {
            stocktakes::assert_location_unlocked(tx, location)?;
            let name = locations::by_id(tx, team, location)?
                .ok_or_else(|| Error::not_found("Location not found"))?
                .name;
            let stock = location_stock::by_sku_and_location(tx, line.sku_id, location)?;
            if stock.is_none_or(|stock| stock.on_hand < Decimal::from(qty)) {
                return Err(Error::conflict(format!(
                    "Insufficient stock for {} at {name}",
                    line.sku_ref
                )));
            }
            movements.push((line, location, name, qty));
        }
    }

    let note = format!("Till pick {} confirm", pick.number);
    let reason = Reason::new(user, UnitCostAuditSource::TillPick, &note);
    let mut cogs = Vec::new();
    let mut consumed = BTreeMap::<Uuid, (i32, Decimal)>::new();
    for (line, location, name, qty) in movements {
        let taken = stock_movements::take_out(
            tx,
            Place::new(line.sku_id, location),
            Decimal::from(qty),
            &reason,
        )?;
        if taken.unit_cost_zar.is_none() {
            return Err(Error::conflict(format!(
                "No unit cost for {} at {name}",
                line.sku_ref
            )));
        }
        let cost = taken.total_zar()?;
        let sku = skus::find(tx, line.sku_id)?;
        cogs.push(PostingLine::debit(
            category.cogs_code(sku.category.as_deref()),
            cost,
        ));
        let total = consumed.entry(line.sku_id).or_default();
        total.0 += qty;
        total.1 += cost;
    }
    sales_orders::post_cogs(
        tx,
        invoice_id,
        &format!(
            "COGS for till pick {} ({})",
            pick.number, invoice.invoice_number
        ),
        cogs,
        today,
    )?;
    let invoice_lines = tax_invoices::lines(tx, invoice_id)?;
    for (&sku, &(qty, total)) in &consumed {
        let matching = invoice_lines
            .iter()
            .filter(|line| line.sku_id == Some(sku) && line.unit_cost_zar.is_none())
            .collect::<Vec<_>>();
        if let [line] = matching.as_slice()
            && line.qty == qty
        {
            let average = (total / Decimal::from(qty))
                .round_dp_with_strategy(4, RoundingStrategy::MidpointAwayFromZero);
            tax_invoices::set_line_cost(tx, line.id, average)?;
        }
    }

    let mut reserves = stock_reservations::held_by(tx, team, Holder::invoice(invoice_id))?;
    for (sku, (qty, _)) in consumed {
        if let Some(reserve) = reserves.remove(&sku) {
            if reserve.qty > qty {
                stock_reservations::save(tx, &reserve, reserve.qty - qty, reserve.expires_at)?;
            } else {
                stock_reservations::delete(tx, &[reserve.id])?;
            }
        }
    }
    Ok(())
}
