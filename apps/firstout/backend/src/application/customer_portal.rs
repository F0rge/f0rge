//! Trade catalogue and customer-owned sales orders inside an authorised portal transaction.

use super::{pricing, quotes, sales_orders, team_settings};
use crate::{
    domain::{
        customer_portal::{CataloguePrice, PortalCustomer},
        customers::{Customer, CustomerType},
        error::{Error, Kind, Result},
        sales_orders::{OrderLineInput, SalesOrderResponse},
        skus::SkuFilter,
        vat::ex_to_inc,
    },
    infrastructure::db::{Tx, customer_portal as db, skus},
};

fn customer(tx: &mut Tx<'_>) -> Result<(Customer, String)> {
    let principal = tx.portal()?;
    let (id, email) = db::enabled_user(tx, principal.organisation_id, principal.portal_user_id)?
        .ok_or_else(|| Error::unauthorized("Invalid session"))?;
    let customer = quotes::customer(tx, id)?;
    if customer.customer_type != CustomerType::Trade {
        return Err(Error::unauthorized("Invalid session"));
    }
    Ok((customer, email))
}

pub fn me(tx: &mut Tx<'_>) -> Result<PortalCustomer> {
    let principal = tx.portal()?;
    let (customer, email) = customer(tx)?;
    Ok(PortalCustomer {
        id: principal.portal_user_id,
        email,
        customer_id: customer.id,
        customer_name: customer.name,
        price_tier: customer.price_tier,
        access_id: principal.access_id,
        organisation_id: principal.organisation_id,
    })
}

pub fn catalogue(tx: &mut Tx<'_>) -> Result<Vec<CataloguePrice>> {
    let (customer, _) = customer(tx)?;
    let team = tx.team_id()?;
    let rows = skus::list_all(tx, team, &SkuFilter::default())?;
    let rate = team_settings::current_vat_rate(tx)?;
    let mut items = Vec::new();
    for sku in rows
        .into_iter()
        .filter(|sku| !sku.is_archived && sku.is_sellable)
    {
        let price = match pricing::resolve_unit_ex_vat(tx, &sku, Some(&customer)) {
            Ok(price) => price,
            Err(error) if error.is(Kind::Validation) => continue,
            Err(error) => return Err(error),
        };
        items.push(CataloguePrice {
            id: sku.id,
            our_ref: sku.our_ref,
            name: sku.name,
            unit_ex_vat: price,
            unit_inc_vat: ex_to_inc(price, rate),
            sell_multiple: sku.sell_multiple,
            min_sell_qty: sku.min_sell_qty,
        });
    }
    Ok(items)
}

pub fn place_order(
    tx: &mut Tx<'_>,
    lines: &[OrderLineInput],
    notes: Option<String>,
) -> Result<SalesOrderResponse> {
    let id = stage_order(tx, lines, notes)?;
    read_placed_order(tx, id)
}

pub fn stage_order(
    tx: &mut Tx<'_>,
    lines: &[OrderLineInput],
    notes: Option<String>,
) -> Result<uuid::Uuid> {
    let (customer, _) = customer(tx)?;
    if customer.on_hold {
        return Err(Error::conflict("Customer is on hold"));
    }
    sales_orders::stage_create_draft(tx, customer.id, lines, notes, None)
}

pub fn read_placed_order(tx: &mut Tx<'_>, id: uuid::Uuid) -> Result<SalesOrderResponse> {
    Ok(sales_orders::get(tx, id, None)?.for_customer())
}

pub fn list_orders(tx: &mut Tx<'_>) -> Result<Vec<SalesOrderResponse>> {
    let (customer, _) = customer(tx)?;
    sales_orders::for_customer(tx, customer.id)
}
