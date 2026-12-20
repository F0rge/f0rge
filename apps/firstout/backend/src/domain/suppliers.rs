//! Who we buy from.

use uuid::Uuid;

use super::{
    error::{Error, Result},
    text::strip,
    time::Timestamp,
};

const DEFAULT_CURRENCY: &str = "USD";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Supplier {
    pub id: Uuid,
    pub name: String,
    pub default_currency: String,
    pub vat_number: Option<String>,
    pub address: Option<String>,
    pub is_archived: bool,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Debug, Clone, Default)]
pub struct NewSupplier {
    pub name: String,
    /// `None` or blank is USD.
    pub default_currency: Option<String>,
    pub vat_number: Option<String>,
    pub address: Option<String>,
}

/// The fields an edit sends. The outer `None` leaves a field alone; `Some(None)` clears it.
#[derive(Debug, Clone, Default)]
pub struct SupplierChange {
    pub name: Option<Option<String>>,
    pub default_currency: Option<Option<String>>,
    pub vat_number: Option<Option<String>>,
    pub address: Option<Option<String>>,
}

/// What a supplier picker shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupplierSummary {
    pub id: Uuid,
    pub name: String,
    pub default_currency: String,
    pub is_archived: bool,
}

pub fn normalize_currency(value: Option<&str>) -> String {
    let currency = strip(value.unwrap_or_default()).to_uppercase();
    if currency.is_empty() {
        DEFAULT_CURRENCY.into()
    } else {
        currency
    }
}

/// Letters and digits in capitals, so `498 765-4321` matches `4987654321`.
pub fn normalize_vat_number(value: Option<&str>) -> Option<String> {
    let cleaned: String = value?
        .to_uppercase()
        .chars()
        .filter(|ch| ch.is_alphanumeric())
        .collect();
    (!cleaned.is_empty()).then_some(cleaned)
}

/// The trimmed text, or nothing when blank.
pub fn normalize_address(value: Option<&str>) -> Option<String> {
    let address = strip(value?);
    (!address.is_empty()).then(|| address.to_owned())
}

pub fn require_proforma_currency(
    document_currency: &str,
    supplier_currency: Option<&str>,
) -> Result<()> {
    let document = normalize_currency(Some(document_currency));
    let supplier = normalize_currency(supplier_currency);
    if document == supplier {
        return Ok(());
    }
    Err(Error::validation(format!(
        "Proforma currency {document} does not match supplier currency {supplier}."
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_details_are_tidied() {
        assert_eq!(normalize_currency(Some(" zar ")), "ZAR");
        assert_eq!(normalize_currency(Some("  ")), "USD");
        assert_eq!(
            normalize_vat_number(Some("498 765-4321")).as_deref(),
            Some("4987654321")
        );
        assert_eq!(normalize_vat_number(Some(" - ")), None);
        assert_eq!(normalize_address(Some("  ")), None);
        assert!(require_proforma_currency("usd", None).is_ok());
        assert_eq!(
            require_proforma_currency("EUR", Some("ZAR"))
                .unwrap_err()
                .to_string(),
            "Proforma currency EUR does not match supplier currency ZAR."
        );
    }
}
