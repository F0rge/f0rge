//! Named price lists: hand-made prices that win over a customer's classification.

use rust_decimal::Decimal;
use uuid::Uuid;

use super::{
    error::{Error, Result},
    pricing::is_cin7_generated_price_list,
    time::Timestamp,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PriceList {
    pub id: Uuid,
    pub name: String,
    pub is_archived: bool,
    /// The till and books invoices refuse a SKU without a price in this list.
    pub till_require_listed_price: bool,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl PriceList {
    pub fn require_active(&self) -> Result<()> {
        if self.is_archived {
            return Err(Error::conflict(
                "Restore the price list before editing its prices",
            ));
        }
        Ok(())
    }
}

/// One SKU's price in a list.
#[derive(Debug, Clone, PartialEq)]
pub struct ListedPrice {
    pub sku_id: Uuid,
    pub our_ref: String,
    pub unit_ex_vat: Decimal,
    pub below_average_cost: bool,
}

/// A list with all its prices.
#[derive(Debug, Clone, PartialEq)]
pub struct PricedList {
    pub list: PriceList,
    pub items: Vec<ListedPrice>,
}

/// An active list without its prices: enough to pick or name it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PriceListSummary {
    pub id: Uuid,
    pub name: String,
    pub till_require_listed_price: bool,
}

/// What the record workspace shows of a list instead of its prices.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PriceDigest {
    pub id: Uuid,
    pub item_count: i64,
    /// SHA-256 of the list's JSON, in hexadecimal.
    pub revision: String,
}

/// An imported list has other prices, so only a list staff made may be required at the till.
pub fn validate_till_policy(name: &str, required: bool) -> Result<()> {
    if required && is_cin7_generated_price_list(name) {
        return Err(Error::conflict(
            "Use a staff-managed price list to require listed prices at the till",
        ));
    }
    Ok(())
}
