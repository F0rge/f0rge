//! What a customer document says. Every value is printed text: an internal note has no field
//! here, so it can never reach the page.

use rust_decimal::Decimal;

use super::document_template::DocumentKind;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentParty {
    pub label: String,
    pub name: String,
    pub address: Option<String>,
    pub vat_number: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentLine {
    pub description: String,
    pub qty: String,
    pub unit: String,
    pub ex_vat: String,
    pub vat: String,
    pub inc_vat: String,
    pub discount: Option<String>,
    pub sku_ref: Option<String>,
}

/// The stamp. The template can switch it off, except `Void`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentStatus {
    Paid,
    OnStatement,
    Credited,
    Void,
}

/// A label and a value.
pub type Row = (String, String);

#[derive(Debug, Clone, PartialEq)]
pub struct DocumentData {
    pub kind: DocumentKind,
    pub number: String,
    pub issue_date: String,
    pub party: DocumentParty,
    pub total: String,
    pub subtotal_ex_vat: Option<String>,
    pub vat_amount: Option<String>,
    /// The document's stored VAT rate; a receipt has none.
    pub vat_rate: Option<Decimal>,
    pub total_label: String,
    pub lines: Vec<DocumentLine>,
    /// A receipt has no VAT lines: descriptions and amounts instead.
    pub amount_rows: Vec<Row>,
    /// Printed under the issue date.
    pub details: Vec<Row>,
    pub served_by: Option<String>,
    pub payments: Vec<Row>,
    pub note: Option<String>,
    pub unit_basis_note: Option<String>,
    pub unit_header: String,
    pub status: Option<DocumentStatus>,
    /// Ask for the number as the payment reference, under the bank details.
    pub payment_reference: bool,
}

impl DocumentData {
    /// The rest is empty: `DocumentData { lines, ..DocumentData::new(..) }`.
    pub fn new(
        kind: DocumentKind,
        number: impl Into<String>,
        issue_date: impl Into<String>,
        party: DocumentParty,
        total: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            number: number.into(),
            issue_date: issue_date.into(),
            party,
            total: total.into(),
            subtotal_ex_vat: None,
            vat_amount: None,
            vat_rate: None,
            total_label: "Total".into(),
            lines: Vec::new(),
            amount_rows: Vec::new(),
            details: Vec::new(),
            served_by: None,
            payments: Vec::new(),
            note: None,
            unit_basis_note: None,
            unit_header: "Unit excl. VAT".into(),
            status: None,
            payment_reference: false,
        }
    }

    /// Example content, so a business without documents still sees its template.
    pub fn sample(kind: DocumentKind) -> Self {
        let party = DocumentParty {
            label: match kind {
                DocumentKind::Quote => "Prepared for",
                DocumentKind::Receipt => "Received from",
                DocumentKind::Invoice | DocumentKind::CreditNote => "Buyer",
            }
            .into(),
            name: "Sample Customer (Pty) Ltd".into(),
            address: Some("1 Example Road, Johannesburg".into()),
            vat_number: (kind != DocumentKind::Receipt).then(|| "4000000000".into()),
        };
        let rows = |rows: &[(&str, &str)]| -> Vec<Row> {
            rows.iter()
                .map(|(label, value)| ((*label).into(), (*value).into()))
                .collect()
        };
        let (number, details) = match kind {
            DocumentKind::Receipt => {
                return Self {
                    details: rows(&[
                        ("Method", "EFT"),
                        ("Reference", "INV-0001"),
                        ("Against", "Invoice INV-0001"),
                    ]),
                    amount_rows: rows(&[("Payment against invoice INV-0001", "11500.00 ZAR")]),
                    total_label: "Amount received".into(),
                    payments: rows(&[
                        ("Invoice total", "11500.00"),
                        ("Paid to date", "11500.00"),
                        ("Balance owing", "0.00"),
                    ]),
                    status: Some(DocumentStatus::Paid),
                    ..Self::new(kind, "PAY-0001", "2026-01-15", party, "11500.00 ZAR")
                };
            }
            DocumentKind::Invoice => ("INV-0001", rows(&[("Due date", "2026-02-14")])),
            DocumentKind::Quote => ("QUO-0001", rows(&[("Valid until", "2026-01-29")])),
            DocumentKind::CreditNote => (
                "CN-0001",
                rows(&[
                    ("Against invoice", "INV-0001"),
                    ("Reason", "Returned in good condition"),
                ]),
            ),
        };
        let line = |description: &str, amounts: [&str; 5], discount: Option<&str>, sku: &str| {
            let [qty, unit, ex_vat, vat, inc_vat] = amounts.map(str::to_owned);
            DocumentLine {
                description: description.into(),
                qty,
                unit,
                ex_vat,
                vat,
                inc_vat,
                discount: discount.map(str::to_owned),
                sku_ref: Some(sku.into()),
            }
        };
        let is_invoice = kind == DocumentKind::Invoice;
        Self {
            lines: vec![
                line(
                    "Three-seater sofa",
                    ["1", "8000.00", "8000.00", "1200.00", "9200.00"],
                    None,
                    "SOFA-001",
                ),
                line(
                    "Side table",
                    ["2", "1052.63", "2000.00", "300.00", "2300.00"],
                    Some("5.00%"),
                    "TBL-002",
                ),
            ],
            details,
            served_by: Some("Sam".into()),
            subtotal_ex_vat: Some("10000.00".into()),
            vat_amount: Some("1500.00".into()),
            // The sample amounts are worked at 15%; a sample, not a rate rule.
            vat_rate: Some(Decimal::new(15, 2)),
            payments: if is_invoice {
                rows(&[("Paid", "5000.00"), ("Balance owing", "6500.00")])
            } else {
                Vec::new()
            },
            note: (kind != DocumentKind::CreditNote)
                .then(|| "This is a sample printed note. Delivery within 10 working days.".into()),
            unit_basis_note: Some("Unit prices excl. VAT. VAT is added to the total.".into()),
            status: is_invoice.then_some(DocumentStatus::OnStatement),
            payment_reference: kind != DocumentKind::CreditNote,
            ..Self::new(kind, number, "2026-01-15", party, "11500.00")
        }
    }
}
