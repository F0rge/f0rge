//! Archived customers and suppliers: kept on their documents, refused for new business.

use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

pub use super::customers::assert_customer_active;
use super::error::{Error, Result};

/// The parts of a supplier that decide whether it takes new business.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupplierStanding {
    pub id: Uuid,
    pub name: String,
    pub is_archived: bool,
}

pub fn assert_supplier_active(is_archived: bool) -> Result<()> {
    if is_archived {
        return Err(Error::validation(
            "Supplier is archived. Restore this supplier before creating new transactions or assignments.",
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct PartyArchiveCounts {
    pub active: i64,
    pub archived: i64,
}
