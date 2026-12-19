//! Customers: what signing in and the till seed need. Lane i-parties owns the rest.

use uuid::Uuid;

use super::error::{Error, Result};

pub const WALK_IN_CUSTOMER_NAME: &str = "Walk-in customer";
pub const TRADE: &str = "trade";

/// The parts of a customer that decide portal access.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomerStanding {
    pub id: Uuid,
    pub name: String,
    pub customer_type: String,
    pub is_archived: bool,
}

pub fn assert_customer_active(is_archived: bool) -> Result<()> {
    if is_archived {
        return Err(Error::validation(
            "Customer is archived. Restore this customer before creating new transactions or portal access.",
        ));
    }
    Ok(())
}
