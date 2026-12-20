//! Documents imported from the old system: read-only, with gaps in their facts.

use serde_json::Value;

use super::error::{Error, Result};

pub fn assert_operational_document(is_archive: bool) -> Result<()> {
    if is_archive {
        return Err(Error::conflict(
            "Imported historical documents are read-only",
        ));
    }
    Ok(())
}

/// An imported bill shows the supplier's own number when it has one.
pub fn bill_display_number<'a>(
    is_archive: bool,
    supplier_ref: Option<&'a str>,
    bill_number: &'a str,
) -> &'a str {
    supplier_ref
        .filter(|reference| is_archive && !reference.is_empty())
        .unwrap_or(bill_number)
}

/// What an imported document is known to have had.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceDocumentFlags {
    pub is_archive: bool,
    pub source_amounts_known: bool,
    pub source_currency_known: bool,
}

/// `payload` is the row's `cin7_source_payload`. A fact it does not mention is known.
pub fn source_document_flags(is_archive: bool, payload: Option<&Value>) -> SourceDocumentFlags {
    let known = |fact: &str| {
        payload
            .and_then(|payload| payload.get("facts")?.get(fact)?.as_bool())
            .unwrap_or(true)
    };
    SourceDocumentFlags {
        is_archive,
        source_amounts_known: known("amounts_known"),
        source_currency_known: known("currency_known"),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn only_a_stated_fact_is_unknown() {
        let payload = json!({"facts": {"currency_known": false}});
        let flags = source_document_flags(true, Some(&payload));
        assert!(flags.source_amounts_known && !flags.source_currency_known);
        let flags = source_document_flags(false, None);
        assert!(flags.source_amounts_known && flags.source_currency_known);
    }

    #[test]
    fn imported_bills_show_the_suppliers_number() {
        assert_eq!(bill_display_number(true, Some("S-1"), "BILL-0001"), "S-1");
        assert_eq!(
            bill_display_number(true, Some(""), "BILL-0001"),
            "BILL-0001"
        );
        assert_eq!(
            bill_display_number(false, Some("S-1"), "BILL-0001"),
            "BILL-0001"
        );
    }
}
