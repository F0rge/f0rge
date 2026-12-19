use uuid::Uuid;

use super::Tx;
use crate::{
    domain::{
        error::{Error, Result},
        page::{Page, PageParams},
        permissions::STOCK_COST_VIEW,
        records::*,
    },
    infrastructure::db::{customers, records as queries, suppliers},
};

fn require_party(tx: &mut Tx<'_>, team: Uuid, party: Party, id: Uuid) -> Result<()> {
    match party {
        Party::Customer if customers::by_id(tx, team, id)?.is_none() => {
            Err(Error::not_found("Customer not found"))
        }
        Party::Supplier if suppliers::by_id(tx, team, id)?.is_none() => {
            Err(Error::not_found("Supplier not found"))
        }
        _ => Ok(()),
    }
}

pub fn addresses(tx: &mut Tx<'_>, party: Party, id: Uuid) -> Result<Vec<AddressResponse>> {
    let team = tx.team_id()?;
    require_party(tx, team, party, id)?;
    Ok(queries::addresses(tx, team, party, id)?)
}

pub fn contacts(tx: &mut Tx<'_>, party: Party, id: Uuid) -> Result<Vec<ContactResponse>> {
    let team = tx.team_id()?;
    require_party(tx, team, party, id)?;
    Ok(queries::contacts(tx, team, party, id)?)
}

/// A page of supplier prices, or all prices for the record workspace.
pub fn supplier_prices(
    tx: &mut Tx<'_>,
    page: Option<&PageParams>,
    supplier: Option<Uuid>,
    sku: Option<Uuid>,
) -> Result<Page<SupplierPriceRow>> {
    let team = tx.team_id()?;
    let show_cost = tx.may(STOCK_COST_VIEW);
    Ok(queries::supplier_prices(
        tx,
        team,
        page,
        (supplier, sku),
        show_cost,
    )?)
}

/// A page of archived invoice and credit note lines, or all lines for the record workspace.
pub fn sales_history(
    tx: &mut Tx<'_>,
    page: Option<&PageParams>,
    customer: Option<Uuid>,
    sku: Option<Uuid>,
    dates: &HistoryDates,
) -> Result<Page<SalesHistoryRow>> {
    let team = tx.team_id()?;
    Ok(queries::sales_history(
        tx,
        team,
        page,
        (customer, sku),
        dates,
    )?)
}

/// A page of archived bill lines, or all lines for the record workspace.
pub fn purchase_history(
    tx: &mut Tx<'_>,
    page: Option<&PageParams>,
    supplier: Option<Uuid>,
    dates: &HistoryDates,
) -> Result<Page<PurchaseHistoryRow>> {
    let team = tx.team_id()?;
    let show_cost = tx.may(STOCK_COST_VIEW);
    Ok(queries::purchase_history(
        tx, team, page, supplier, dates, show_cost,
    )?)
}

/// A page of nonempty bin stock, or all matching rows for the record workspace.
pub fn stock_by_bin(
    tx: &mut Tx<'_>,
    page: Option<&PageParams>,
    location: Option<Uuid>,
    sku: Option<Uuid>,
) -> Result<Page<StockByBinRow>> {
    let team = tx.team_id()?;
    Ok(queries::stock_by_bin(tx, team, page, location, sku)?)
}
