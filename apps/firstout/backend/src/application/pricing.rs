//! What a SKU costs a customer today, before discounts.

use std::collections::BTreeSet;

use rust_decimal::Decimal;
use uuid::Uuid;

use super::permissions;
use crate::{
    domain::{
        customers::Customer,
        error::Result,
        money::cents,
        pricing::{
            ResolvedUnitPrice, classification_of, is_cin7_generated_price_list, positive,
            resolve_classification_price,
        },
        skus::Sku,
    },
    infrastructure::db::{Tx, price_lists},
};

/// The customer's hand-made price list, then their classification's price, then Retail with a
/// warning. Lists that Cin7 made are skipped. No customer pays Retail.
pub fn resolve_unit_price(
    tx: &mut Tx<'_>,
    sku: &Sku,
    customer: Option<&Customer>,
) -> Result<ResolvedUnitPrice> {
    if let Some(price_list_id) = customer.and_then(|customer| customer.price_list_id)
        && let Some(list) = price_lists::by_id(tx, price_list_id)?
        && !is_cin7_generated_price_list(&list.name)
    {
        let price = price_lists::item(tx, price_list_id, sku.id)?.map(|(_, price)| price);
        if let Some(unit_ex_vat) = positive(price) {
            return Ok(ResolvedUnitPrice {
                unit_ex_vat,
                warning: None,
                source: "price_list",
            });
        }
    }
    resolve_classification_price(sku, classification_of(customer))
}

/// The same in cents: what the trade portal shows is what its orders charge.
pub fn resolve_unit_ex_vat(
    tx: &mut Tx<'_>,
    sku: &Sku,
    customer: Option<&Customer>,
) -> Result<Decimal> {
    Ok(cents(resolve_unit_price(tx, sku, customer)?.unit_ex_vat))
}

/// The permissions of whoever a document is priced for. `None`, a portal order or a schedule,
/// has none, whoever is signed in. No query for the signed-in colleague.
pub(super) fn keys_of(tx: &mut Tx<'_>, user_id: Option<Uuid>) -> Result<BTreeSet<String>> {
    let Some(user_id) = user_id else {
        return Ok(BTreeSet::new());
    };
    match tx.staff() {
        Ok(staff) if staff.user_id == user_id => Ok(staff.permissions.clone()),
        _ => permissions::keys_for_user(tx, user_id),
    }
}
