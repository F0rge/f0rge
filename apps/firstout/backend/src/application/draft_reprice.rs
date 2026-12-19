//! Reprices draft quotes and draft sales orders after a customer's classification changed.
//! Sent quotes, confirmed orders and issued invoices stay as they were.

use std::collections::HashMap;

use diesel::{PgConnection, QueryResult};
use uuid::Uuid;

use super::sale_line_pricing::{PricingOptions, SaleLinePricing};
use crate::{
    domain::{
        customers::DraftDocumentCounts,
        draft_documents::{DraftDocument, DraftLine},
        error::{Found, Result},
        pricing::shows_prices_including_vat,
        sale_line_pricing::{PricingAuthority, SaleLineRequest, document_totals},
        skus::Sku,
        time::Timestamp,
    },
    infrastructure::db::{
        Tx, customers,
        draft_documents::{order_drafts, quote_drafts},
        skus,
    },
};

type SaveLine = fn(&mut PgConnection, &DraftLine, &DraftLine, Timestamp) -> QueryResult<()>;
type SaveTotals =
    fn(&mut PgConnection, &DraftDocument, &DraftDocument, Timestamp) -> QueryResult<()>;

pub fn count(tx: &mut Tx<'_>, customer_id: Uuid) -> Result<DraftDocumentCounts> {
    Ok(DraftDocumentCounts {
        quotes: quote_drafts::count(tx, customer_id)?,
        sales_orders: order_drafts::count(tx, customer_id)?,
    })
}

/// Returns how many drafts there are, changed or not.
pub fn reprice(tx: &mut Tx<'_>, customer_id: Uuid) -> Result<DraftDocumentCounts> {
    let team_id = tx.team_id()?;
    let customer = customers::by_id(tx, team_id, customer_id)?.found("Customer not found")?;
    let including_vat = shows_prices_including_vat(Some(&customer));
    let quotes = quote_drafts::list(tx, customer_id)?;
    let orders = order_drafts::list(tx, customer_id)?;

    let sku_ids: Vec<Uuid> = quotes
        .iter()
        .chain(&orders)
        .flat_map(|document| document.lines.iter().map(|line| line.sku_id))
        .collect();
    let skus: HashMap<Uuid, Sku> = skus::list_by_ids(tx, team_id, &sku_ids)?
        .into_iter()
        .map(|sku| (sku.id, sku))
        .collect();

    // No colleague decides on a discount here: each line keeps its own and takes the
    // customer's price of today.
    let authority = PricingAuthority::system();
    let pricing =
        SaleLinePricing::for_customer(tx, &customer, authority, PricingOptions::default())?;
    for (drafts, save_line, save_totals) in [
        (
            &quotes,
            quote_drafts::save_line as SaveLine,
            quote_drafts::save_totals as SaveTotals,
        ),
        (&orders, order_drafts::save_line, order_drafts::save_totals),
    ] {
        for before in drafts {
            let mut draft = before.clone();
            reprice_lines(tx, &mut draft, &pricing, &skus)?;
            draft.prices_include_vat = including_vat;
            let now = tx.now();
            for (line, old) in draft.lines.iter().zip(&before.lines) {
                if line != old {
                    save_line(tx, old, line, now)?;
                }
            }
            if draft.totals() != before.totals() {
                save_totals(tx, before, &draft, now)?;
            }
        }
    }
    Ok(DraftDocumentCounts {
        quotes: quotes.len() as i64,
        sales_orders: orders.len() as i64,
    })
}

fn reprice_lines(
    tx: &mut Tx<'_>,
    draft: &mut DraftDocument,
    pricing: &SaleLinePricing<'_>,
    skus: &HashMap<Uuid, Sku>,
) -> Result<()> {
    // A line from before discounts were kept has a net unit. Repricing it would drop a
    // discount nobody can see, so it keeps its unit.
    let mut lines: Vec<&mut DraftLine> = draft
        .lines
        .iter_mut()
        .filter(|line| line.discount_percent.is_some())
        .collect();
    let mut requests = Vec::with_capacity(lines.len());
    for line in &lines {
        requests.push(SaleLineRequest {
            discount_percent: line.discount_percent.unwrap_or_default(),
            ..SaleLineRequest::of(
                skus.get(&line.sku_id).found("SKU not found")?,
                line.quantity,
            )
        });
    }
    let priced = pricing.price(tx, &requests)?;
    for (line, price) in lines.iter_mut().zip(priced.lines) {
        line.unit_ex_vat = price.unit_ex_vat;
        line.price_warning = price.price_warning;
    }
    let totals = document_totals(
        draft
            .lines
            .iter()
            .map(|line| (line.unit_ex_vat, line.quantity, line.discount_percent)),
        // The draft keeps the rate it was made at (ADR 0003).
        draft.vat_rate,
    );
    draft.subtotal_ex_vat = totals.ex_vat;
    draft.vat_amount = totals.vat;
    draft.total_inc_vat = totals.inc_vat;
    Ok(())
}
