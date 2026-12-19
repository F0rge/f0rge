//! New business needs a customer or supplier who is not archived. Their old documents keep
//! showing them.

use uuid::Uuid;

use crate::{
    domain::{
        customers::CustomerStanding,
        error::{Found, Result},
        party_archive::{SupplierStanding, assert_customer_active, assert_supplier_active},
    },
    infrastructure::db::{Tx, portal, suppliers},
};

pub fn require_active_customer(tx: &mut Tx<'_>, id: Uuid) -> Result<CustomerStanding> {
    let team_id = tx.team_id()?;
    let customer = portal::customer_standing(tx, team_id, id)?.found("Customer not found")?;
    assert_customer_active(customer.is_archived)?;
    Ok(customer)
}

pub fn require_active_supplier(tx: &mut Tx<'_>, id: Uuid) -> Result<SupplierStanding> {
    let team_id = tx.team_id()?;
    let supplier = suppliers::standing(tx, team_id, id)?.found("Supplier not found")?;
    assert_supplier_active(supplier.is_archived)?;
    Ok(supplier)
}
