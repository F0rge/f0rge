//! Document numbers such as `INV-0001`.

use super::{
    error::{Error, Result},
    text::strip,
};
use crate::text_enum;

pub const DEFAULT_PADDING: i32 = 4;

text_enum! {
    pub enum DocumentType {
        Invoice = "invoice",
        CreditNote = "credit_note",
        Bill = "bill",
        Payment = "payment",
        PurchaseOrder = "purchase_order",
        Delivery = "delivery",
        StockReturn = "stock_return",
        Journal = "journal",
        Layby = "layby",
        Transfer = "transfer",
        Pick = "pick",
        Quote = "quote",
        SalesOrder = "sales_order",
    }
}

impl DocumentType {
    pub fn default_prefix(self) -> &'static str {
        match self {
            Self::Invoice => "INV",
            Self::CreditNote => "CN",
            Self::Bill => "BILL",
            Self::Payment => "PAY",
            Self::PurchaseOrder => "PO",
            Self::Delivery => "DLV",
            Self::StockReturn => "RTN",
            Self::Journal => "JE",
            Self::Layby => "LB",
            Self::Transfer => "TRF",
            Self::Pick => "PCK",
            Self::Quote => "QT",
            Self::SalesOrder => "SO",
        }
    }
}

/// One business's counter for one kind of document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentSequence {
    pub doc_type: DocumentType,
    pub prefix: String,
    pub padding: i32,
    /// The number the next document gets.
    pub next_value: i64,
}

impl DocumentSequence {
    /// The number of the document that takes `next_value`.
    pub fn next_number(&self) -> String {
        let width = usize::try_from(self.padding).unwrap_or(0);
        format!("{}-{:0width$}", self.prefix, self.next_value)
    }
}

pub fn normalize_prefix(prefix: &str) -> Result<String> {
    let cleaned = strip(prefix);
    let plain = cleaned.bytes().all(|byte| byte.is_ascii_alphanumeric());
    if !plain || !(1..=8).contains(&cleaned.len()) {
        return Err(Error::validation(
            "prefix must be 1-8 alphanumeric characters",
        ));
    }
    Ok(cleaned.to_ascii_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_padded_and_grow_past_the_padding() {
        let number = |next_value| {
            DocumentSequence {
                doc_type: DocumentType::Invoice,
                prefix: "INV".into(),
                padding: DEFAULT_PADDING,
                next_value,
            }
            .next_number()
        };
        assert_eq!(number(1), "INV-0001");
        assert_eq!(number(12345), "INV-12345");
    }

    #[test]
    fn prefixes_are_short_upper_case_codes() {
        assert_eq!(normalize_prefix(" tax1 ").unwrap(), "TAX1");
        for prefix in ["", "  ", "TOOLONG99", "A-B", "é"] {
            assert!(normalize_prefix(prefix).is_err(), "{prefix:?}");
        }
    }
}
